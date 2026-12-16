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

//! Text-to-speech models described by manifests shipped with the app, run
//! by one generic Python engine ([`PythonTts`]).
//!
//! Each model lives in `crates/engine/tts-models/<id>/`: `manifest.toml`
//! (what it is, its licences, its capabilities and preset voices, the exact
//! files to download with their sizes and SHA-256, its memory with the
//! source of the figure, its residency class), its own Python project
//! (`pyproject.toml` and `uv.lock`, pinned by hash: installed with
//! `uv sync --frozen` into `<root>/python-envs/<id>/`, never shared, so torch
//! pins never collide) and a short `adapter.py`, which the shared
//! `host.py` drives over the sidecar's JSON-lines protocol.
//!
//! **Compiled in.** The manifests, projects and adapters are `include_str!`
//! data: nothing is read from the network or from a model, and the
//! assistant can only name one of them (`ModelId`, validated against the catalogue). Every file a
//! model needs is fetched by the Rust downloader (resumable, size and hash
//! checked) and the adapter runs offline (`host.py` refuses every socket).
//!
//! The built-in models (OmniVoice, ZONOS3-Mini) are entries of the same
//! format, run by engine kinds of their own ([`EngineKind`]), data only
//! ([`BUILT_IN`]); user entries (`catalogue.rs`) join at startup.
//!
//! A manifest that does not parse or validate is skipped with a log line;
//! a test (`shipped_manifests_are_valid`) makes that a build failure.

mod engine;
pub use engine::{PythonTts, PythonTtsParts, SAMPLE_TEXTS, installed_selection, sample_text};
pub(crate) use engine::{local_source as local_file_source, place_local as place_local_file};

use crate::facts::MemoryNeed;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The shared protocol host every adapter runs under.
pub const HOST_PY: &str = include_str!("../../tts-models/host.py");

/// One model's shipped sources, embedded in the binary.
#[derive(Debug, Clone, Copy)]
pub struct Shipped {
    pub dir: &'static str,
    pub manifest: &'static str,
    pub pyproject: &'static str,
    pub lock: &'static str,
    pub adapter: &'static str,
}

macro_rules! shipped {
    ($dir:literal) => {
        Shipped {
            dir: $dir,
            manifest: include_str!(concat!("../../tts-models/", $dir, "/manifest.toml")),
            pyproject: include_str!(concat!("../../tts-models/", $dir, "/pyproject.toml")),
            lock: include_str!(concat!("../../tts-models/", $dir, "/uv.lock")),
            adapter: include_str!(concat!("../../tts-models/", $dir, "/adapter.py")),
        }
    };
}

/// The entries run by an engine kind of their own (not `python-host`):
/// data only, no Python project of theirs to ship. (folder, `manifest.toml`)
pub const BUILT_IN: &[(&str, &str)] = &[
    (
        "omnivoice",
        include_str!("../../tts-models/omnivoice/manifest.toml"),
    ),
    (
        "zonos3-mini",
        include_str!("../../tts-models/zonos3-mini/manifest.toml"),
    ),
    (
        "chatterbox-mtl",
        include_str!("../../tts-models/chatterbox-mtl/manifest.toml"),
    ),
    (
        "voxtral-tts",
        include_str!("../../tts-models/voxtral-tts/manifest.toml"),
    ),
    (
        "ming-3.0-tts-0.5b",
        include_str!("../../tts-models/ming-3.0-tts-0.5b/manifest.toml"),
    ),
    (
        "breeze-tts-2",
        include_str!("../../tts-models/breeze-tts-2/manifest.toml"),
    ),
    (
        "fish-audio-s2-pro",
        include_str!("../../tts-models/fish-audio-s2-pro/manifest.toml"),
    ),
    (
        "magpie-tts-357m",
        include_str!("../../tts-models/magpie-tts-357m/manifest.toml"),
    ),
    (
        "phonon-31m-en",
        include_str!("../../tts-models/phonon-31m-en/manifest.toml"),
    ),
    (
        "voxcpm2",
        include_str!("../../tts-models/voxcpm2/manifest.toml"),
    ),
    (
        "qwen3-tts-audiocpp",
        include_str!("../../tts-models/qwen3-tts-audiocpp/manifest.toml"),
    ),
];

/// Ids of entries an earlier version shipped and this one does not: the
/// PyTorch Qwen3-TTS entry gave way to the audio.cpp one on 2026-12-06.
/// What such a model made keeps its label where it is only a record (a
/// generated clip, [`crate::ModelId::retired`]); its voices cannot speak and
/// are not listed, and its files stay on disk until the user removes them
/// (the Artifacts screen's added-models rows).
pub const RETIRED: &[&str] = &["qwen3-tts-base-0.6b"];

/// Every `python-host` model shipped, in display order (after [`BUILT_IN`]).
pub const SHIPPED: &[Shipped] = &[shipped!("kokoro"), shipped!("pocket-tts")];

// ------------------------------------------------------------- engine kind

/// What runs an entry. Kinds are code (how to start and talk to a runtime,
/// its safety, the mapping of declared values to its request); an entry
/// selects one and gives it configuration, never code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EngineKind {
    /// `host.py` and a shipped `adapter.py` in the entry's own (or its
    /// adapter's) pinned Python environment ([`PythonTts`]).
    #[default]
    PythonHost,
    /// OmniVoice's own sidecar (`sidecar.rs`, `crates/engine/sidecar/`).
    OmnivoiceSidecar,
    /// ZONOS3-Mini's native server (`zonos/`).
    ZonosServer,
    /// `chatterbox-server`, the resident server of our ggml port of
    /// Chatterbox (`chatterbox/`).
    ChatterboxServer,
    /// `audiocpp_server`, audio.cpp's server, with the entry's one GGUF
    /// file (`audiocpp/`).
    AudiocppServer,
}

impl EngineKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PythonHost => "python-host",
            Self::OmnivoiceSidecar => "omnivoice-sidecar",
            Self::ZonosServer => "zonos-server",
            Self::ChatterboxServer => "chatterbox-server",
            Self::AudiocppServer => "audiocpp-server",
        }
    }

    /// The user may remove a model of this kind: its files and environment
    /// are its own folders, which the kind knows how to delete.
    pub fn removable(self) -> bool {
        self == Self::PythonHost
    }

    /// Bytes of a runtime the kind installs besides the entry's files and
    /// environment (an estimate per platform).
    pub fn runtime_bytes(self) -> u64 {
        match self {
            Self::ZonosServer => crate::zonos::RUNTIME_BYTES_ESTIMATE,
            Self::ChatterboxServer => crate::chatterbox::runtime_bytes(),
            Self::AudiocppServer => crate::audiocpp::runtime_bytes_estimate(),
            Self::PythonHost | Self::OmnivoiceSidecar => 0,
        }
    }
}

// ---------------------------------------------------------------- manifest

/// `manifest.toml`: one catalogue entry ("Model catalogue" in AGENTS.md).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The model id (`ModelId`'s string): lowercase letters, digits, '-'.
    pub id: String,
    /// The engine kind that runs it.
    #[serde(default)]
    pub engine: EngineKind,
    /// A user entry of kind `python-host`: the shipped entry whose pinned
    /// Python project and adapter it reuses (configuration only). Absent
    /// for a shipped entry, which has its own.
    #[serde(default)]
    pub adapter: Option<String>,
    /// Product name, not translated.
    pub name: String,
    /// One English sentence: what it is and what it does.
    pub description: String,
    /// The model's upstream pages (code, model card).
    pub upstream: Vec<String>,
    /// Stored as `engine` in `voice.json`, for diagnostics.
    pub engine_tag: String,
    /// File name of a voice profile inside the voice's folder.
    pub profile_file: String,
    /// Output sample rate, in Hz.
    pub sample_rate: u32,
    /// What memory rule it follows.
    pub residency: ResidencyClass,
    /// Devices to try, in order: `mps`, `cuda`, `cpu` (required for
    /// `python-host`; a native runtime picks its own backend).
    #[serde(default)]
    pub devices: Vec<String>,
    /// The Python interpreter range (`python-host`, and OmniVoice's sidecar).
    #[serde(default)]
    pub python: Option<PythonSpec>,
    pub license: License,
    pub capabilities: Capabilities,
    /// Ready-made voices (empty for a model that only clones).
    #[serde(default)]
    pub presets: Vec<Preset>,
    /// Variants of the same family that are not shipped (or shipped as
    /// their own manifest): what each offers and weighs, for the assistant.
    #[serde(default)]
    pub family: Vec<FamilyMember>,
    /// The files to download, each pinned. May be empty when the entry
    /// takes a whole repository snapshot instead ([`Snapshot`]).
    #[serde(default)]
    pub files: Vec<ModelFile>,
    /// A whole Hugging Face repository at a pinned revision, listed at
    /// install (each file's size checked against the listing).
    #[serde(default)]
    pub snapshot: Option<Snapshot>,
    pub memory: MemorySpec,
    /// The Python environment (or runtime) installed besides the files.
    #[serde(default)]
    pub environment: Option<EnvironmentSpec>,
    /// The code the runtime takes for each language it speaks (ZONOS's
    /// text normalisation), when it needs one.
    #[serde(default)]
    pub language_codes: std::collections::BTreeMap<String, String>,
    /// Configuration the entry gives its engine kind (the kind's module
    /// says which keys it reads).
    #[serde(default)]
    pub engine_options: std::collections::BTreeMap<String, String>,
    /// The app designs voices with it (OmniVoice's voice design,
    /// `design.rs`): the New voice flow's "designed" mode is offered. Needs
    /// [`Manifest::voice_design`].
    #[serde(default)]
    pub designs_voices: bool,
    /// The model can make a voice from a written description rather than a
    /// recording, with where that is stated: shown in the catalogue (Models
    /// screen, `describe_models`) whether or not the app offers it
    /// (`designs_voices`).
    #[serde(default)]
    pub voice_design: Option<VoiceDesign>,
    /// The app ships default voices made for it (`default_voices.rs`).
    #[serde(default)]
    pub default_voices: bool,
    /// Other ways its name is said (lower case), besides its name, id and
    /// first word: proper names, the same in every language.
    #[serde(default)]
    pub spoken_names: Vec<String>,
    /// Extra environment variables for the adapter process (non-secret
    /// tuning such as `PYTORCH_MPS_LOW_WATERMARK_RATIO`).
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// Facts recorded with their date, for the record.
    #[serde(default)]
    pub notes: Vec<String>,
    /// What the user may set (`model_params`), passed to the adapter's
    /// `generate` as keyword arguments; only what the adapter takes.
    #[serde(default)]
    pub parameters: Vec<crate::model_params::ModelParam>,
    /// Upstream's access terms, when some of its files are gated on
    /// Hugging Face (`gated = true`): shown on the install card.
    #[serde(default)]
    pub gate: Option<Gate>,
    /// Offered by the first-run wizard as the first voice model, with its
    /// ready-made voices (`first_voice`).
    #[serde(default)]
    pub first_run: bool,
    /// Offered by the first-run wizard too, in its list of other models
    /// rather than as a line of its own, and only where it speaks the
    /// wizard's language (`first_voice`).
    #[serde(default)]
    pub first_run_others: bool,
    /// What it runs on, besides its memory (`hardware::support`).
    #[serde(default)]
    pub hardware: Option<HardwareSpec>,
    /// The archive its ready-made voice profiles are published in
    /// (`voice_pack.rs`): the presets with a `profile` name its files.
    #[serde(default)]
    pub voice_pack: Option<VoicePack>,
}

/// Ready-made voice profiles published as one archive (a release asset),
/// pinned: downloaded with the model, each profile checked against the
/// size and SHA-256 its preset declares.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoicePack {
    pub url: String,
    /// Bytes of the archive.
    pub size: u64,
    pub sha256: String,
    /// The credits file inside it, kept beside the profiles.
    pub attribution: String,
    /// What made the profiles and what is known of them (who computed
    /// them, with which weights, what was checked).
    pub note: String,
}

impl VoicePack {
    /// The archive's own name, the last segment of its URL.
    pub fn file_name(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or("")
    }
}

/// What an entry says of the model's voice design (a voice made from a
/// written description), as `ModelInfo::voice_design` and the facts show
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceDesign {
    /// Where it is stated or measured (upstream's card, the runtime's model
    /// description, a trial of ours), in English.
    pub source: String,
    /// Run and checked by a trial of ours; false: stated only, not tried.
    pub verified: bool,
    /// The app offers it (the entry's `designs_voices`); filled from the
    /// entry, never written in it.
    #[serde(default, skip_deserializing)]
    pub offered: bool,
}

/// A ready-made voice's profile inside the entry's [`VoicePack`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetProfile {
    /// Its plain file name in the archive.
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

/// The graphics backends an entry runs on and the video memory it takes
/// there: facts with their source, like `[memory]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HardwareSpec {
    /// The backends it was run on or is stated to run on, among
    /// [`GPU_BACKENDS`]. Empty: the processor only.
    #[serde(default)]
    pub gpu: Vec<String>,
    /// It runs on the processor alone (slower), without a graphics adapter.
    pub cpu: bool,
    /// Dedicated video memory it holds on a graphics adapter, when known.
    #[serde(default)]
    pub gpu_bytes: Option<u64>,
    /// Where each of these facts comes from (a measurement with its machine
    /// and date, or upstream's statement).
    pub note: String,
}

/// The graphics backends a `[hardware]` table may name.
pub const GPU_BACKENDS: &[&str] = &["metal", "vulkan", "cuda"];

/// A gated source: the user accepts these terms on the page with their
/// Hugging Face account, then downloads with their token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gate {
    /// Upstream's text, verbatim (English).
    pub terms: String,
    /// Where the terms are accepted.
    pub url: String,
}

/// Which install a file belongs to, for a model whose cloning parts are
/// separate from what its ready-made voices need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Variant {
    /// Needed to clone (and serves the ready-made voices too).
    Cloning,
    /// Serves the ready-made voices when the cloning parts are absent.
    Presets,
}

/// What is installed of a model split by language or variant: recorded in
/// its `.complete` marker.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Selection {
    /// ISO 639-1 codes, sorted.
    pub languages: Vec<String>,
    /// The cloning parts are installed.
    pub cloning: bool,
}

impl Selection {
    pub fn new(languages: impl IntoIterator<Item = String>, cloning: bool) -> Self {
        let mut languages: Vec<String> = languages.into_iter().collect();
        languages.sort();
        languages.dedup();
        Self { languages, cloning }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResidencyClass {
    /// Small: coexists with the local language model (like ZONOS3-Mini).
    Light,
    /// Like OmniVoice: never in memory next to the local language model,
    /// and checked against the available memory before it loads.
    LikeOmnivoice,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PythonSpec {
    /// `requires-python` of the project (checked against pyproject.toml).
    pub range: String,
    /// Downloaded by uv when no installed interpreter is in range.
    pub managed: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct License {
    /// SPDX id of the code's licence.
    pub code: String,
    pub code_url: String,
    /// SPDX id of the weights' licence.
    pub weights: String,
    pub weights_url: String,
    pub commercial_use: bool,
    /// Anything the user must know (watermark, attribution...).
    #[serde(default)]
    pub notice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capabilities {
    /// Builds a voice from a reference recording.
    pub clones: bool,
    /// Cloning needs the text of the recording.
    pub needs_transcript: bool,
    /// The reference length the model uses, in seconds (min, max).
    #[serde(default)]
    pub reference_secs: Option<(f64, f64)>,
    /// ISO 639-1 codes of every language it speaks.
    pub languages: Vec<String>,
    /// Audio can start before the whole sentence is generated.
    pub streaming: bool,
    /// A speaking-rate control the app uses (voice tuning `speed`).
    pub speed: bool,
    /// Other style controls upstream offers (not used by the app yet).
    #[serde(default)]
    pub style_controls: Vec<String>,
    /// Every output carries an inaudible watermark.
    #[serde(default)]
    pub watermark: bool,
    /// Speaks any language it is given (it guesses when unsure):
    /// `languages` lists the ones it is known for.
    #[serde(default)]
    pub all_languages: bool,
    /// The languages it was trained or fine-tuned specifically for, per its
    /// upstream card (ISO 639-1). Empty, the default: a general model.
    /// Lists put the models made for the user's language first.
    #[serde(default)]
    pub optimised_for: Vec<String>,
    /// Generates the new text as the continuation of the reference's audio
    /// (`reference_edges`): absent means "when it needs a transcript".
    #[serde(default)]
    pub continues_from_reference: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    /// Upstream's id ("ff_siwis").
    pub id: String,
    /// Display name.
    pub name: String,
    /// ISO 639-1 code.
    pub language: String,
    /// "female", "male", or absent when upstream does not say.
    #[serde(default)]
    pub gender: Option<String>,
    /// Upstream's own quality note, when it gives one.
    #[serde(default)]
    pub note: Option<String>,
    /// SPDX id of the voice's own licence (the recording it was made
    /// from), when it differs from the weights' or upstream states it;
    /// "unknown" when upstream does not say.
    #[serde(default)]
    pub licence: Option<String>,
    /// Where the voice comes from (dataset, speaker), to credit it.
    #[serde(default)]
    pub credit: Option<String>,
    /// The recording's page.
    #[serde(default)]
    pub source: Option<String>,
    /// Upstream's default voice for its language: preselected.
    #[serde(default)]
    pub language_default: bool,
    /// A voice cloned from one of the recordings shipped with the app
    /// (`reference_voices`), by its key ("fr_f"), for a model that clones.
    /// Absent: a voice embedded in the model, named by `id`. The preset
    /// then repeats the recording's `licence`, `credit` and `source`.
    #[serde(default)]
    pub reference: Option<String>,
    /// The voice's own name in the model, when `id` is not it: a model
    /// whose few voices speak every language lists one preset per language
    /// for the same voice. Absent: `id`.
    #[serde(default)]
    pub voice: Option<String>,
    /// A voice profile computed ahead from a free recording and published
    /// in the entry's `[voice_pack]`: adopting the voice copies it. The
    /// preset then states the recording's `licence`, `credit` and `source`.
    /// The engine's own business: not part of what the window is sent.
    #[serde(default, skip_serializing)]
    pub profile: Option<PresetProfile>,
}

impl Preset {
    /// The name the runtime takes for this voice.
    pub fn runtime_voice(&self) -> &str {
        self.voice.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyMember {
    pub name: String,
    /// What it offers (clone, presets, design...).
    pub offers: String,
    /// Download of the weights, in bytes, when known.
    #[serde(default)]
    pub download_bytes: Option<u64>,
    /// The manifest id when the app ships it.
    #[serde(default)]
    pub manifest: Option<String>,
    pub url: String,
}

/// A whole repository at a pinned revision.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub repo: String,
    /// A 40-character commit.
    pub revision: String,
    /// Bytes of every file at that revision.
    pub size: u64,
    /// How the size was obtained.
    pub note: String,
}

/// One file to download, into `<models>/tts/<id>/<path>`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFile {
    /// Where it goes, relative to the model folder.
    pub path: String,
    /// A Hugging Face file: repo, pinned revision, path in the repo.
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(default)]
    pub repo_path: Option<String>,
    /// Or any HTTPS URL (a GitHub release asset).
    #[serde(default)]
    pub url: Option<String>,
    pub size: u64,
    /// Empty only for a gated file whose hash the Hub does not show without
    /// a token: resolved at install from the pinned revision.
    #[serde(default)]
    pub sha256: String,
    /// Needed only for this language (ISO 639-1).
    #[serde(default)]
    pub language: Option<String>,
    /// Needed only for cloning, or only without the cloning parts.
    #[serde(default)]
    pub variant: Option<Variant>,
    /// Its source needs a Hugging Face token whose account accepted the
    /// model's terms (`Manifest::gate`).
    #[serde(default)]
    pub gated: bool,
}

impl ModelFile {
    /// The HTTPS URL to fetch it from.
    pub fn source_url(&self, hf_endpoint: &str) -> Option<String> {
        if let Some(u) = &self.url {
            return Some(u.clone());
        }
        let (repo, rev) = (self.repo.as_ref()?, self.revision.as_ref()?);
        let path = self.repo_path.as_deref().unwrap_or(&self.path);
        Some(format!("{hf_endpoint}/{repo}/resolve/{rev}/{path}"))
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemorySpec {
    /// measured, estimated or unknown (see `facts.rs`).
    pub source: String,
    #[serde(default)]
    pub min_bytes: Option<u64>,
    #[serde(default)]
    pub max_bytes: Option<u64>,
    /// Measured: where and how. Estimated: the rule.
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentSpec {
    /// The Python environment on disk once installed, about.
    pub estimate_bytes: u64,
    /// How the figure was obtained.
    pub note: String,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Manifest = toml::from_str(text).map_err(|e| e.to_string())?;
        m.validate()?;
        Ok(m)
    }

    /// The audio.cpp session options the entry declares
    /// (`engine_options` keys `session.<family>.<key>`), as the server's
    /// `--session-option <family>.<key>=<value>` reads them.
    pub fn session_options(&self) -> Vec<(String, String)> {
        self.engine_options
            .iter()
            .filter_map(|(k, v)| Some((k.strip_prefix("session.")?.to_string(), v.clone())))
            .collect()
    }

    /// The rules a shipped manifest must follow. A missing licence, size,
    /// hash or memory source is an error.
    pub fn validate(&self) -> Result<(), String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= 40
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
        if !id_ok {
            return Err(format!("bad id {:?}", self.id));
        }
        if self.engine == EngineKind::PythonHost && BUILT_IN.iter().any(|(d, _)| *d == self.id) {
            return Err(format!("id {:?} is a built-in model", self.id));
        }
        let fail = |what: &str| Err(format!("{}: {what}", self.id));
        // A design the app offers is one the catalogue states; a statement
        // says where it comes from.
        match &self.voice_design {
            None if self.designs_voices => {
                return fail("designs_voices needs a voice_design saying where it is stated");
            }
            Some(d) if d.source.trim().len() < 20 => {
                return fail("voice_design needs a source saying where it is stated");
            }
            _ => {}
        }
        match self.engine {
            EngineKind::PythonHost => {
                if self.python.is_none() || self.environment.is_none() {
                    return fail("a python-host entry needs python and environment");
                }
                if self.devices.is_empty() {
                    return fail("devices must be among mps, cuda, cpu");
                }
                if self.snapshot.is_some() {
                    return fail("a python-host entry lists its files, not a snapshot");
                }
            }
            EngineKind::OmnivoiceSidecar => {
                if self.environment.is_none() {
                    return fail("the sidecar's environment estimate is required");
                }
            }
            EngineKind::ZonosServer => {
                if self.language_codes.is_empty() {
                    return fail("the server's language codes are required");
                }
            }
            EngineKind::ChatterboxServer => {
                // The server takes exactly two model files, named by their
                // place in the entry: T3 first, S3Gen second.
                if self.files.len() != 2 || self.snapshot.is_some() {
                    return fail("the server's two model files are required, T3 then S3Gen");
                }
            }
            EngineKind::AudiocppServer => {
                // The model file first; any other file sits beside it (a
                // voice the model reads from its own folder), so all come
                // from one repository at one revision.
                let same_source = self.files.iter().all(|f| {
                    f.repo.is_some()
                        && f.repo == self.files[0].repo
                        && f.revision == self.files[0].revision
                });
                if self.files.is_empty() || self.snapshot.is_some() || !same_source {
                    return fail(
                        "the server's model file is required first, its companions from the same repository and revision",
                    );
                }
                if ["family", "task"]
                    .iter()
                    .any(|k| self.engine_options.get(*k).is_none_or(|v| v.is_empty()))
                {
                    return fail("engine_options needs the server's family and task");
                }
                // A session option names the entry's own family, as the
                // server reads it (`<family>.<key>`), and has a value.
                let family = format!("session.{}.", self.engine_options["family"]);
                if self.engine_options.iter().any(|(k, v)| {
                    k.starts_with("session.")
                        && (!k.starts_with(&family)
                            || k.len() == family.len()
                            || v.trim().is_empty()
                            || v.contains(char::is_whitespace))
                }) {
                    return fail(
                        "a session option is session.<the entry's family>.<key> with a value",
                    );
                }
                if !self.capabilities.clones && self.presets.is_empty() {
                    return fail("an entry that does not clone needs ready-made voices");
                }
            }
        }
        if let Some(a) = &self.adapter
            && (self.engine != EngineKind::PythonHost || a.is_empty())
        {
            return fail("adapter names a shipped python-host entry");
        }
        if let Some(s) = &self.snapshot
            && (s.repo.trim().is_empty()
                || s.revision.len() != 40
                || !s.revision.chars().all(|c| c.is_ascii_hexdigit())
                || s.size == 0
                || s.note.trim().is_empty())
        {
            return fail(
                "a snapshot needs a repo, a pinned 40-character revision, a size and a note",
            );
        }
        for (l, code) in &self.language_codes {
            if !self.capabilities.languages.contains(l) || code.trim().is_empty() {
                return Err(format!(
                    "{}: language code for {l:?}, a language the model does not list",
                    self.id
                ));
            }
        }
        crate::model_params::validate(&self.parameters).map_err(|e| format!("{}: {e}", self.id))?;
        if self.name.trim().is_empty() || self.description.trim().is_empty() {
            return fail("name and description are required");
        }
        let l = &self.license;
        if [&l.code, &l.code_url, &l.weights, &l.weights_url]
            .iter()
            .any(|s| s.trim().is_empty())
        {
            return fail(
                "the licence of the code and of the weights, with their URLs, is required",
            );
        }
        if !l.code_url.starts_with("https://") || !l.weights_url.starts_with("https://") {
            return fail("licence URLs must be https");
        }
        if self.upstream.is_empty() || self.upstream.iter().any(|u| !u.starts_with("https://")) {
            return fail("upstream URLs (https) are required");
        }
        if self.files.is_empty() && self.snapshot.is_none() {
            return fail("no file to download");
        }
        for f in &self.files {
            if !crate::models::safe_relative(&f.path) {
                return Err(format!("{}: unsafe path {:?}", self.id, f.path));
            }
            if f.size == 0 {
                return Err(format!("{}: {} has no size", self.id, f.path));
            }
            let resolved_later = f.gated && f.sha256.is_empty();
            if !resolved_later
                && (f.sha256.len() != 64 || !f.sha256.chars().all(|c| c.is_ascii_hexdigit()))
            {
                return Err(format!("{}: {} has no SHA-256", self.id, f.path));
            }
            if f.gated && (f.repo.is_none() || self.gate.is_none()) {
                return Err(format!(
                    "{}: {} is gated: it needs a Hugging Face repo and the manifest a [gate]",
                    self.id, f.path
                ));
            }
            if let Some(l) = &f.language
                && !self.capabilities.languages.contains(l)
            {
                return Err(format!(
                    "{}: {} is for {l:?}, a language the model does not list",
                    self.id, f.path
                ));
            }
            if f.variant.is_some() && !self.capabilities.clones {
                return Err(format!(
                    "{}: {} has a variant, but the model does not clone",
                    self.id, f.path
                ));
            }
            match (&f.url, &f.repo, &f.revision) {
                (Some(u), None, None) if u.starts_with("https://") => {}
                (None, Some(_), Some(rev)) if rev.len() == 40 => {}
                _ => {
                    return Err(format!(
                        "{}: {} needs an https url, or a repo with a pinned 40-character revision",
                        self.id, f.path
                    ));
                }
            }
        }
        let mut paths: Vec<&str> = self.files.iter().map(|f| f.path.as_str()).collect();
        paths.sort();
        paths.dedup();
        if paths.len() != self.files.len() {
            return fail("two files share a path");
        }
        match self.memory.source.as_str() {
            "measured" => {
                let (Some(lo), Some(hi)) = (self.memory.min_bytes, self.memory.max_bytes) else {
                    return fail("measured memory needs min_bytes and max_bytes");
                };
                if lo == 0 || hi < lo {
                    return fail("measured memory range is not valid");
                }
                if self.memory.note.as_deref().is_none_or(|n| n.len() < 20) {
                    return fail("measured memory needs a note saying where and how");
                }
            }
            "estimated" => {
                if self.memory.max_bytes.is_none_or(|b| b == 0) {
                    return fail("estimated memory needs max_bytes");
                }
                if self.memory.note.as_deref().is_none_or(|n| n.len() < 20) {
                    return fail("estimated memory needs the rule used");
                }
            }
            "unknown" => {}
            _ => return fail("memory.source must be measured, estimated or unknown"),
        }
        if let Some(e) = &self.environment
            && (e.estimate_bytes == 0 || e.note.trim().is_empty())
        {
            return fail("environment size estimate and its note are required");
        }
        if self.capabilities.languages.is_empty() {
            return fail("languages are required");
        }
        if !self.capabilities.clones && self.presets.is_empty() {
            return fail("a model that does not clone needs preset voices");
        }
        if self.capabilities.needs_transcript && !self.capabilities.clones {
            return fail("needs_transcript without cloning");
        }
        if let Some(g) = &self.gate
            && (g.terms.trim().len() < 20 || !g.url.starts_with("https://"))
        {
            return fail("the gate needs upstream's terms and an https page");
        }
        for (i, p) in self.presets.iter().enumerate() {
            if p.language_default
                && self.presets[..i]
                    .iter()
                    .any(|q| q.language_default && q.language == p.language)
            {
                return Err(format!(
                    "{}: two default voices for {:?}",
                    self.id, p.language
                ));
            }
            if p.source
                .as_deref()
                .is_some_and(|u| !u.starts_with("https://"))
            {
                return Err(format!(
                    "{}: preset {:?} source must be https",
                    self.id, p.id
                ));
            }
            let ok = !p.id.is_empty()
                && p.id.len() <= 64
                && p.id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            if !ok || p.name.trim().is_empty() || p.language.is_empty() {
                return Err(format!("{}: bad preset {:?}", self.id, p.id));
            }
            if p.voice
                .as_deref()
                .is_some_and(|v| v.trim().is_empty() || p.reference.is_some())
            {
                return Err(format!("{}: preset {:?} voice", self.id, p.id));
            }
            if let Some(f) = &p.profile {
                let bad =
                    |what: &str| Err(format!("{}: preset {:?} (profile): {what}", self.id, p.id));
                if self.voice_pack.is_none() {
                    return bad("the entry has no voice_pack");
                }
                if p.reference.is_some() || p.voice.is_some() {
                    return bad(
                        "a profile is neither a shipped recording nor a voice of the model",
                    );
                }
                if !crate::zonos::runtime::plain_name(&f.file)
                    || f.size == 0
                    || !is_sha256(&f.sha256)
                {
                    return bad("a plain file name, a size and a SHA-256 are required");
                }
                if self.presets[..i]
                    .iter()
                    .any(|q| q.profile.as_ref().is_some_and(|g| g.file == f.file))
                {
                    return bad("two presets share a file");
                }
                // A voice made from someone's recording says whose, under
                // which licence, and where the recording is.
                let stated =
                    |x: &Option<String>| x.as_deref().is_some_and(|v| !v.trim().is_empty());
                if !stated(&p.licence) || !stated(&p.credit) || !stated(&p.source) {
                    return bad("licence, credit and source are required");
                }
                if !matches!(p.gender.as_deref(), Some("female" | "male")) {
                    return bad("gender is required");
                }
                if !self.capabilities.languages.contains(&p.language) {
                    return bad("its language is not one the model lists");
                }
            }
            if let Some(key) = &p.reference {
                let bad = |what: &str| {
                    Err(format!(
                        "{}: preset {:?} (recording {key:?}): {what}",
                        self.id, p.id
                    ))
                };
                if !self.capabilities.clones {
                    return bad("the model does not clone");
                }
                let Some(r) = crate::reference_voices::get(key) else {
                    return bad("no such recording is shipped");
                };
                if p.language != r.language || p.gender.as_deref() != Some(r.gender.as_str()) {
                    return bad("language or gender differs from the recording's");
                }
                if !self.capabilities.languages.contains(&p.language) {
                    return bad("its language is not one the model lists");
                }
                // The catalogue says where each voice comes from, and says
                // the same as the recording's own record.
                if p.licence.as_deref() != Some(r.source.licence.as_str())
                    || p.credit.as_deref() != Some(r.source.attribution.as_str())
                    || p.source.as_deref() != Some(r.source.url.as_str())
                {
                    return bad("licence, credit and source must be the recording's");
                }
                if let Some((lo, hi)) = self.capabilities.reference_secs
                    && !(lo..=hi).contains(&r.secs)
                {
                    return bad("the recording's length is outside reference_secs");
                }
            }
        }
        if let Some(h) = &self.hardware {
            if h.gpu.iter().any(|b| !GPU_BACKENDS.contains(&b.as_str())) {
                return fail("hardware.gpu must be among metal, vulkan, cuda");
            }
            if h.gpu.is_empty() && !h.cpu {
                return fail("hardware names no backend at all");
            }
            if h.note.trim().len() < 20 || h.gpu_bytes == Some(0) {
                return fail("hardware needs a note saying where its facts come from");
            }
        }
        if let Some(v) = &self.voice_pack {
            // Only a kind whose voice profile is a file its runtime reads
            // can be handed one computed ahead.
            if self.engine != EngineKind::ChatterboxServer {
                return fail("voice_pack: this engine kind takes no ready-made profile");
            }
            if !v.url.starts_with("https://")
                || !crate::zonos::runtime::plain_name(v.file_name())
                || v.size == 0
                || !is_sha256(&v.sha256)
                || !crate::zonos::runtime::plain_name(&v.attribution)
                || v.note.trim().len() < 20
            {
                return fail(
                    "voice_pack needs an https url, a size, a SHA-256, its credits file and a note",
                );
            }
            if !self.presets.iter().any(|p| p.profile.is_some()) {
                return fail("voice_pack without a preset that names one of its profiles");
            }
        }
        if self.first_run && self.first_run_others {
            return fail("first_run and first_run_others are one or the other");
        }
        if self
            .devices
            .iter()
            .any(|d| !["mps", "cuda", "cpu"].contains(&d.as_str()))
        {
            return fail("devices must be among mps, cuda, cpu");
        }
        if !self.profile_file.starts_with("voice.")
            || self.profile_file.contains('/')
            || self.profile_file == "voice.json"
        {
            return fail("profile_file must be voice.<ext> (not voice.json)");
        }
        Ok(())
    }

    /// Bytes of the files to download for a full install (every language;
    /// the cloning parts rather than their presets-only twins).
    pub fn download_bytes(&self) -> u64 {
        self.bytes_for(&self.full_selection())
            + self.snapshot.as_ref().map_or(0, |s| s.size)
            + self.voice_pack.as_ref().map_or(0, |v| v.size)
    }

    /// The environment's estimate, if it has one.
    pub fn environment_bytes(&self) -> u64 {
        self.environment.as_ref().map_or(0, |e| e.estimate_bytes)
    }

    /// Some files are needed for one language only, or for one variant.
    pub fn split(&self) -> bool {
        self.files
            .iter()
            .any(|f| f.language.is_some() || f.variant.is_some())
    }

    /// Every language, cloning included when the model clones.
    pub fn full_selection(&self) -> Selection {
        Selection::new(
            self.capabilities.languages.iter().cloned(),
            self.capabilities.clones,
        )
    }

    /// The files of `sel`.
    pub fn files_for<'a>(&'a self, sel: &'a Selection) -> impl Iterator<Item = &'a ModelFile> {
        self.files.iter().filter(move |f| {
            f.language
                .as_ref()
                .is_none_or(|l| sel.languages.contains(l))
                && match f.variant {
                    None => true,
                    Some(Variant::Cloning) => sel.cloning,
                    Some(Variant::Presets) => !sel.cloning,
                }
        })
    }

    pub fn bytes_for(&self, sel: &Selection) -> u64 {
        self.files_for(sel).map(|f| f.size).sum()
    }

    /// Cloning needs files that only a Hugging Face token can fetch.
    pub fn cloning_gated(&self) -> bool {
        self.files
            .iter()
            .any(|f| f.variant == Some(Variant::Cloning) && f.gated)
    }

    /// Something to install needs a token.
    pub fn gated(&self) -> bool {
        self.files.iter().any(|f| f.gated)
    }

    /// The languages that have files of their own (empty for a model that
    /// is not split by language).
    pub fn component_languages(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .capabilities
            .languages
            .iter()
            .filter(|l| self.files.iter().any(|f| f.language.as_ref() == Some(*l)))
            .cloned()
            .collect();
        v.dedup();
        v
    }

    /// Whether it generates the new text as the continuation of its
    /// reference (the reference must end at a pause).
    pub fn continues_from_reference(&self) -> bool {
        self.capabilities
            .continues_from_reference
            .unwrap_or(self.capabilities.needs_transcript)
    }

    /// Upstream's default voice for `language`, else its first one.
    pub fn default_preset(&self, language: &str) -> Option<&Preset> {
        self.presets
            .iter()
            .find(|p| p.language == language && p.language_default)
            .or_else(|| self.presets.iter().find(|p| p.language == language))
    }

    /// Download plus the environment estimate.
    pub fn install_bytes(&self) -> u64 {
        self.download_bytes() + self.environment_bytes() + self.engine.runtime_bytes()
    }

    pub fn memory_need(&'static self) -> MemoryNeed {
        let m = &self.memory;
        let note: &'static str = m.note.as_deref().unwrap_or("");
        match m.source.as_str() {
            "measured" => MemoryNeed::Measured {
                min_bytes: m.min_bytes.unwrap_or(0),
                max_bytes: m.max_bytes.unwrap_or(0),
                note,
            },
            "estimated" => MemoryNeed::Estimated {
                bytes: m.max_bytes.unwrap_or(0),
                rule: note,
            },
            _ => MemoryNeed::Unknown,
        }
    }

    pub fn speaks(&self, language: &str) -> bool {
        if self.capabilities.all_languages {
            return !language.is_empty();
        }
        self.capabilities.languages.iter().any(|l| l == language)
    }

    pub fn preset(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// [`Manifest::voice_design`], with whether the app offers it.
    pub fn design(&self) -> Option<VoiceDesign> {
        self.voice_design.clone().map(|d| VoiceDesign {
            offered: self.designs_voices,
            ..d
        })
    }

    /// Its ready-made voices for `language` (ISO 639-1, a region ignored)
    /// that are cloned from a recording shipped with the app (`reference`),
    /// the woman first: what an install creates on its own
    /// ([`crate::Engine::add_reference_voices`]). Empty for a model whose
    /// voices for that language are its own (embedded voices, profiles
    /// computed ahead, default voices) or that has none.
    pub fn reference_presets(&self, language: &str) -> Vec<&Preset> {
        let lang = language.split(['-', '_']).next().unwrap_or("");
        let mut out: Vec<&Preset> = self
            .presets
            .iter()
            .filter(|p| p.reference.is_some() && p.language == lang)
            .collect();
        out.sort_by_key(|p| p.gender.as_deref() != Some("female"));
        out
    }

    /// Where its files go under the models root.
    pub fn model_dir(&self, models_root: &Path) -> PathBuf {
        models_root.join("tts").join(&self.id)
    }

    /// Where its Python environment goes under the app root: its adapter's
    /// for a user entry, which reuses that pinned project.
    pub fn env_dir(&self, root: &Path) -> PathBuf {
        root.join("python-envs")
            .join(self.adapter.as_deref().unwrap_or(&self.id))
    }

    /// The shipped sources this entry runs with (its own, or its adapter's).
    pub fn shipped(&self) -> Option<&'static Shipped> {
        if self.engine != EngineKind::PythonHost {
            return None;
        }
        let dir = self.adapter.as_deref().unwrap_or(&self.id);
        SHIPPED.iter().find(|s| s.dir == dir)
    }
}

/// A lower-case SHA-256 in hexadecimal.
fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// The catalogue: every valid entry, in display order: the built-in
/// kinds' entries, the shipped `python-host` ones, then the user's
/// (registered by [`register_user_entries`]). Entries live for the whole
/// process (`'static`), so a [`crate::ModelId`] can borrow its id.
static CATALOGUE: LazyLock<std::sync::RwLock<Vec<&'static Manifest>>> = LazyLock::new(|| {
    let mut v: Vec<&'static Manifest> = Vec::new();
    let shipped = SHIPPED.iter().map(|s| (s.dir, s.manifest));
    for (i, (dir, text)) in BUILT_IN.iter().copied().chain(shipped).enumerate() {
        let parsed = Manifest::parse(text).and_then(|m| {
            let built_in = i < BUILT_IN.len();
            if m.id != dir {
                Err(format!("{}: the folder is not named after the id", m.id))
            } else if built_in == (m.engine == EngineKind::PythonHost) {
                Err(format!(
                    "{}: engine kind does not match where it is shipped",
                    m.id
                ))
            } else if m.adapter.is_some() {
                Err(format!("{}: a shipped entry has its own sources", m.id))
            } else {
                Ok(m)
            }
        });
        match parsed {
            Ok(m) => v.push(Box::leak(Box::new(m))),
            Err(e) => log::error!("model catalogue entry {dir} skipped: {e}"),
        }
    }
    std::sync::RwLock::new(v)
});

/// Every entry of the catalogue, in display order.
pub fn entries() -> Vec<&'static Manifest> {
    CATALOGUE.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn entry(id: &str) -> Option<&'static Manifest> {
    CATALOGUE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .copied()
        .find(|m| m.id == id)
}

/// Every valid `python-host` entry, in display order.
pub fn manifests() -> impl Iterator<Item = &'static Manifest> {
    entries()
        .into_iter()
        .filter(|m| m.engine == EngineKind::PythonHost)
}

pub fn manifest(id: &str) -> Option<&'static Manifest> {
    entry(id).filter(|m| m.engine == EngineKind::PythonHost)
}

/// Adds valid user entries to the catalogue (an id already there is
/// skipped: the first one wins). Returns the ids added.
pub fn register_user_entries(list: Vec<Manifest>) -> Vec<String> {
    let mut cat = CATALOGUE.write().unwrap_or_else(|e| e.into_inner());
    let mut added = Vec::new();
    for m in list {
        if cat.iter().any(|e| e.id == m.id) {
            continue;
        }
        added.push(m.id.clone());
        cat.push(Box::leak(Box::new(m)));
    }
    added
}

/// The project written into a model's environment folder.
pub fn python_project(m: &'static Manifest) -> Option<crate::pyenv::PythonProject> {
    let s = m.shipped()?;
    let python = m.python.as_ref()?;
    Some(crate::pyenv::PythonProject {
        label: m.name.clone(),
        pyproject: s.pyproject,
        lock: s.lock,
        scripts: vec![("host.py", HOST_PY), ("adapter.py", s.adapter)],
        python_range: python.range.clone(),
        managed_python: python.managed.clone(),
    })
}

#[cfg(test)]
mod tests;
