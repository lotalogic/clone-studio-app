/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

//! Facts about the models the app knows, for the assistant's
//! `describe_models` tool: which file each one is, what it needs in memory
//! and where that figure comes from, what is loaded now and what it takes.
//!
//! **Memory figures carry their source.** A registry entry says how much
//! memory its model needs only as a [`MemoryNeed`]: `Measured` (on this
//! project's trial machine, an M2 Pro with 16 GB, with a note saying where
//! and how), `Estimated` (from the file size, with the rule used), or
//! `Unknown`. There is no bare number: the type has no variant for one, and
//! a test checks that every note and rule is filled in.
//!
//! **Live figures** come from the operating system: the resident memory of
//! the processes the engine started (the OmniVoice sidecar, `zonos3-server`,
//! `llama-server`) and of the app's own process, which holds the in-process
//! models (speech-to-text, the voice detector, a cleaner while it runs)
//! together with everything else the app keeps: it cannot be split per
//! model, and the report says so.

use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::clean::CleanerSpec;
use crate::llm::memory::{MemoryFit, judge};
use crate::llm::{LLM_MODELS, LlmModel};
use crate::registry::ModelId;
use crate::stt::registry::{STT_MODELS, SttFamily};
use crate::tts_models::EngineKind;

/// How much memory a model needs once loaded, with where the figure comes
/// from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryNeed {
    /// Measured on this project's trial machine (M2 Pro, 16 GB, macOS):
    /// resident memory while loaded, `min_bytes` to `max_bytes`. `note`
    /// says which trial and what was measured.
    Measured {
        min_bytes: u64,
        max_bytes: u64,
        note: &'static str,
    },
    /// Not measured: `bytes` computed by `rule` (from the file size).
    Estimated { bytes: u64, rule: &'static str },
    /// Nothing known.
    Unknown,
}

/// The rule of [`MemoryNeed::Estimated`] for speech-to-text files.
pub const STT_ESTIMATE_RULE: &str = "file size + 0.25 GB of runtime buffers: the overhead \
measured on Whisper large-v3-turbo q5_0 (0.77 GB resident for a 0.57 GB file) and Parakeet TDT \
0.6B v3 (1.0 GB for 0.74 GB)";
/// Runtime buffers added to a speech-to-text file's size (see the rule).
pub const STT_OVERHEAD_BYTES: u64 = 250_000_000;

impl MemoryNeed {
    /// A speech-to-text model of `file_bytes`, not measured.
    pub const fn stt_estimate(file_bytes: u64) -> Self {
        Self::Estimated {
            bytes: file_bytes + STT_OVERHEAD_BYTES,
            rule: STT_ESTIMATE_RULE,
        }
    }

    /// The figure to plan with: the top of a measured range, or the
    /// estimate.
    pub fn planning_bytes(&self) -> Option<u64> {
        match *self {
            Self::Measured { max_bytes, .. } => Some(max_bytes),
            Self::Estimated { bytes, .. } => Some(bytes),
            Self::Unknown => None,
        }
    }

    pub fn out(&self) -> MemoryOut {
        match *self {
            Self::Measured {
                min_bytes,
                max_bytes,
                note,
            } => MemoryOut {
                source: MemorySource::Measured,
                min_bytes: Some(min_bytes),
                max_bytes: Some(max_bytes),
                note: Some(note.into()),
            },
            Self::Estimated { bytes, rule } => MemoryOut {
                source: MemorySource::Estimated,
                min_bytes: Some(bytes),
                max_bytes: Some(bytes),
                note: Some(rule.into()),
            },
            Self::Unknown => MemoryOut {
                source: MemorySource::Unknown,
                min_bytes: None,
                max_bytes: None,
                note: None,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    Measured,
    Estimated,
    Unknown,
}

/// A [`MemoryNeed`] as the tool returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryOut {
    pub source: MemorySource,
    pub min_bytes: Option<u64>,
    pub max_bytes: Option<u64>,
    /// Measured: where and how. Estimated: the rule.
    pub note: Option<String>,
}

// ---------------------------------------------------------------- report

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Family {
    /// Text to speech: clones and speaks voices.
    Voice,
    SpeechToText,
    /// The assistant's local language models.
    Language,
    /// Reference audio cleaners.
    Cleaner,
    /// The hands-free voice detector.
    VoiceDetector,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Self::Voice => "voice model",
            Self::SpeechToText => "speech-to-text model",
            Self::Language => "language model",
            Self::Cleaner => "audio cleaner",
            Self::VoiceDetector => "voice detector",
        }
    }
}

/// Would a model that is not loaded fit now, by the local model's rule
/// (`llm/memory.rs`): against what is available, not counting what the app
/// would unload first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FitOut {
    /// `fits`, `tight` (it may load, the machine may slow down),
    /// `does_not_fit`, or `unknown` (no reading of available memory).
    pub verdict: &'static str,
    pub needed_bytes: u64,
    pub available_bytes: Option<u64>,
}

/// One model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelFact {
    pub family: Family,
    /// Speech-to-text models: their architecture family from the registry
    /// (`SttFamily`), so lists can group variants without inspecting names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stt_family: Option<SttFamily>,
    pub id: String,
    pub name: String,
    /// Where the weights come from: a Hugging Face repo, at `revision`.
    pub repo: Option<String>,
    pub revision: Option<String>,
    /// The file(s) in the repo.
    pub files: Vec<String>,
    pub quantization: Option<String>,
    /// Parameter count, where the registry has it ("12B", "809M").
    pub parameters: Option<String>,
    pub licence: String,
    /// The languages it covers (ISO 639-1); `None`: not limited to a list
    /// (a multilingual Whisper, a language model, a cleaner).
    pub languages: Option<Vec<String>>,
    /// The languages it was trained or fine-tuned specifically for, per its
    /// upstream card (the registry's `optimised_for`, a manifest's
    /// `capabilities.optimised_for`). Empty: a general model.
    pub optimised_for: Vec<String>,
    /// Speech-to-text models: behaviours measured on it the user should know
    /// of before choosing it (`SttCaution`); empty for every other model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cautions: Vec<crate::stt::SttCaution>,
    pub installed: bool,
    /// The one the app uses for this job (speech-to-text model in use,
    /// selected language model, the voice model allowed in memory now).
    pub in_use: bool,
    /// In memory now; `None` when the engine cannot tell.
    pub loaded: Option<bool>,
    /// On disk once installed (the pinned files' sizes).
    pub disk_bytes: u64,
    /// When `disk_bytes` is not just the pinned files.
    pub disk_note: Option<String>,
    pub memory: MemoryOut,
    /// Language models only: the context size the server runs with.
    pub context_tokens: Option<u32>,
    /// Resident memory of the process holding it, when it has its own.
    pub live_resident_bytes: Option<u64>,
    pub live_note: Option<String>,
    /// Loaded speech-to-text model: the device it runs on, as its runtime
    /// names it ("Vulkan0": the GPU through Vulkan; "CPU").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_on: Option<String>,
    /// Not loaded: whether it would fit now.
    pub fit: Option<FitOut>,
    /// Voice models: what it can do, its licences and its preset voices.
    pub voice: Option<VoiceFacts>,
    /// Manifest voice models: where it is installed on this machine. The
    /// local API leaves this out for outside agents.
    pub paths: Option<crate::ModelPaths>,
}

/// What a voice model can do, from its manifest (or the registry for the
/// built-in ones).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VoiceFacts {
    pub description: Option<String>,
    /// Builds a voice from a reference recording.
    pub clones: bool,
    pub needs_transcript: bool,
    /// The reference length it uses, in seconds.
    pub reference_secs: Option<(f64, f64)>,
    /// Every language it speaks (ISO 639-1).
    pub languages: Vec<String>,
    pub streaming: bool,
    /// A speaking-rate control the app uses.
    pub speed_control: bool,
    pub style_controls: Vec<String>,
    pub watermark: bool,
    pub licence_code: Option<String>,
    pub licence_code_url: Option<String>,
    pub licence_weights_url: Option<String>,
    pub commercial_use: bool,
    pub licence_notice: Option<String>,
    pub upstream: Vec<String>,
    /// Its ready-made voices.
    pub presets: Vec<crate::tts_models::Preset>,
    /// Other variants of the same family (not shipped unless named).
    pub family: Vec<crate::tts_models::FamilyMember>,
    /// It can make a voice from a written description: where that is
    /// stated, whether a trial of ours checked it, whether the app offers
    /// it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_design: Option<crate::tts_models::VoiceDesign>,
    /// The download (files only) and the Python environment's estimate.
    pub download_bytes: Option<u64>,
    pub environment_bytes_estimate: Option<u64>,
    /// light, or like-omnivoice (never next to the local language model).
    pub residency: &'static str,
    pub sample_rate: Option<u32>,
    /// Whether it can clone now and, if not, what is missing (needs its
    /// cloning parts installed, a Hugging Face token, the terms accepted):
    /// set by `Engine::models_report` from the installed state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cloning: Option<crate::registry::CloneState>,
    /// How it would run on this computer (`hardware::support`): the
    /// graphics backend, the processor only, or no runtime for the platform.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub support: Option<crate::hardware::Support>,
}

impl VoiceFacts {
    pub fn of(id: ModelId) -> Self {
        let m = id.entry();
        let app_langs = || id.languages().into_iter().map(String::from).collect();
        Self {
            description: m.map(|m| m.description.clone()),
            clones: id.clones(),
            needs_transcript: id.needs_transcript(),
            reference_secs: m.and_then(|m| m.capabilities.reference_secs),
            // A model that speaks any language: the app's voice languages.
            languages: match m {
                Some(m) if !m.capabilities.all_languages => m.capabilities.languages.clone(),
                _ => app_langs(),
            },
            streaming: m.is_some_and(|m| m.capabilities.streaming),
            speed_control: !crate::tuning::params_for(id).is_empty(),
            style_controls: m.map_or_else(Vec::new, |m| m.capabilities.style_controls.clone()),
            watermark: m.is_some_and(|m| m.capabilities.watermark),
            licence_code: m.map(|m| m.license.code.clone()),
            licence_code_url: m.map(|m| m.license.code_url.clone()),
            licence_weights_url: m.map(|m| m.license.weights_url.clone()),
            commercial_use: id.commercial_use(),
            licence_notice: m.and_then(|m| m.license.notice.clone()),
            upstream: m.map_or_else(Vec::new, |m| m.upstream.clone()),
            presets: m.map_or_else(Vec::new, |m| m.presets.clone()),
            family: m.map_or_else(Vec::new, |m| m.family.clone()),
            voice_design: m.and_then(|m| m.design()),
            download_bytes: m.map(|m| m.download_bytes()),
            environment_bytes_estimate: m
                .and_then(|m| m.environment.as_ref().map(|e| e.estimate_bytes)),
            residency: if id.heavy() {
                "like-omnivoice"
            } else {
                "light"
            },
            sample_rate: m.map(|m| m.sample_rate),
            cloning: None,
            support: m.map(crate::hardware::support),
        }
    }
}

/// A process the engine started, as the OS sees it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveProcess {
    /// `omnivoice-sidecar`, `zonos3-server`, `llama-server`.
    pub kind: String,
    pub pid: u32,
    pub resident_bytes: Option<u64>,
    /// The model id it serves.
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Machine {
    pub total_bytes: Option<u64>,
    /// What could be given to a model now without swapping (macOS: free +
    /// inactive + purgeable pages; Linux: MemAvailable).
    pub available_bytes: Option<u64>,
    /// The app's own process: the in-process models and everything else
    /// the app holds, together.
    pub app_resident_bytes: Option<u64>,
    pub app_note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelsReport {
    pub machine: Machine,
    pub models: Vec<ModelFact>,
    pub processes: Vec<LiveProcess>,
}

/// What the report is built from: the engine's state, or files read by an
/// offline tool.
#[derive(Debug, Clone, Default)]
pub struct ReportInputs {
    pub models_root: PathBuf,
    /// Voice models: installed (the engine's check, which looks at the
    /// Python environment and runtimes too).
    pub voice_installed: Vec<(ModelId, bool)>,
    /// The voice model allowed in memory now.
    pub voice_active: Option<ModelId>,
    /// Manifest voice models: where they are on disk.
    pub voice_paths: Vec<(ModelId, crate::ModelPaths)>,
    pub stt_active: Option<String>,
    pub stt_loaded: Option<String>,
    /// The device the loaded speech-to-text model runs on.
    pub stt_device: Option<String>,
    pub llm_selected: Option<String>,
    pub llm_loaded: Option<String>,
    /// Cleaners: spec, installed, running now (`None`: unknown).
    pub cleaners: Vec<(CleanerSpec, bool, Option<bool>)>,
    pub vad_loaded: Option<bool>,
    /// The speaker model (the owner's voice filter): spec, installed, in
    /// memory now. `None`: this build registers none.
    pub speaker: Option<(&'static crate::speaker::SpeakerModelSpec, bool, bool)>,
    /// (kind, pid) of the running model processes.
    pub processes: Vec<(String, u32)>,
    /// The process that holds the in-process models.
    pub app_pid: Option<u32>,
    pub total_bytes: Option<u64>,
    pub available_bytes: Option<u64>,
}

/// Reads resident memory of a pid (injected in tests).
pub type ResidentFn<'a> = &'a dyn Fn(u32) -> Option<u64>;

fn fit(need: &MemoryNeed, available: Option<u64>) -> Option<FitOut> {
    let needed = need.planning_bytes()?;
    let verdict = match (available, judge(needed, available)) {
        (None, _) => "unknown",
        (_, MemoryFit::Fits) => "fits",
        (_, MemoryFit::Tight) => "tight",
        (_, MemoryFit::DoesNotFit) => "does_not_fit",
    };
    Some(FitOut {
        verdict,
        needed_bytes: needed,
        available_bytes: available,
    })
}

const APP_NOTE: &str = "The app's own process holds the speech-to-text model, the voice \
detector and a cleaner while it runs, together with the rest of the app: its memory cannot be \
split per model.";

/// Builds the report. Blocking (file stats).
pub fn build(inputs: &ReportInputs, resident: ResidentFn<'_>) -> ModelsReport {
    let root = &inputs.models_root;
    let available = inputs.available_bytes;
    let processes: Vec<LiveProcess> = inputs
        .processes
        .iter()
        .map(|(kind, pid)| LiveProcess {
            kind: kind.clone(),
            pid: *pid,
            resident_bytes: resident(*pid),
            model: match kind.as_str() {
                "omnivoice-sidecar" => {
                    ModelId::of_kind(EngineKind::OmnivoiceSidecar).map(|m| m.as_str().to_string())
                }
                "zonos3-server" => {
                    ModelId::of_kind(EngineKind::ZonosServer).map(|m| m.as_str().to_string())
                }
                k if k == EngineKind::ChatterboxServer.as_str() => {
                    ModelId::of_kind(EngineKind::ChatterboxServer).map(|m| m.as_str().to_string())
                }
                k if k.starts_with("tts:") => Some(k["tts:".len()..].to_string()),
                "llama-server" => inputs.llm_loaded.clone(),
                _ => None,
            },
        })
        .collect();
    let process_of = |model: &str| processes.iter().find(|p| p.model.as_deref() == Some(model));
    let app_resident = inputs.app_pid.and_then(resident);
    let mut models = Vec::new();

    for id in ModelId::all() {
        let installed = inputs
            .voice_installed
            .iter()
            .find(|(m, _)| *m == id)
            .is_some_and(|(_, i)| *i);
        let proc = process_of(id.as_str());
        let manifest = id.entry();
        let snapshot = manifest.and_then(|m| m.snapshot.as_ref());
        let loaded = proc.is_some();
        let paths = inputs
            .voice_paths
            .iter()
            .find(|(m, _)| *m == id)
            .map(|(_, p)| p.clone());
        models.push(ModelFact {
            family: Family::Voice,
            stt_family: None,
            id: id.as_str().into(),
            name: id.display_name().into(),
            repo: snapshot
                .map(|s| s.repo.clone())
                .or_else(|| manifest.and_then(|m| m.files.iter().find_map(|f| f.repo.clone()))),
            revision: snapshot
                .map(|s| s.revision.clone())
                .or_else(|| manifest.and_then(|m| m.files.iter().find_map(|f| f.revision.clone()))),
            files: match (snapshot, manifest) {
                (Some(_), _) => vec!["(the whole repository at that revision)".into()],
                (None, Some(m)) => m.files.iter().map(|f| f.path.clone()).collect(),
                (None, None) => vec![],
            },
            quantization: None,
            parameters: None,
            licence: id.license().into(),
            languages: manifest
                .filter(|m| !m.capabilities.all_languages)
                .map(|m| m.capabilities.languages.clone()),
            optimised_for: manifest.map_or_else(Vec::new, |m| m.capabilities.optimised_for.clone()),
            cautions: Vec::new(),
            installed,
            in_use: inputs.voice_active == Some(id),
            loaded: Some(loaded),
            disk_bytes: match &paths {
                Some(p) if installed => p.model_bytes + p.env_bytes,
                _ => id.install_bytes(),
            },
            disk_note: Some(match id.kind() {
                EngineKind::OmnivoiceSidecar => {
                    "the pinned weights plus about 1.3 GB of Python environment (approximate)"
                        .into()
                }
                EngineKind::ZonosServer
                | EngineKind::ChatterboxServer
                | EngineKind::AudiocppServer => "the pinned weights plus the native runtime".into(),
                EngineKind::PythonHost if installed && paths.is_some() => {
                    "measured on disk now: the model files plus its own Python environment".into()
                }
                EngineKind::PythonHost => {
                    "the pinned files plus an estimate of its own Python environment".into()
                }
            }),
            memory: id.memory().out(),
            context_tokens: None,
            runs_on: None,
            live_resident_bytes: proc.and_then(|p| p.resident_bytes),
            live_note: proc.map(|p| format!("resident memory of {} (pid {})", p.kind, p.pid)),
            fit: (!loaded).then(|| fit(&id.memory(), available)).flatten(),
            voice: Some(VoiceFacts::of(id)),
            paths,
        });
    }

    for m in STT_MODELS {
        models.push(stt_fact(
            &crate::SttModelInfo::new(m, false, false),
            inputs,
            root,
            available,
        ));
    }
    for m in crate::stt::online::list(root) {
        models.push(stt_fact(&m, inputs, root, available));
    }

    for m in LLM_MODELS {
        let proc = process_of(m.id).filter(|_| inputs.llm_loaded.as_deref() == Some(m.id));
        models.push(llm_fact(m, inputs, root, proc, available));
    }

    for (spec, installed, running) in &inputs.cleaners {
        models.push(ModelFact {
            family: Family::Cleaner,
            stt_family: None,
            id: spec.id.into(),
            name: spec.name.into(),
            repo: None,
            revision: None,
            files: vec![],
            quantization: None,
            parameters: None,
            licence: spec.licence.into(),
            languages: None,
            optimised_for: Vec::new(),
            cautions: Vec::new(),
            installed: *installed,
            in_use: false,
            loaded: *running,
            disk_bytes: spec.download_bytes,
            disk_note: None,
            memory: spec.memory.out(),
            context_tokens: None,
            runs_on: None,
            live_resident_bytes: None,
            live_note: Some("in the app's process, only while it cleans a reference".into()),
            fit: None,
            voice: None,
            paths: None,
        });
    }

    let vad = crate::stt::vad::VAD_FILE;
    models.push(ModelFact {
        family: Family::VoiceDetector,
        stt_family: None,
        id: "silero-vad-v6.2".into(),
        name: crate::stt::vad::VAD_NAME.into(),
        repo: Some(crate::stt::vad::VAD_REPO.into()),
        revision: Some(crate::stt::vad::VAD_REVISION.into()),
        files: vec![vad.path.into()],
        quantization: None,
        parameters: None,
        licence: "MIT".into(),
        languages: None,
        optimised_for: Vec::new(),
        cautions: Vec::new(),
        installed: crate::stt::vad::vad_installed(root),
        in_use: inputs.vad_loaded.unwrap_or(false),
        loaded: inputs.vad_loaded,
        disk_bytes: vad.size,
        disk_note: None,
        memory: crate::stt::vad::VAD_MEMORY.out(),
        context_tokens: None,
        runs_on: None,
        live_resident_bytes: None,
        live_note: Some("in the app's process while hands-free listening is on".into()),
        fit: None,
        voice: None,
        paths: None,
    });

    // The speaker model belongs to the same family as the voice detector:
    // both tell a voice in the sound (speech at all, the owner's voice).
    if let Some((spec, installed, loaded)) = inputs.speaker {
        models.push(ModelFact {
            family: Family::VoiceDetector,
            stt_family: None,
            id: spec.id.into(),
            name: spec.name.into(),
            repo: None,
            revision: Some(spec.revision.into()),
            files: spec.files.iter().map(|f| f.file.path.into()).collect(),
            quantization: None,
            parameters: None,
            licence: spec.licence.into(),
            languages: None,
            optimised_for: Vec::new(),
            cautions: Vec::new(),
            installed,
            in_use: loaded,
            loaded: Some(loaded),
            disk_bytes: spec.download_bytes(),
            disk_note: None,
            memory: spec.memory.out(),
            context_tokens: None,
            runs_on: None,
            live_resident_bytes: None,
            live_note: Some("in the app's process while the owner's voice filter is on".into()),
            fit: None,
            voice: None,
            paths: None,
        });
    }

    ModelsReport {
        machine: Machine {
            total_bytes: inputs.total_bytes,
            available_bytes: available,
            app_resident_bytes: app_resident,
            app_note: APP_NOTE.into(),
        },
        models,
        processes,
    }
}

fn stt_fact(
    m: &crate::SttModelInfo,
    inputs: &ReportInputs,
    root: &Path,
    available: Option<u64>,
) -> ModelFact {
    let builtin = crate::stt::stt_model(&m.id);
    let memory = builtin.map_or_else(|| MemoryNeed::stt_estimate(m.bytes), |b| b.memory);
    let loaded = inputs.stt_loaded.as_deref() == Some(m.id.as_str());
    ModelFact {
        family: Family::SpeechToText,
        stt_family: Some(m.family),
        id: m.id.clone(),
        name: m.name.clone(),
        repo: Some(m.repo.clone()),
        revision: Some(m.revision.clone()),
        files: vec![m.file.clone()],
        quantization: m
            .quantization
            .clone()
            .or_else(|| builtin.map(|_| "f16".into())),
        parameters: builtin.and_then(|b| b.parameters).map(String::from),
        licence: m.license.clone(),
        languages: m.languages.clone(),
        optimised_for: m.optimised_for.clone(),
        cautions: m.cautions.clone(),
        installed: m.installed_in(root),
        in_use: inputs.stt_active.as_deref() == Some(m.id.as_str()),
        loaded: Some(loaded),
        disk_bytes: m.bytes,
        disk_note: None,
        memory: memory.out(),
        context_tokens: None,
        runs_on: if loaded {
            inputs.stt_device.clone()
        } else {
            None
        },
        live_resident_bytes: None,
        live_note: loaded.then(|| {
            format!(
                "in the app's process ({}), not measurable on its own",
                match m.family {
                    SttFamily::Whisper => "Whisper, through transcribe.cpp",
                    SttFamily::Parakeet => "Parakeet, through transcribe.cpp",
                    SttFamily::Qwen3Asr => "Qwen3-ASR, through transcribe.cpp",
                    SttFamily::Voxtral => "Voxtral, through transcribe.cpp",
                    SttFamily::Nemotron => "Nemotron, through transcribe.cpp",
                    SttFamily::Cohere => "Cohere Transcribe, through transcribe.cpp",
                    SttFamily::Granite => "IBM Granite Speech, through transcribe.cpp",
                    SttFamily::CanaryQwen => "NVIDIA Canary-Qwen, through transcribe.cpp",
                }
            )
        }),
        fit: (!loaded).then(|| fit(&memory, available)).flatten(),
        voice: None,
        paths: None,
    }
}

fn llm_fact(
    m: &LlmModel,
    inputs: &ReportInputs,
    root: &Path,
    proc: Option<&LiveProcess>,
    available: Option<u64>,
) -> ModelFact {
    let loaded = proc.is_some();
    ModelFact {
        family: Family::Language,
        stt_family: None,
        id: m.id.into(),
        name: m.name.into(),
        repo: Some(m.repo.into()),
        revision: Some(m.revision.into()),
        files: vec![m.file.path.into()],
        quantization: Some(m.quantization.into()),
        parameters: Some(m.parameters.into()),
        licence: m.license.into(),
        languages: None,
        optimised_for: Vec::new(),
        cautions: Vec::new(),
        installed: m.installed_in(root),
        in_use: inputs.llm_selected.as_deref() == Some(m.id),
        loaded: Some(loaded),
        disk_bytes: m.file.size,
        disk_note: None,
        memory: m.memory.out(),
        context_tokens: Some(m.context_size),
        runs_on: None,
        live_resident_bytes: proc.and_then(|p| p.resident_bytes),
        live_note: proc.map(|p| format!("resident memory of llama-server (pid {})", p.pid)),
        fit: (!loaded).then(|| fit(&m.memory, available)).flatten(),
        voice: None,
        paths: None,
    }
}

/// "9.5 GB" (one decimal), for summaries meant to be read aloud; under
/// 0.1 GB in whole megabytes ("50 MB"), which one decimal would hide.
pub fn gb(bytes: u64) -> String {
    if bytes < 95_000_000 {
        format!("{:.0} MB", bytes as f64 / 1e6)
    } else {
        format!("{:.1} GB", bytes as f64 / 1e9)
    }
}

/// Every memory figure of the registries, by model id: what the test that
/// requires a source for each figure walks.
pub fn all_needs() -> Vec<(String, MemoryNeed)> {
    let mut v: Vec<(String, MemoryNeed)> = ModelId::all()
        .iter()
        .map(|m| (m.as_str().to_string(), m.memory()))
        .collect();
    v.extend(STT_MODELS.iter().map(|m| (m.id.to_string(), m.memory)));
    v.extend(LLM_MODELS.iter().map(|m| (m.id.to_string(), m.memory)));
    v.push((
        crate::clean::deepfilter::DEEPFILTERNET3.id.into(),
        crate::clean::deepfilter::DEEPFILTERNET3.memory,
    ));
    v.push(("silero-vad".into(), crate::stt::vad::VAD_MEMORY));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_memory_figure_has_a_source() {
        let needs = all_needs();
        assert!(needs.len() > 20);
        for (id, n) in needs {
            match n {
                MemoryNeed::Measured {
                    min_bytes,
                    max_bytes,
                    note,
                } => {
                    assert!(min_bytes > 0 && min_bytes <= max_bytes, "{id}");
                    assert!(
                        note.trim().len() > 20,
                        "{id}: a measured figure says where from"
                    );
                }
                MemoryNeed::Estimated { bytes, rule } => {
                    assert!(bytes > 0, "{id}");
                    assert!(rule.trim().len() > 20, "{id}: an estimate says its rule");
                }
                MemoryNeed::Unknown => {}
            }
        }
        // The figures AGENTS.md cites are the measured ones.
        let m = |id: &str| {
            all_needs()
                .into_iter()
                .find(|(i, _)| i == id)
                .map(|(_, n)| n)
                .unwrap()
        };
        assert!(matches!(
            m("omnivoice"),
            MemoryNeed::Measured {
                max_bytes: 4_000_000_000,
                ..
            }
        ));
        assert!(matches!(m("zonos3-mini"), MemoryNeed::Measured { .. }));
        assert!(matches!(
            m("gemma-4-12b-it-q4_k_m"),
            MemoryNeed::Measured {
                max_bytes: 9_500_000_000,
                ..
            }
        ));
        assert!(matches!(
            m("whisper-large-v3-turbo-q5_0"),
            MemoryNeed::Measured { .. }
        ));
        assert!(matches!(
            m("parakeet-tdt-0.6b-v3-q8_0"),
            MemoryNeed::Measured { .. }
        ));
        assert!(matches!(m("deepfilternet3"), MemoryNeed::Measured { .. }));
        // Not measured: an estimate from the file, never a measured claim.
        assert!(matches!(m("whisper-base"), MemoryNeed::Estimated { .. }));
        assert!(matches!(m("silero-vad"), MemoryNeed::Estimated { .. }));
    }

    #[test]
    fn the_local_models_footprint_is_the_measured_figure() {
        for m in LLM_MODELS {
            assert_eq!(
                m.memory.planning_bytes(),
                Some(m.approx_memory_bytes),
                "{}",
                m.id
            );
        }
    }

    fn inputs(root: &Path) -> ReportInputs {
        ReportInputs {
            models_root: root.to_path_buf(),
            voice_installed: vec![(ModelId::Omnivoice, true), (ModelId::Zonos3Mini, true)],
            voice_active: Some(ModelId::Zonos3Mini),
            voice_paths: vec![],
            stt_active: Some("whisper-large-v3-turbo-q5_0".into()),
            stt_loaded: Some("whisper-large-v3-turbo-q5_0".into()),
            stt_device: Some("Vulkan0".into()),
            llm_selected: Some("gemma-4-12b-it-q4_k_m".into()),
            llm_loaded: Some("gemma-4-12b-it-q4_k_m".into()),
            cleaners: vec![(crate::clean::deepfilter::DEEPFILTERNET3, false, Some(false))],
            vad_loaded: Some(true),
            speaker: Some((&crate::speaker::models::campplus::SPEC, true, false)),
            processes: vec![
                ("zonos3-server".into(), 4242),
                ("llama-server".into(), 4343),
            ],
            app_pid: Some(1000),
            total_bytes: Some(16_000_000_000),
            available_bytes: Some(5_000_000_000),
        }
    }

    #[test]
    fn the_voice_detector_family_holds_the_speech_detector_and_the_speaker_model() {
        let dir = tempfile::tempdir().unwrap();
        let r = build(&inputs(dir.path()), &|_| None);
        let ids: Vec<&str> = r
            .models
            .iter()
            .filter(|m| m.family == Family::VoiceDetector)
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["silero-vad-v6.2", crate::speaker::models::campplus::SPEC.id]
        );
        let s = r
            .models
            .iter()
            .find(|m| m.id == crate::speaker::models::campplus::SPEC.id)
            .unwrap();
        assert!(s.installed);
        assert_eq!(s.loaded, Some(false));
    }

    #[test]
    fn live_figures_come_from_the_processes() {
        let dir = tempfile::tempdir().unwrap();
        let resident = |pid: u32| match pid {
            4242 => Some(1_600_000_000),
            4343 => Some(8_700_000_000),
            1000 => Some(1_200_000_000),
            _ => None,
        };
        let r = build(&inputs(dir.path()), &resident);
        let get = |id: &str| r.models.iter().find(|m| m.id == id).unwrap();
        let z = get("zonos3-mini");
        assert_eq!(z.loaded, Some(true));
        assert!(z.in_use);
        assert_eq!(z.live_resident_bytes, Some(1_600_000_000));
        assert!(z.fit.is_none(), "loaded: no fit verdict");
        let o = get("omnivoice");
        assert_eq!(o.loaded, Some(false));
        let f = o.fit.as_ref().unwrap();
        // 4 GB needed, 5 GB available: under footprint + 1.5 GB.
        assert_eq!((f.verdict, f.needed_bytes), ("tight", 4_000_000_000));
        let g = get("gemma-4-12b-it-q4_k_m");
        assert_eq!(g.live_resident_bytes, Some(8_700_000_000));
        assert_eq!(g.context_tokens, Some(16_384));
        assert_eq!(g.parameters.as_deref(), Some("12B"));
        let q = get("qwen3.5-9b-q4_k_m");
        assert_eq!(q.loaded, Some(false));
        // 6.4 GB needed, 5 GB available: over 75 %, under footprint + 1.5 GB.
        assert_eq!(q.fit.as_ref().unwrap().verdict, "tight");
        let w = get("whisper-large-v3-turbo-q5_0");
        assert!(w.in_use && w.loaded == Some(true) && w.live_resident_bytes.is_none());
        assert!(w.live_note.as_deref().unwrap().contains("app's process"));
        // The loaded speech-to-text model says where it runs; the others
        // say nothing.
        assert_eq!(w.runs_on.as_deref(), Some("Vulkan0"));
        assert!(get("whisper-base").runs_on.is_none() && g.runs_on.is_none());
        assert_eq!(r.machine.app_resident_bytes, Some(1_200_000_000));
        assert!(r.machine.app_note.contains("cannot be split"));
        assert_eq!(
            r.processes[1].model.as_deref(),
            Some("gemma-4-12b-it-q4_k_m")
        );
        // Not installed here (an empty folder).
        assert!(!get("whisper-base").installed);
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["models"][0]["memory"]["source"], "measured");
        assert_eq!(v["models"][0]["family"], "voice");
    }

    #[test]
    fn without_a_reading_the_fit_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let mut i = inputs(dir.path());
        i.available_bytes = None;
        i.processes.clear();
        i.llm_loaded = None;
        let r = build(&i, &|_| None);
        let g = r
            .models
            .iter()
            .find(|m| m.id == "gemma-4-12b-it-q4_k_m")
            .unwrap();
        assert_eq!(g.fit.as_ref().unwrap().verdict, "unknown");
        assert_eq!(gb(9_500_000_000), "9.5 GB");
        assert_eq!(gb(50_000_000), "50 MB");
        assert_eq!(gb(885_098), "1 MB");
    }
}
