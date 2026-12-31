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

//! One facade over everything, shaped after the setup, model and voice
//! commands of `src/lib/api.ts`, so each Tauri command is a one-liner.
//!
//! Two TTS models, each behind [`TtsEngine`]: OmniVoice (Python sidecar)
//! and ZONOS3-Mini (native server). Only one is in memory at a time: using
//! one stops the other first (see `use_model`).

use crate::artifacts::{Artifact, Layout};
use crate::chatterbox::{ChatterboxConfig, ChatterboxServer};
use crate::children::ChildRegistry;
use crate::clean::{AudioCleaner, CleanerInfo, CleaningRecord};
use crate::design::{
    DesignStore, DesignedPreview, DesignedSource, PREVIEW_WAV, VoiceSpec, design_text, preview_id,
};
use crate::error::{EngineError, Result};
use crate::llm::{
    LLM_MODEL_DIR_VAR, LLM_MODELS, LlamaRuntime, LlmEndpoint, LlmModel, LlmModelInfo,
    LlmRuntimeInfo, LlmServer, LlmServerConfig, default_llm_model, llm_model,
};
use crate::media::{ImportProgressFn, ImportedAudio, MediaImporter, MediaOptions};
use crate::models::{CHATTERBOX, DownloadProgress, ModelSpec, ModelStore, OMNIVOICE, ZONOS3_MINI};
use crate::progress::{
    LlmModelProgress, ModelProgress, ResidencyEvent, SetupProgress, SetupStep, StepStatus,
    SttModelProgress, UnloadReason, VoiceProgress, VoiceStage,
};
use crate::pyenv::PythonEnv;
use crate::registry::{ModelId, ModelInfo};
use crate::sidecar::{DevicePreference, LoadInfo, LogSink, Sidecar, SidecarConfig};
use crate::stt::WHISPER_SAMPLE_RATE;
use crate::stt::{SttModelInfo, Transcriber, Transcription};
use crate::tts::{
    CreateVoiceRequest, DesignRequest, GenerateInfo, GenerateOptions, GenerateRequest, ProgressFn,
    TtsEngine, VoiceInfo,
};
use crate::tts_models::{EngineKind, PythonTts, PythonTtsParts};
use crate::voices::{
    RefTextSource, ReferenceSource, Staging, VoiceMeta, VoiceStore, normalize_voice_name, now_unix,
};
use crate::zonos::conditions::{ReferenceConditions, measure_signal};
use crate::zonos::{Runtime, ZonosConfig, ZonosServer};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| EngineError::Internal(format!("background task failed: {e}")))
}

/// Receives [`ResidencyEvent`]s: what the memory rule loaded or unloaded.
pub type ResidencyListener = Arc<dyn Fn(ResidencyEvent) + Send + Sync>;

/// What may be in memory: one TTS model (or two when [`Hardware::can_coexist_tts`]
/// says the machine has enough memory to keep both resident), and the local
/// language model unless a heavy TTS model (OmniVoice) is resident.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Residency {
    tts: Option<ModelId>,
    tts_extra: Option<ModelId>,
    llm: bool,
}

impl Residency {
    fn has_tts(&self, model: ModelId) -> bool {
        self.tts == Some(model) || self.tts_extra == Some(model)
    }

    fn all_tts(&self) -> impl Iterator<Item = ModelId> {
        self.tts.into_iter().chain(self.tts_extra)
    }

    fn remove_tts(&mut self, model: ModelId) {
        if self.tts == Some(model) {
            self.tts = self.tts_extra.take();
        } else if self.tts_extra == Some(model) {
            self.tts_extra = None;
        }
    }
}

/// Non-blocking mirror of [`Residency`] plus any active voice separator,
/// read by [`Engine::runtime_snapshot`] without waiting behind a model switch.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct ResidencyLive {
    tts: Option<ModelId>,
    llm: bool,
    separator: Option<String>,
}

/// Clears a `Mutex<Option<T>>` slot on drop so cancelled or failing work never
/// leaves a stale entry behind.
struct ClearOnDrop<T> {
    slot: Arc<std::sync::Mutex<Option<T>>>,
}

impl<T> Drop for ClearOnDrop<T> {
    fn drop(&mut self) {
        if let Ok(mut g) = self.slot.lock() {
            *g = None;
        }
    }
}

/// Clears `ResidencyLive::separator` on drop.
struct ClearSeparatorResidency {
    live: Arc<std::sync::Mutex<ResidencyLive>>,
}

impl Drop for ClearSeparatorResidency {
    fn drop(&mut self) {
        if let Ok(mut g) = self.live.lock() {
            g.separator = None;
        }
    }
}

fn voice_stage_name(s: VoiceStage) -> &'static str {
    match s {
        VoiceStage::StartingEngine => "starting_engine",
        VoiceStage::LoadingModel => "loading_model",
        VoiceStage::Transcribing => "transcribing",
        VoiceStage::Cloning => "cloning",
        VoiceStage::Generating => "generating",
    }
}

/// One request's right to use the local language model: the endpoint to
/// call, and a share of the memory rule that keeps OmniVoice out while it
/// is held. Hold it for one chat request only: while any session lives,
/// OmniVoice cannot load (a generation or clone with it waits), and the
/// idle timer does not run.
pub struct LlmSession {
    pub endpoint: LlmEndpoint,
    pub model: &'static LlmModel,
    /// This request loaded the model although memory was tight.
    pub memory_warning: Option<crate::llm::MemoryShortfall>,
    /// `None` once [`LlmSession::yield_memory`] gave it up.
    _residency: Option<tokio::sync::OwnedRwLockReadGuard<Residency>>,
    _in_flight: crate::llm::InFlight,
}

impl LlmSession {
    /// For work nobody waits for (the prompt cache's warm-up): the model
    /// stays loaded and the idle clock counts this request, but the memory
    /// rule's lease is given back, so a voice model that needs the memory
    /// (OmniVoice) or another model switch does not wait behind it: they
    /// stop the server, and the request fails.
    pub fn yield_memory(mut self) -> Self {
        self._residency = None;
        self
    }
}

/// What [`Engine::clone_voice_with`] clones into.
#[derive(Debug, Clone, Copy)]
pub enum CloneTarget<'a> {
    /// A new voice.
    New {
        name: &'a str,
        language: &'a str,
        model: ModelId,
    },
    /// The voice with this id, in place, with its own model and language.
    Existing(&'a str),
    /// A new voice that takes the place of voice `id`, which has the same
    /// name and the same model (the user chose to overwrite it): its id,
    /// model and creation time stay, so whatever refers to it (settings,
    /// generated audio) still does; everything made from the old recording
    /// is replaced, and only once the new profile is complete.
    Overwrite {
        id: &'a str,
        name: &'a str,
        language: &'a str,
        model: ModelId,
    },
}

/// The text of a reference take, for [`Engine::clone_voice_with`]. Ignored by
/// a model that clones from the audio alone.
#[derive(Debug)]
pub enum RefText<'a> {
    /// What is said, as checked by the user; stored as
    /// [`RefTextSource::Confirmed`]. `None` or blank is `TranscriptRequired`
    /// for a model that needs a transcript.
    Given(Option<&'a str>),
    /// The user read `script`: Whisper transcribes `samples_16k` (the take,
    /// 16 kHz mono), with `script` as the fallback.
    Recording {
        samples_16k: Vec<f32>,
        script: &'a str,
    },
}

/// The reference text inside the engine: the caller's, or the sentence a
/// designed preview says (known exactly, stored as `designed`).
enum CloneText<'a> {
    Public(RefText<'a>),
    Designed(String),
}

/// Where a reference came from and what was done to it, kept with the voice
/// by [`Engine::clone_voice_with`]. On a re-clone both replace the saved ones.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Provenance {
    pub source: Option<ReferenceSource>,
    pub cleaning: Option<CleaningRecord>,
    /// With `cleaning`: a WAV of the reference before it was cleaned, kept
    /// with the voice as its `original.wav` (the reference cloned is then
    /// kept as `cleaned.wav`). Read only; the caller removes it.
    pub uncleaned: Option<PathBuf>,
    /// The group of voices made from the same recording this one joins
    /// (`KeptOriginal::group`); `None`: a group of its own.
    pub group: Option<String>,
}

impl From<Option<ReferenceSource>> for Provenance {
    fn from(source: Option<ReferenceSource>) -> Self {
        Self {
            source,
            ..Self::default()
        }
    }
}

/// What the caller did to the reference before the engine got it.
#[derive(Debug, Default)]
struct Taken {
    cleaning: Option<CleaningRecord>,
    uncleaned: Option<PathBuf>,
    /// Where a transcript given with the audio came from, when it is not
    /// the user's check (a kept transcript passed on).
    text_source: Option<RefTextSource>,
    group: Option<String>,
}

/// Copies the reference as taken into a voice being made (`dir`): the
/// uncleaned version as `original.wav` and the one cloned as `cleaned.wav`
/// when the cleaned one was cloned, else the one cloned as `original.wav`.
/// `None` (logged) when it cannot be read or copied: the voice is made
/// anyway, without it.
async fn keep_original(
    dir: &Path,
    cloned: &Path,
    uncleaned: Option<&Path>,
    text: &str,
    text_source: &RefTextSource,
) -> Option<crate::voices::KeptOriginal> {
    use crate::voices::{CLEANED_FILE, KeptOriginal, ORIGINAL_FILE, OriginalVersion};
    let (dir, cloned, uncleaned) = (
        dir.to_path_buf(),
        cloned.to_path_buf(),
        uncleaned.map(Path::to_path_buf),
    );
    let (text, text_source) = if text.trim().is_empty() {
        (String::new(), None)
    } else {
        (text.trim().to_string(), Some(text_source.clone()))
    };
    let kept = blocking(move || -> Result<KeptOriginal> {
        let original = dir.join(ORIGINAL_FILE);
        let used = match &uncleaned {
            Some(u) => {
                crate::voices::copy_private(u, &original)?;
                crate::voices::copy_private(&cloned, &dir.join(CLEANED_FILE))?;
                OriginalVersion::Cleaned
            }
            None => {
                crate::voices::copy_private(&cloned, &original)?;
                OriginalVersion::Original
            }
        };
        let (secs, rate) = crate::voices::wav_length(&original)?;
        Ok(KeptOriginal {
            secs,
            rate,
            used,
            text,
            text_source,
            saved_unix: now_unix(),
            group: String::new(),
        })
    })
    .await;
    match kept {
        Ok(Ok(k)) => Some(k),
        Ok(Err(e)) | Err(e) => {
            log::warn!("voice: the original audio could not be kept: {e}");
            None
        }
    }
}

/// Where a manifest model is on disk (`Engine::model_paths`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPaths {
    /// Its downloaded files (`<root>/models/tts/<id>`).
    pub model_dir: PathBuf,
    /// Its Python environment (`<root>/python-envs/<id>`).
    pub env_dir: PathBuf,
    /// Bytes on disk now (0 when nothing is there).
    pub model_bytes: u64,
    pub env_bytes: u64,
}

/// Mirrors `SetupStatus` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    pub zonos_model_ready: bool,
    pub python_env_ready: bool,
    pub omnivoice_model_ready: bool,
    /// The active speech-to-text model is installed (the default one until
    /// the user picks another).
    pub whisper_model_ready: bool,
    /// Legacy (language-keyed voices): from `status(language)`, a profile
    /// exists in `voices/<language>/`; from `setup_status()`, `voice_count > 0`.
    /// Will be removed with the legacy methods.
    pub voice_ready: bool,
    /// Number of valid voices in the store.
    pub voice_count: usize,
    /// Some voice model is installed (ZONOS3-Mini, OmniVoice or a manifest
    /// model such as Kokoro).
    pub voice_model_ready: bool,
    /// The speaker model (CAM++) is installed, or this build registers none
    /// (nothing to install).
    #[serde(default)]
    pub speaker_model_ready: bool,
    /// Sortformer (the diarizer voice isolation uses for overlapped speech)
    /// is installed.
    #[serde(default)]
    pub diarizer_model_ready: bool,
}

impl SetupStatus {
    /// A supported setup is ready: a voice model (any) and speech-to-text.
    pub fn setup_complete(&self) -> bool {
        self.voice_model_ready && self.whisper_model_ready
    }

    /// What `run_setup` installs, in order: the first voice model only on a
    /// machine with no voice model at all (an existing installation is
    /// never changed), the speech-to-text model if missing, then the
    /// speaker model and the diarizer (Sortformer) if missing (both
    /// optional: see [`Engine::run_setup`]).
    pub fn plan(&self, first_voice: ModelId) -> Vec<(SetupStep, Option<ModelId>)> {
        let mut out = Vec::new();
        if !self.voice_model_ready {
            out.push((SetupStep::VoiceModel, Some(first_voice)));
        }
        if !self.whisper_model_ready {
            out.push((SetupStep::WhisperModel, None));
        }
        if !self.speaker_model_ready {
            out.push((SetupStep::SpeakerModel, None));
        }
        if !self.diarizer_model_ready {
            out.push((SetupStep::DiarizerModel, None));
        }
        out
    }

    /// The speech-to-text model the setup's speech-to-text step installs
    /// instead of the active one: `chosen` (the wizard's pick), on a machine
    /// where no speech-to-text model is installed (`any_installed` false);
    /// `None`: the active one (the default on a first run). An installation
    /// that has a model is never changed. An id the registry does not have
    /// is refused (`UnknownSttModel`), installed models or not.
    pub fn stt_choice(
        chosen: Option<&str>,
        any_installed: bool,
    ) -> Result<Option<&'static crate::stt::SttModel>> {
        let Some(id) = chosen else {
            return Ok(None);
        };
        let m = crate::stt::stt_model(id).ok_or_else(|| EngineError::UnknownSttModel(id.into()))?;
        Ok((!any_installed).then_some(m))
    }
}

#[derive(Clone)]
pub struct EngineOptions {
    /// Use this uv instead of searching for one.
    pub uv_path: Option<PathBuf>,
    pub device: DevicePreference,
    /// Sidecar stderr and lifecycle messages. Defaults to the `log` crate.
    pub log: Option<LogSink>,
    /// Use this yt-dlp instead of searching for one.
    pub yt_dlp_path: Option<PathBuf>,
    /// The ZONOS3-Mini runtime shipped with the app: the host's read-only
    /// folder holding the binaries and the build script's `manifest.json`
    /// (Tauri: a folder of the resource directory). Copied into
    /// `runtimes/zonos3-mini/` on install, and again after an app update
    /// changed it (`zonos::runtime`). `None`, or a folder without a
    /// manifest (`tauri dev`), falls back to `zonos3_build_dir`.
    pub zonos3_runtime_dir: Option<PathBuf>,
    /// Development path: the ZONOS3-Mini build directory (or the build
    /// script's output) to copy the runtime from when there is no bundled
    /// one. `None` reads `CLONE_STUDIO_ZONOS3_BUILD`.
    pub zonos3_build_dir: Option<PathBuf>,
    /// The `chatterbox-server` runtime shipped with the app, as
    /// `zonos3_runtime_dir`. `None`, or a folder without a manifest, falls
    /// back to `chatterbox_build_dir`.
    pub chatterbox_runtime_dir: Option<PathBuf>,
    /// Development path: a CMake build directory of chatterbox.cpp to copy
    /// the runtime from. `None` reads `CLONE_STUDIO_CHATTERBOX_BUILD`.
    pub chatterbox_build_dir: Option<PathBuf>,
    /// Development shortcut: a folder with the llama.cpp release archive or
    /// an extracted release. `None` reads `CLONE_STUDIO_LLAMA_DIR`.
    pub llama_dir: Option<PathBuf>,
    /// Development shortcut: a folder holding language model files.
    /// `None` reads `CLONE_STUDIO_LLM_MODEL_DIR`.
    pub llm_model_dir: Option<PathBuf>,
    /// Development shortcut: a folder holding a manifest model's files
    /// (`<dir>/<model id>/<path>` or `<dir>/<path>`), linked or copied
    /// instead of downloaded, hash checked. `None` reads
    /// `CLONE_STUDIO_TTS_MODEL_DIR`.
    pub tts_model_dir: Option<PathBuf>,
    /// Development shortcut: a folder holding the voice separator's and
    /// Sortformer's files (`<dir>/<id>/<path>`, `<dir>/<path>` or
    /// `<dir>/<file name>`), linked instead of downloaded, hash checked.
    /// `None` reads `CLONE_STUDIO_SEPARATOR_MODEL_DIR`.
    pub separator_model_dir: Option<PathBuf>,
    /// Read-only models directory (e.g. the real installation's `models/` in
    /// `--first-run` mode): files already downloaded there with matching size
    /// and SHA-256 are hard-linked/copied instead of re-downloaded unless
    /// disabled via [`Engine::set_reuse_local_models`].
    pub seed_models_dir: Option<PathBuf>,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            uv_path: None,
            device: DevicePreference::Auto,
            log: None,
            yt_dlp_path: None,
            zonos3_runtime_dir: None,
            zonos3_build_dir: None,
            chatterbox_runtime_dir: None,
            chatterbox_build_dir: None,
            llama_dir: None,
            llm_model_dir: None,
            tts_model_dir: None,
            separator_model_dir: None,
            seed_models_dir: None,
        }
    }
}

pub struct Engine {
    root: PathBuf,
    /// Durable timings of clones and generations (`stats`).
    timings: Arc<crate::stats::TimingStore>,
    models: ModelStore,
    pyenv: Arc<PythonEnv>,
    /// OmniVoice.
    tts: Arc<Sidecar>,
    zonos: Arc<ZonosServer>,
    zonos_runtime: Runtime,
    zonos3_build_dir: Option<PathBuf>,
    chatterbox: Arc<ChatterboxServer>,
    chatterbox_runtime: Runtime,
    audiocpp: Vec<AudiocppSlot>,
    audiocpp_runtime: crate::audiocpp::AudiocppRuntime,
    /// Held while the audio.cpp runtime is checked and installed: the
    /// install at launch and a model's install never write it together.
    audiocpp_install: tokio::sync::Mutex<()>,
    /// The user's `models.audiocppBuild` (the host passes it:
    /// [`Engine::set_audiocpp_build`]); `None`: automatic.
    audiocpp_choice: std::sync::RwLock<Option<String>>,
    /// What the runtime's install is doing, for the lists.
    audiocpp_activity: std::sync::Mutex<crate::runtimes::Activity>,
    /// Cancels the background install ([`Engine::ensure_audiocpp_runtime`])
    /// when the user chooses another build meanwhile.
    audiocpp_cancel: std::sync::Mutex<CancellationToken>,
    chatterbox_build_dir: Option<PathBuf>,
    /// The manifest models (`tts_models`), in display order. A lock: an
    /// entry the user accepts joins while the app runs
    /// ([`Engine::add_catalogue_entry`]).
    python_tts: std::sync::RwLock<Vec<Arc<PythonTts>>>,
    /// What a manifest engine is made with, for an entry added later.
    python_parts: PythonTtsParts,
    /// The user catalogue's folders (`catalogue.rs`), read at start and
    /// again when an entry is added.
    user_catalogue: std::sync::RwLock<Vec<crate::catalogue::UserEntry>>,
    tts_model_dir: Option<PathBuf>,
    /// What may be in memory (see [`Residency`]). Requests hold a read
    /// guard for their whole duration, so a switch (write) waits for them
    /// and a model is never stopped mid-request.
    residency: Arc<tokio::sync::RwLock<Residency>>,
    /// The last files decoded to listen to (`listen_file_audio`), so a
    /// voice note played again, or decoded ahead while it is offered,
    /// starts at once.
    listened: Arc<std::sync::Mutex<crate::media::ListenCache>>,
    /// Mirror of `residency` plus active separator for non-blocking diagnostics.
    residency_live: Arc<std::sync::Mutex<ResidencyLive>>,
    /// Running and recently finished heavy tasks (`runtime_diag`).
    tasks: Arc<crate::runtime_diag::TaskTracker>,
    /// Cleaner currently loaded and running in-process, if any.
    active_cleaner: Arc<std::sync::Mutex<Option<String>>>,
    /// Diarizer currently loaded and running in-process: `(model_id, device)`.
    pub(crate) active_diarizer: Arc<std::sync::Mutex<Option<(&'static str, String)>>>,
    llm: Arc<LlmServer>,
    llama_runtime: LlamaRuntime,
    llama_dir: Option<PathBuf>,
    llm_model_dir: Option<PathBuf>,
    llm_selected: std::sync::Mutex<&'static LlmModel>,
    listener: Arc<std::sync::Mutex<Option<ResidencyListener>>>,
    /// Tests swap in fake engines that need no installed model.
    check_install: bool,
    stt: Arc<Transcriber>,
    voices: VoiceStore,
    media: MediaImporter,
    /// What was fetched from links and computed from it (`downloads`).
    downloads: Arc<crate::downloads::DownloadMemory>,
    // One setup or model install at a time: a second call waits, then finds
    // the work done.
    setup_lock: tokio::sync::Mutex<()>,
    /// The model processes started, so none outlives the app.
    children: Arc<ChildRegistry>,
    /// The system's available memory, read before loading a language
    /// model (`llm/memory.rs`); tests inject readings.
    memory_probe: crate::llm::MemoryProbe,
    /// The reference cleaners, in the order they run
    /// (`clean::registered_cleaners`, empty today).
    cleaners: Vec<Arc<dyn AudioCleaner>>,
    /// One cleaning at a time.
    clean_lock: tokio::sync::Mutex<()>,
    /// The ready-made voices' previews (`design.rs`).
    designs: DesignStore,
    /// One preview generated at a time: a second request for the same one
    /// waits, then finds it cached.
    design_lock: tokio::sync::Mutex<()>,
    /// The owner's voice print and the speaker model (`speaker`): outside
    /// the residency rules (small, CPU, loaded lazily).
    speaker: Arc<crate::speaker::SpeakerService>,
    /// The voice separators (`separate`), in order of preference.
    separators: Vec<Arc<crate::separate::Separator>>,
    separator_model_dir: Option<PathBuf>,
    /// The user's model parameter values by model id
    /// (`model_params`; the app sets them from its settings).
    model_values: std::sync::RwLock<std::collections::HashMap<String, crate::model_params::Values>>,
    /// The languages an install takes and the user's Hugging Face token
    /// (set by the app from its settings; never logged).
    install_prefs: std::sync::RwLock<InstallPrefs>,
    /// Models whose gated files the Hub refused at their last install.
    gate_refusals: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Voices whose output level is being measured (`loudness`).
    calibrations: std::sync::Mutex<std::collections::HashMap<String, crate::loudness::Calibration>>,
    /// Machine memory & GPU snapshot probed at engine startup.
    hardware: crate::hardware::Hardware,
}

impl Engine {
    /// `root` is the app data directory; everything is kept under it.
    /// Cheap: nothing is started or loaded until needed.
    pub fn new(root: impl Into<PathBuf>, options: EngineOptions) -> Self {
        let root = root.into();
        let models =
            ModelStore::new(root.join("models")).with_seed_dir(options.seed_models_dir.clone());
        let children = Arc::new(ChildRegistry::in_data_dir(&root));
        let pyenv = Arc::new(PythonEnv::new(&root, options.uv_path.clone()));
        let log: LogSink = options
            .log
            .clone()
            .unwrap_or_else(|| Arc::new(|l| log::info!(target: "cs_engine::sidecar", "{l}")));

        let mut cfg = SidecarConfig::new(
            pyenv.python_path(),
            vec!["-I".into(), "-B".into(), pyenv.server_script().into()],
            models.omnivoice_dir(),
        );
        cfg.device = options.device;
        cfg.log = log.clone();
        cfg.env = sidecar_env(&root);
        cfg.registry = Some(children.clone());
        // Before each sidecar start: fail with a clear message if setup is
        // incomplete, and rewrite server.py (an app update may ship a new one).
        let env = pyenv.clone();
        let models_root = root.join("models");
        cfg.prepare = Some(Arc::new(move || {
            let env = env.clone();
            let models_root = models_root.clone();
            Box::pin(async move {
                let env2 = env.clone();
                let (py_ok, model_ok) = tokio::task::spawn_blocking(move || {
                    (
                        env2.is_ready(),
                        ModelStore::new(models_root).is_complete(&OMNIVOICE),
                    )
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
                if !py_ok {
                    return Err(EngineError::PythonEnvMissing);
                }
                if !model_ok {
                    return Err(EngineError::ModelMissing("OmniVoice"));
                }
                env.write_server_script().await.map(|_| ())
            })
        }));

        let zonos_runtime = Runtime::with_bundle(
            crate::zonos::runtime::install_dir(&root),
            options.zonos3_runtime_dir.clone(),
        );
        let mut zcfg = ZonosConfig::new(&zonos_runtime, &models.dir(&ZONOS3_MINI));
        zcfg.log = log.clone();
        zcfg.registry = Some(children.clone());
        let (rt, models_root) = (zonos_runtime.clone(), root.join("models"));
        zcfg.prepare = Some(Arc::new(move || {
            let (rt, models_root) = (rt.clone(), models_root.clone());
            Box::pin(async move {
                // After an app update the bundle may hold another runtime:
                // copy it before the server starts from the old one. A
                // failure keeps the installed copy, which still works.
                match rt.refresh_from_bundle(&CancellationToken::new()).await {
                    Ok(true) => log::info!("ZONOS3-Mini runtime copied from the app's bundle"),
                    Ok(false) => {}
                    Err(e) => log::warn!("ZONOS3-Mini runtime not refreshed from the bundle: {e}"),
                }
                let ok = tokio::task::spawn_blocking(move || zonos_installed(&rt, &models_root))
                    .await
                    .map_err(|e| EngineError::Internal(e.to_string()))?;
                if ok {
                    Ok(())
                } else {
                    Err(EngineError::ModelNotInstalled(zonos_model()))
                }
            })
        }));

        let chatterbox_runtime = Runtime::for_spec(
            &crate::chatterbox::RUNTIME,
            &root,
            options.chatterbox_runtime_dir.clone(),
        );
        let cdir = models.dir(&CHATTERBOX);
        let cfile = |i: usize| cdir.join(CHATTERBOX.pinned.get(i).map_or("", |f| f.path));
        let mut ccfg = ChatterboxConfig::new(&chatterbox_runtime, cfile(0), cfile(1));
        if let Some(l) = &options.log {
            ccfg.log = l.clone();
        }
        ccfg.registry = Some(children.clone());
        let (rt, models_root) = (chatterbox_runtime.clone(), root.join("models"));
        let build = options.chatterbox_build_dir.clone();
        ccfg.prepare = Some(Arc::new(move || {
            let (rt, models_root, build) = (rt.clone(), models_root.clone(), build.clone());
            Box::pin(async move {
                match rt.refresh_from_bundle(&CancellationToken::new()).await {
                    Ok(true) => log::info!("Chatterbox runtime copied from the app's bundle"),
                    Ok(false) => {}
                    Err(e) => log::warn!("Chatterbox runtime not refreshed from the bundle: {e}"),
                }
                let ok = tokio::task::spawn_blocking(move || {
                    chatterbox_installed(&rt, &models_root, build.as_deref())
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
                if ok {
                    Ok(())
                } else {
                    Err(EngineError::ModelNotInstalled(crate::chatterbox::model()))
                }
            })
        }));

        // The NVIDIA probe runs a program: read it now on a thread of its
        // own, so the lists and the runtime's choice find it ready.
        let _ = std::thread::Builder::new()
            .name("nvidia-probe".into())
            .spawn(|| {
                crate::hardware::nvidia();
            });
        let audiocpp_runtime =
            crate::audiocpp::AudiocppRuntime::new(root.join("runtimes").join("audiocpp"));
        let audiocpp: Vec<AudiocppSlot> = crate::models::AUDIOCPP
            .iter()
            .map(|(model, spec)| {
                let (model, entry) = (*model, model.entry());
                let opt = |k: &str| {
                    entry
                        .and_then(|m| m.engine_options.get(k))
                        .map_or("", String::as_str)
                };
                let mut acfg = crate::audiocpp::AudiocppConfig::new(
                    &audiocpp_runtime,
                    model,
                    models
                        .dir(spec)
                        .join(spec.pinned.first().map_or("", |f| f.path)),
                    opt("family"),
                    opt("task"),
                );
                acfg.needs_transcript = entry.is_some_and(|m| m.capabilities.needs_transcript);
                acfg.session_options = entry.map(|m| m.session_options()).unwrap_or_default();
                if let Some(l) = &options.log {
                    acfg.log = l.clone();
                }
                acfg.registry = Some(children.clone());
                // Its unpacked model files stay under the data root.
                acfg.temp_dir = Some(root.join("cache").join("audiocpp-tmp"));
                let (rt, models_root) = (audiocpp_runtime.clone(), root.join("models"));
                acfg.prepare = Some(Arc::new(move || {
                    let (rt, models_root) = (rt.clone(), models_root.clone());
                    Box::pin(async move {
                        let ok = tokio::task::spawn_blocking(move || {
                            audiocpp_installed(&rt, &models_root, spec)
                        })
                        .await
                        .map_err(|e| EngineError::Internal(e.to_string()))?;
                        if ok {
                            Ok(())
                        } else {
                            Err(EngineError::ModelNotInstalled(model))
                        }
                    })
                }));
                AudiocppSlot {
                    model,
                    spec,
                    server: Arc::new(crate::audiocpp::AudiocppServer::new(acfg)),
                }
            })
            .collect();

        let llama_runtime = LlamaRuntime::new(root.join("runtimes").join("llama"));
        let mut lcfg = LlmServerConfig::new(&llama_runtime);
        lcfg.log = log.clone();
        lcfg.registry = Some(children.clone());
        let listener: Arc<std::sync::Mutex<Option<ResidencyListener>>> = Arc::default();
        let residency_live: Arc<std::sync::Mutex<ResidencyLive>> = Arc::default();
        let llm = Arc::new(LlmServer::new(lcfg));
        attach_idle_listener(&llm, &listener, &residency_live);

        let parts = PythonTtsParts {
            root: root.clone(),
            uv_path: options.uv_path.clone(),
            device: options.device,
            log: log.clone(),
            registry: Some(children.clone()),
            env: sidecar_env(&root),
        };
        // The user's catalogue entries join the catalogue before the
        // engines are made, so a valid one installs and runs like a shipped
        // one. The catalogue is process-wide (ids are `'static`): a second
        // engine on another root adds its own entries to the same list.
        let (user_valid, user_catalogue) = crate::catalogue::load(&root);
        let added = crate::tts_models::register_user_entries(user_valid);
        if !added.is_empty() {
            log::info!("user catalogue entries added: {}", added.join(", "));
        }
        let python_tts: Vec<Arc<PythonTts>> = crate::tts_models::manifests()
            .filter_map(|m| PythonTts::new(m, &parts).map(Arc::new))
            .collect();
        let dev_python = crate::separate::DevPython::from_env();
        let separators = crate::separate::manifests()
            .filter_map(|m| crate::separate::Separator::new(m, &parts, &dev_python).map(Arc::new))
            .collect();
        let stt = Arc::new(Transcriber::new(root.join("models")));
        let media = MediaImporter::new(
            &root,
            MediaOptions {
                yt_dlp_path: options.yt_dlp_path.clone(),
                ..MediaOptions::default()
            },
        );
        let models_store = models.clone();
        Self {
            media,
            downloads: Arc::new(crate::downloads::DownloadMemory::new(&root)),
            voices: VoiceStore::new(root.join("voices")),
            timings: Arc::new(crate::stats::TimingStore::new(root.join("stats"))),
            models,
            pyenv,
            tts: Arc::new(Sidecar::new(cfg)),
            zonos: Arc::new(ZonosServer::new(zcfg)),
            zonos_runtime,
            zonos3_build_dir: options.zonos3_build_dir.clone(),
            chatterbox: Arc::new(ChatterboxServer::new(ccfg)),
            chatterbox_runtime,
            audiocpp,
            audiocpp_runtime,
            audiocpp_install: tokio::sync::Mutex::new(()),
            audiocpp_choice: std::sync::RwLock::new(None),
            audiocpp_activity: std::sync::Mutex::new(crate::runtimes::Activity::Idle),
            audiocpp_cancel: std::sync::Mutex::new(CancellationToken::new()),
            chatterbox_build_dir: options.chatterbox_build_dir.clone(),
            python_tts: std::sync::RwLock::new(python_tts),
            python_parts: parts,
            user_catalogue: std::sync::RwLock::new(user_catalogue),
            tts_model_dir: options
                .tts_model_dir
                .clone()
                .or_else(|| std::env::var_os("CLONE_STUDIO_TTS_MODEL_DIR").map(PathBuf::from)),
            residency: Arc::default(),
            listened: Arc::default(),
            residency_live,
            tasks: crate::runtime_diag::TaskTracker::new(),
            active_cleaner: Arc::default(),
            active_diarizer: Arc::default(),
            llm,
            llama_runtime,
            llama_dir: options.llama_dir.clone(),
            llm_model_dir: options.llm_model_dir.clone(),
            llm_selected: std::sync::Mutex::new(default_llm_model()),
            listener,
            check_install: true,
            stt,
            setup_lock: tokio::sync::Mutex::new(()),
            children,
            memory_probe: Arc::new(crate::llm::memory::available_bytes),
            cleaners: crate::clean::registered_cleaners(),
            clean_lock: tokio::sync::Mutex::new(()),
            designs: DesignStore::new(root.join("cache").join("designed")),
            design_lock: tokio::sync::Mutex::new(()),
            speaker: Arc::new(crate::speaker::SpeakerService::new(&root, models_store)),
            separators,
            separator_model_dir: options.separator_model_dir.clone().or_else(|| {
                std::env::var_os("CLONE_STUDIO_SEPARATOR_MODEL_DIR").map(PathBuf::from)
            }),
            model_values: Default::default(),
            install_prefs: Default::default(),
            gate_refusals: Default::default(),
            calibrations: Default::default(),
            hardware: crate::hardware::Hardware::probe(),
            root,
        }
    }

    /// Enables or disables reusing already-downloaded model files from
    /// [`EngineOptions::seed_models_dir`] (first-run mode).
    pub fn set_reuse_local_models(&self, reuse: bool) {
        self.models.set_reuse_seed(reuse);
    }

    // ------------------------------------------------------------ voice isolation

    /// The voice separator `id`, or the preferred one.
    pub fn separator(&self, id: Option<&str>) -> Option<&Arc<crate::separate::Separator>> {
        match id {
            Some(id) => self.separators.iter().find(|s| s.manifest().id == id),
            None => self.separators.first(),
        }
    }

    /// The separators as the Models screen shows them (a few stats).
    pub async fn list_separators(&self) -> Vec<crate::separate::SeparatorInfo> {
        let seps = self.separators.clone();
        tokio::task::spawn_blocking(move || {
            seps.iter()
                .map(|s| {
                    let m = s.manifest();
                    let installed = s.is_installed();
                    crate::separate::SeparatorInfo {
                        id: m.id.clone(),
                        name: m.name.clone(),
                        description: m.description.clone(),
                        licence: m.license.weights.clone(),
                        licence_url: m.license.weights_url.clone(),
                        attribution: m.license.notice.clone(),
                        download_bytes: m.download_bytes(),
                        install_bytes: m.install_bytes(),
                        installed,
                        disk_bytes: if installed { s.disk_bytes() } else { 0 },
                        memory_note: m.memory.note.clone(),
                    }
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Downloads a separator's files and installs its environment
    /// (resumable, hashed). The caller holds the shared install slot.
    pub async fn install_separator(
        &self,
        id: &str,
        progress: &(dyn Fn(Option<u64>, Option<u64>, Option<String>) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let s = self
            .separator(Some(id))
            .ok_or_else(|| EngineError::SeparatorNotInstalled(id.to_string()))?
            .clone();
        let _guard = self.setup_lock.lock().await;
        s.install(
            &self.models,
            self.separator_model_dir.as_deref(),
            progress,
            cancel,
        )
        .await
    }

    /// Deletes a separator's files and environment (its process stopped).
    pub async fn remove_separator(&self, id: &str) -> Result<()> {
        let s = self
            .separator(Some(id))
            .ok_or_else(|| EngineError::SeparatorNotInstalled(id.to_string()))?
            .clone();
        s.remove().await
    }

    /// Whether Sortformer (optional, overlapped speech) is on disk.
    pub async fn sortformer_installed(&self) -> bool {
        let root = self.models_root();
        tokio::task::spawn_blocking(move || crate::isolate::sortformer::installed(&root))
            .await
            .unwrap_or(false)
    }

    /// Downloads Sortformer (pinned revision, size, SHA-256; resumable),
    /// or links it from the development folder. The caller holds the
    /// shared install slot.
    pub async fn install_sortformer(
        &self,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let _guard = self.setup_lock.lock().await;
        self.install_sortformer_locked(progress, cancel).await
    }

    /// [`install_sortformer`](Self::install_sortformer)'s download, for a
    /// caller that already holds `setup_lock` (`run_setup`).
    async fn install_sortformer_locked(
        &self,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        use crate::isolate::sortformer::{FILE, REPO, REVISION, path};
        let dest = path(&self.models_root());
        if let Some(dir) = &self.separator_model_dir {
            let src = [dir.join(FILE.path), dir.join("sortformer").join(FILE.path)]
                .into_iter()
                .find(|p| std::fs::metadata(p).is_ok_and(|m| m.len() == FILE.size));
            if let Some(src) = src {
                let checked = |read: u64| {
                    progress(DownloadProgress {
                        file: FILE.path.to_string(),
                        downloaded_bytes: read.min(FILE.size),
                        total_bytes: FILE.size,
                    })
                };
                return crate::tts_models::place_local_file(
                    &src,
                    &dest,
                    FILE.sha256,
                    &checked,
                    cancel,
                )
                .await;
            }
        }
        self.models
            .ensure_file(REPO, REVISION, &FILE, &dest, progress, cancel)
            .await
    }

    pub async fn remove_sortformer(&self) -> Result<()> {
        let dir = self.models_root().join(crate::isolate::sortformer::DIR);
        match tokio::fs::remove_dir_all(&dir).await {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(EngineError::io(&dir, e)),
        }
    }

    /// The stereo audio of `[start, end]` of a YouTube video (a long range,
    /// float kept), for the separator.
    pub async fn import_video_stereo(
        &self,
        url: &str,
        start_secs: f64,
        end_secs: f64,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<crate::media::ImportedStereo> {
        self.import_video_stereo_with(url, start_secs, end_secs, false, progress, cancel)
            .await
    }

    /// [`Engine::import_video_stereo`]; `fresh`: downloaded again. The
    /// audio is recorded in the download memory.
    pub async fn import_video_stereo_with(
        &self,
        url: &str,
        start_secs: f64,
        end_secs: f64,
        fresh: bool,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<crate::media::ImportedStereo> {
        let a = self
            .media
            .import_stereo_range_with(url, start_secs, end_secs, fresh, progress, cancel)
            .await?;
        let mem = self.downloads.clone();
        let (id, link, title, dur, file, format, bytes, dl) = (
            a.key.as_key(),
            a.link.clone(),
            a.title.clone(),
            a.video_duration_secs,
            a.media_file.clone(),
            a.format.clone(),
            a.file_bytes,
            a.downloaded,
        );
        blocking(move || {
            mem.record_audio(&id, title.as_deref(), dur, &file, &format, bytes, dl);
            mem.record_link(&id, &link);
        })
        .await?;
        Ok(a)
    }

    /// The vocals stem of `audio` with the preferred separator. The memory
    /// rule first (refused with the figures when it clearly does not fit);
    /// when it does not, the light models the app holds (a light voice
    /// model's process, the speech-to-text model) are released and the
    /// memory read again, since both reload on their next use. Then, for
    /// the whole separation, the local language model and any heavy voice
    /// model are out of memory and kept out (their loads wait); the
    /// separator's process is killed after. `despite_memory`: the user chose
    /// to run it although the rule says it does not fit (logged, nothing
    /// refused).
    pub async fn separate_vocals(
        &self,
        audio: &crate::separate::Stereo,
        work: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
        despite_memory: bool,
    ) -> Result<(crate::separate::Stereo, crate::separate::SeparationInfo)> {
        use crate::llm::memory::{MemoryFit, judge};
        let sep = self
            .separator(None)
            .ok_or_else(|| EngineError::SeparatorNotInstalled("voice separator".into()))?
            .clone();
        if self.check_install {
            let s2 = sep.clone();
            let ok = tokio::task::spawn_blocking(move || s2.is_installed())
                .await
                .unwrap_or(false);
            if !ok {
                return Err(EngineError::SeparatorNotInstalled(
                    sep.manifest().name.clone(),
                ));
            }
        }
        let needed = sep.manifest().planning_bytes();
        let mut available = if self.check_install {
            self.separator_available().await?
        } else {
            None
        };
        let mut fit = judge(needed, available);
        let mut w = self.residency.clone().write_owned().await;
        if fit == MemoryFit::DoesNotFit && !despite_memory {
            let freed = self.free_light_for_separator(&mut w).await;
            if !freed.is_empty() {
                let after = self.separator_available().await?;
                log::info!(
                    "voice separator: released {} for it; available {} -> {} bytes (needs {needed})",
                    freed.join(", "),
                    available.unwrap_or(0),
                    after.unwrap_or(0)
                );
                available = after;
                fit = judge(needed, available);
            }
        }
        match (fit, available) {
            (MemoryFit::DoesNotFit, Some(a)) if despite_memory => {
                log::warn!(
                    "separating despite the memory rule, as the user chose: needs {needed} bytes, {a} available"
                );
            }
            (MemoryFit::DoesNotFit, Some(a)) => {
                log::warn!("not separating: needs {needed} bytes, {a} available");
                return Err(EngineError::SeparatorInsufficientMemory {
                    needed_bytes: needed,
                    available_bytes: a,
                });
            }
            (MemoryFit::Tight, Some(a)) => {
                log::warn!("separating with little memory: needs {needed}, {a} available");
            }
            _ => {}
        }
        if w.llm {
            if let Some(m) = self.llm.shutdown().await {
                log::info!("language model {} unloaded for the voice separator", m.id);
                self.notify(ResidencyEvent::LlmUnloaded {
                    model: m.id.into(),
                    reason: UnloadReason::Separator,
                });
            }
            w.llm = false;
        }
        let heavies: Vec<ModelId> = w.all_tts().filter(|m| m.heavy()).collect();
        for heavy in heavies {
            match self.python_tts(heavy) {
                Some(p) => p.shutdown().await,
                None => self.tts.shutdown().await,
            }
            w.remove_tts(heavy);
            log::info!("{heavy} unloaded for the voice separator");
            self.notify(ResidencyEvent::TtsUnloaded {
                model: heavy,
                reason: "separator".into(),
            });
        }
        // Held to the end: the language model and heavy voice models wait.
        self.sync_residency(&w);
        if let Ok(mut g) = self.residency_live.lock() {
            g.separator = Some(sep.manifest().id.clone());
        }
        let _clear_sep = ClearSeparatorResidency {
            live: self.residency_live.clone(),
        };
        let _residency = w.downgrade();
        let task = self.tasks.start(
            crate::runtime_diag::TaskKind::Separation,
            Some(sep.manifest().id.clone()),
            Some("separating"),
        );
        task.set_audio_secs(audio.secs());
        task.set_device(Some("cpu".into()));
        let on_progress = |f: f32| {
            task.set_progress(f);
            if let Some((Some(dev), _)) = sep.live_device_now() {
                task.set_device(Some(dev));
            }
            progress(f);
        };
        let result = sep.separate(audio, work, &on_progress, cancel).await;
        if let Some((Some(dev), _)) = sep.live_device_now() {
            task.set_device(Some(dev));
        }
        task.finish(crate::runtime_diag::task_outcome_of(&result));
        result
    }

    /// The memory the separator may count on (`llm/memory.rs`): what is
    /// free plus what starting it frees (the local language model, a heavy
    /// voice model). `None`: no reading.
    async fn separator_available(&self) -> Result<Option<u64>> {
        use crate::llm::memory::resident_bytes;
        let mut freed = Vec::new();
        if let Some(pid) = self.tts.pid().await {
            freed.push(pid);
        }
        for p in self.python_all().iter().filter(|p| p.heavy()) {
            if let Some(pid) = p.pid().await {
                freed.push(pid);
            }
        }
        if let Some(pid) = self.llm.pid().await {
            freed.push(pid);
        }
        let probe = self.memory_probe.clone();
        tokio::task::spawn_blocking(move || {
            probe().map(|a| a + freed.iter().filter_map(|&p| resident_bytes(p)).sum::<u64>())
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))
    }

    /// Releases, for a separation that would not fit, what the app holds
    /// and reloads on demand: a light voice model's process (a heavy one is
    /// stopped anyway) and the speech-to-text model. The write guard is
    /// held, so no voice request is running. Returns what was released.
    async fn free_light_for_separator(&self, w: &mut Residency) -> Vec<String> {
        let mut out = Vec::new();
        let lights: Vec<ModelId> = w.all_tts().filter(|m| !m.heavy()).collect();
        if !lights.is_empty() {
            self.stop_tts_except(&[]).await;
            for m in lights {
                w.remove_tts(m);
                log::info!("{m} unloaded for the voice separator (reloads on its next use)");
                self.notify(ResidencyEvent::TtsUnloaded {
                    model: m,
                    reason: "separator".into(),
                });
                out.push(m.to_string());
            }
        }
        let stt = self.stt.clone();
        let had = tokio::task::spawn_blocking(move || {
            let had = stt.loaded_model();
            stt.unload();
            had
        })
        .await
        .ok()
        .flatten();
        if let Some(id) = had {
            log::info!(
                "speech-to-text model {id} unloaded for the voice separator (reloads on its next use)"
            );
            out.push(id);
        }
        out
    }

    /// Tests: run the separator `id` through `program args` (the real
    /// `host.py` with a fake adapter), installation checks off.
    #[doc(hidden)]
    pub fn use_test_separator_program(&mut self, program: PathBuf, args: Vec<OsString>) {
        let parts = PythonTtsParts {
            root: self.root.clone(),
            uv_path: None,
            device: DevicePreference::Cpu,
            log: Arc::new(|_| {}),
            registry: Some(self.children.clone()),
            env: Vec::new(),
        };
        if let Some(m) = crate::separate::manifests().next()
            && let Some(s) = crate::separate::Separator::with_program(m, &parts, program, args)
        {
            self.separators = vec![Arc::new(s)];
        }
    }

    /// The owner's voice print and the speaker model.
    pub fn speaker(&self) -> &Arc<crate::speaker::SpeakerService> {
        &self.speaker
    }

    /// Replaces the speaker service (tests: the test double's registry).
    pub fn set_speaker(&mut self, speaker: crate::speaker::SpeakerService) {
        self.speaker = Arc::new(speaker);
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Kills the model processes a previous run of the app left behind
    /// (crash, `kill`, a development rebuild), if they are still alive and
    /// still the same processes; see `children.rs`. Call once at startup,
    /// before anything is started. Blocking: up to 2 s per leftover.
    pub fn sweep_orphans(&self) -> crate::children::SweepReport {
        self.children.sweep()
    }

    /// The pidfile of the app's children, for processes started outside
    /// the engine that must not outlive the app either (the assistant's
    /// vendor CLIs).
    pub fn child_registry(&self) -> Arc<ChildRegistry> {
        self.children.clone()
    }

    /// Reference audio from YouTube videos (yt-dlp, cache, decoder).
    /// The download memory.
    pub fn downloads(&self) -> &Arc<crate::downloads::DownloadMemory> {
        &self.downloads
    }

    /// What exists for `url`'s video and `[start, end]`: an excerpt
    /// (`isolation` false) or an isolation with the preferred separator.
    /// Checked on disk; records whose files are gone are dropped.
    pub async fn recall_video(
        &self,
        url: &str,
        start: f64,
        end: f64,
        isolation: bool,
    ) -> Result<crate::downloads::VideoRecall> {
        crate::media::parse_media_link(url)?;
        let (mem, u) = (self.downloads.clone(), url.to_string());
        // A link never seen and not YouTube: only yt-dlp knows its key, so
        // nothing is remembered for it yet.
        let Some(id) = blocking(move || mem.key_for_link(&u)).await? else {
            return Ok(crate::downloads::VideoRecall::default());
        };
        let rev = if isolation {
            Some(
                self.separator(None)
                    .map(|s| s.manifest().revision())
                    .unwrap_or_default(),
            )
        } else {
            None
        };
        let mem = self.downloads.clone();
        blocking(move || {
            let want = match &rev {
                Some(r) => crate::downloads::Want::Isolation {
                    separator_revision: r,
                },
                None => crate::downloads::Want::Excerpt,
            };
            mem.recall_video(&id, start, end, want)
        })
        .await
    }

    /// A stored isolation result, opened again at once (no recomputation);
    /// `None` when it is gone.
    pub async fn reopen_isolation(&self, id: &str) -> Option<crate::isolate::IsolationResult> {
        let (root, id, mem) = (self.root.clone(), id.to_string(), self.downloads.clone());
        blocking(move || {
            let r = crate::isolate::load_cached(&root, &id)?;
            mem.touch_video(&r.video.memory_key());
            Some(r)
        })
        .await
        .ok()
        .flatten()
    }

    pub fn media(&self) -> &MediaImporter {
        &self.media
    }

    /// Downloads the audio of a YouTube video (or takes it from the cache)
    /// and returns `[start, end]` seconds of it as mono samples at the file's
    /// rate. The caller trims and stores it like a recorded reference.
    /// Errors: `InvalidVideoUrl`, `InvalidRange`, `VideoTooLong`, `LiveVideo`,
    /// `VideoUnavailable`, `MediaNetwork`, `YtDlp`, `YtDlpUnavailable`,
    /// `UnsupportedMedia`, `MediaDecode`, `Cancelled`.
    pub async fn import_video_audio(
        &self,
        url: &str,
        start_secs: f64,
        end_secs: f64,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<ImportedAudio> {
        self.import_video_audio_with(url, start_secs, end_secs, false, progress, cancel)
            .await
    }

    /// [`Engine::import_video_audio`]; `fresh`: downloaded again (the old
    /// audio kept until the new one is complete). The audio and the range
    /// are recorded in the download memory.
    pub async fn import_video_audio_with(
        &self,
        url: &str,
        start_secs: f64,
        end_secs: f64,
        fresh: bool,
        progress: ImportProgressFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<ImportedAudio> {
        let a = self
            .media
            .import_range_with(url, start_secs, end_secs, fresh, progress, cancel)
            .await?;
        let mem = self.downloads.clone();
        let (id, link, title, dur, file, format, bytes, dl) = (
            a.key.as_key(),
            a.link.clone(),
            a.title.clone(),
            a.video_duration_secs,
            a.media_file.clone(),
            a.format.clone(),
            a.file_bytes,
            a.downloaded,
        );
        blocking(move || {
            let _held = mem.hold(&id);
            mem.record_audio(&id, title.as_deref(), dur, &file, &format, bytes, dl);
            mem.record_link(&id, &link);
            mem.record_excerpt(&id, start_secs, end_secs);
        })
        .await?;
        Ok(a)
    }

    /// Reads what the file step shows about one of the user's files
    /// (duration, rate, channels, codec), without decoding its audio. See
    /// `probeAudioFile` in api.ts. Errors: `AudioFileMissing`,
    /// `AudioFileTooLarge`, `AudioFileTooLong`, `UnsupportedAudioFile`,
    /// `MediaDecode`.
    pub async fn probe_audio_file(&self, path: &Path) -> Result<crate::media::AudioFileInfo> {
        let path = path.to_path_buf();
        blocking(move || crate::media::probe_audio_file(&path)).await?
    }

    /// Decodes `[start, end]` of one of the user's files to mono at its own
    /// rate (`importReferenceFromFile` in api.ts): the same checks as
    /// [`Engine::probe_audio_file`], then the range (3 to 20 s, inside the
    /// file). Only the range is decoded.
    pub async fn import_file_audio(
        &self,
        path: &Path,
        start_secs: f64,
        end_secs: f64,
        cancel: &CancellationToken,
    ) -> Result<crate::media::ImportedFile> {
        let (path, cancel) = (path.to_path_buf(), cancel.clone());
        blocking(move || crate::media::import_file_range(&path, start_secs, end_secs, &cancel))
            .await?
    }

    /// Decodes up to 20 s of a file to listen to before importing it.
    pub async fn preview_file_audio(
        &self,
        path: &Path,
        start_secs: f64,
        end_secs: f64,
        cancel: &CancellationToken,
    ) -> Result<crate::media::DecodedRange> {
        let (path, cancel) = (path.to_path_buf(), cancel.clone());
        blocking(move || crate::media::preview_file_range(&path, start_secs, end_secs, &cancel))
            .await?
    }

    /// Decodes a whole file from its start (two minutes at most) to listen
    /// to it while choosing it: not bound by the 20 s of a selection.
    pub async fn listen_file_audio(
        &self,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<crate::media::DecodedRange> {
        let (path, cancel) = (path.to_path_buf(), cancel.clone());
        let cache = self.listened.clone();
        blocking(move || crate::media::listen_whole_file_cached(&cache, &path, &cancel)).await?
    }

    // ------------------------------------------------------------ cleaning

    /// Adds a cleaner at the end of the chain. The registry
    /// (`clean::registered_cleaners`) is the way to offer one to users; this
    /// is for tests and development builds.
    pub fn register_cleaner(&mut self, cleaner: Arc<dyn AudioCleaner>) {
        self.cleaners.push(cleaner);
    }

    /// Every cleaner this build knows, installed or not, in the order they
    /// run.
    pub async fn list_cleaners(&self) -> Vec<CleanerInfo> {
        let (cleaners, models) = (self.cleaners.clone(), self.models.clone());
        blocking(move || {
            cleaners
                .iter()
                .map(|c| CleanerInfo::new(c.spec(), c.installed(&models)))
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    fn cleaner(&self, id: &str) -> Result<&Arc<dyn AudioCleaner>> {
        self.cleaners
            .iter()
            .find(|c| c.spec().id == id)
            .ok_or_else(|| EngineError::UnknownCleaner(id.to_string()))
    }

    /// Downloads cleaner `id`'s files. `UnknownCleaner` for an id this build
    /// does not know. Waits for a running setup or install first.
    pub async fn install_cleaner(
        &self,
        id: &str,
        progress: &(dyn Fn(crate::models::DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let cleaner = self.cleaner(id)?;
        let _guard = self.setup_lock.lock().await;
        cleaner.install(&self.models, progress, cancel).await
    }

    /// `removeCleaner` in api.ts: deletes cleaner `id`'s folder, partial
    /// downloads included. Removing one that is not there succeeds. Waits
    /// for a running install and for a cleaning in progress (which reads
    /// the model) first.
    pub async fn remove_cleaner(&self, id: &str) -> Result<()> {
        let dir = self.cleaner(id)?.dir(&self.models);
        let _guard = self.setup_lock.lock().await;
        let _one = self.clean_lock.lock().await;
        blocking(move || match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(EngineError::io(&dir, e)),
        })
        .await?
    }

    /// Cleans a mono clip with every installed cleaner, in order, and says
    /// what ran. Same length and rate out. `NoCleaner` when none is
    /// installed; `Cancelled` once `cancel` is set. `progress` gets the
    /// overall fraction and the cleaner running. One clip at a time.
    pub async fn clean_audio(
        &self,
        samples: Vec<f32>,
        sample_rate: u32,
        progress: crate::clean::ChainProgress,
        cancel: &CancellationToken,
    ) -> Result<(Vec<f32>, CleaningRecord)> {
        let _one = tokio::select! {
            _ = cancel.cancelled() => return Err(EngineError::Cancelled),
            g = self.clean_lock.lock() => g,
        };
        let (cleaners, models, cancel, active_cleaner) = (
            self.cleaners.clone(),
            self.models.clone(),
            cancel.clone(),
            self.active_cleaner.clone(),
        );
        blocking(move || {
            let chain: Vec<_> = cleaners
                .into_iter()
                .filter(|c| c.installed(&models))
                .collect();
            let cleaner_id = chain.first().map(|c| c.spec().id.to_string());
            if let Ok(mut g) = active_cleaner.lock() {
                *g = cleaner_id;
            }
            let _clear = ClearOnDrop {
                slot: active_cleaner,
            };
            crate::clean::run_chain(
                &models,
                &chain,
                &samples,
                sample_rate,
                progress.as_ref(),
                &cancel,
            )
        })
        .await?
    }

    /// At app start (blocking): the download memory checks its records
    /// against the disk, removes the former session-only caches and what no
    /// record names, migrates the page view's old history, applies its cap.
    pub fn start_download_memory(&self, max_bytes: u64) {
        self.downloads.set_max_bytes(max_bytes);
        self.downloads.startup();
        // The editor's working copies of the last run (`crate::edit`):
        // nothing the user asked to keep.
        crate::edit::sweep(&self.root);
    }

    pub fn models(&self) -> &ModelStore {
        &self.models
    }

    pub fn python_env(&self) -> &PythonEnv {
        &self.pyenv
    }

    /// OmniVoice's engine (the sidecar), for direct use or diagnostics.
    /// Direct use bypasses the one-model-in-memory rule.
    pub fn tts(&self) -> &Arc<Sidecar> {
        &self.tts
    }

    /// ZONOS3-Mini's engine (the native server), like [`Engine::tts`].
    pub fn zonos(&self) -> &Arc<ZonosServer> {
        &self.zonos
    }

    /// ZONOS3-Mini's runtime folder (`<root>/runtimes/zonos3-mini`).
    pub fn zonos_runtime(&self) -> &Runtime {
        &self.zonos_runtime
    }

    /// The TTS model currently allowed in memory (it may not be loaded yet).
    pub async fn active_model(&self) -> Option<ModelId> {
        self.residency.read().await.tts
    }

    /// Machine hardware snapshot probed when the engine started.
    pub fn hardware(&self) -> &crate::hardware::Hardware {
        &self.hardware
    }

    /// Whether this machine has enough memory to keep two different voice
    /// models resident at the same time.
    pub fn can_coexist_tts(&self, a: ModelId, b: ModelId) -> bool {
        self.hardware.can_coexist_tts(a, b)
    }

    /// The speech-to-text models and the one in memory. Its methods block.
    pub fn transcriber(&self) -> &Arc<Transcriber> {
        &self.stt
    }

    /// Device and timings of the last OmniVoice load, if any.
    pub fn load_info(&self) -> Option<LoadInfo> {
        self.tts.load_info()
    }

    pub fn voices_dir(&self) -> PathBuf {
        self.voices.dir().to_path_buf()
    }

    /// The voice store (`<root>/voices`).
    pub fn voices(&self) -> &VoiceStore {
        &self.voices
    }

    /// Cheap readiness check (a few file stats and a scan of `voices/`, off
    /// the async threads).
    pub async fn setup_status(&self) -> SetupStatus {
        self.status_inner(None).await
    }

    /// Legacy, language-keyed: `voice_ready` means `voices/<language>/`
    /// holds a profile. Use `setup_status`.
    pub async fn status(&self, language: Option<&str>) -> SetupStatus {
        self.status_inner(Some(language.and_then(|l| self.voice_profile_path(l).ok())))
            .await
    }

    async fn status_inner(&self, legacy_profile: Option<Option<PathBuf>>) -> SetupStatus {
        let env = self.pyenv.clone();
        let models_root = self.root.join("models");
        let runtime = self.zonos_runtime.clone();
        let voices = VoiceStore::new(self.voices.dir().to_path_buf());
        let stt = self.stt.clone();
        let py = self.python_all();
        let speaker = self.speaker.clone();
        // The native servers' models (Chatterbox, audio.cpp's): first-run
        // candidates too, so one installed alone makes the setup complete.
        let mut native_ready = false;
        for m in ModelId::all() {
            if matches!(
                m.kind(),
                EngineKind::ChatterboxServer | EngineKind::AudiocppServer
            ) && self.model_installed(m).await
            {
                native_ready = true;
                break;
            }
        }
        tokio::task::spawn_blocking(move || {
            let zonos_model_ready = zonos_installed(&runtime, &models_root);
            let diarizer_model_ready = crate::isolate::sortformer::installed(&models_root);
            let models = ModelStore::new(models_root);
            let voice_count = voices.list_blocking().len();
            let python_env_ready = env.is_ready();
            let omnivoice_model_ready = models.is_complete(&OMNIVOICE);
            SetupStatus {
                voice_model_ready: zonos_model_ready
                    || native_ready
                    || (python_env_ready && omnivoice_model_ready)
                    || py.iter().any(|p| p.is_installed()),
                zonos_model_ready,
                python_env_ready,
                omnivoice_model_ready,
                whisper_model_ready: stt.active().installed_in(stt.models_root()),
                voice_ready: match legacy_profile {
                    Some(p) => p.is_some_and(|p| p.is_file()),
                    None => voice_count > 0,
                },
                voice_count,
                speaker_model_ready: speaker.spec().is_none() || speaker.installed(),
                diarizer_model_ready,
            }
        })
        .await
        .unwrap_or(SetupStatus {
            speaker_model_ready: false,
            diarizer_model_ready: false,
            zonos_model_ready: false,
            python_env_ready: false,
            omnivoice_model_ready: false,
            whisper_model_ready: false,
            voice_ready: false,
            voice_count: 0,
            voice_model_ready: false,
        })
    }

    /// Legacy: `<root>/voices/<language>/voice.pt`; errors on an unsafe id.
    pub fn voice_profile_path(&self, language: &str) -> Result<PathBuf> {
        Ok(self
            .voices_dir()
            .join(checked_language(language)?)
            .join(crate::voices::PROFILE_FILE))
    }

    /// Installs whatever is missing with the first-voice policy's model:
    /// see [`run_setup_with`](Self::run_setup_with).
    pub async fn run_setup(
        &self,
        progress: &(dyn Fn(SetupProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.run_setup_with(crate::first_voice::policy().model(), progress, cancel)
            .await
    }

    /// Installs whatever is missing, in order ([`SetupStatus::plan`]): the
    /// first voice model `first_voice` (on a machine with no voice model),
    /// the active speech-to-text model (the default one on a first run),
    /// then the speaker model (CAM++) and the diarizer (NVIDIA Sortformer,
    /// 139 MB, used by voice isolation). Finished steps are skipped and
    /// downloads resume, so it is safe to call again after an error or a
    /// cancel. The two essential steps stop setup at their first failure
    /// (reported with `StepStatus::Error`, then returned). The speaker model
    /// and the diarizer are optional (29.6 MB and 139 MB; the owner's
    /// enrolment and voice isolation offer them again later): a failure is
    /// reported as the step's `Error` and setup still succeeds; a cancel
    /// during it is still a cancel.
    pub async fn run_setup_with(
        &self,
        first_voice: ModelId,
        progress: &(dyn Fn(SetupProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.run_setup_choosing(first_voice, None, progress, cancel)
            .await
    }

    /// [`run_setup_with`](Self::run_setup_with), and on a machine with no
    /// speech-to-text model the wizard's pick `stt` is installed in place of
    /// the default and made the active model ([`SetupStatus::stt_choice`];
    /// the app saves it as `sttModelId`). An unknown id is refused before
    /// anything is installed.
    pub async fn run_setup_choosing(
        &self,
        first_voice: ModelId,
        stt: Option<&str>,
        progress: &(dyn Fn(SetupProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let any_stt = {
            let t = self.stt.clone();
            tokio::task::spawn_blocking(move || t.list().iter().any(|m| m.installed))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?
        };
        let stt_pick = SetupStatus::stt_choice(stt, any_stt)?;
        let _guard = self.setup_lock.lock().await;
        let status = self.setup_status().await;
        let plan = status.plan(first_voice);
        let steps = [
            (SetupStep::VoiceModel, status.voice_model_ready),
            (SetupStep::WhisperModel, status.whisper_model_ready),
            (SetupStep::SpeakerModel, status.speaker_model_ready),
            (SetupStep::DiarizerModel, status.diarizer_model_ready),
        ];
        debug_assert_eq!(plan.len(), steps.iter().filter(|s| !s.1).count());
        for (step, ready) in steps {
            progress(event(
                step,
                if ready {
                    StepStatus::Done
                } else {
                    StepStatus::Pending
                },
                None,
            ));
        }
        for (step, ready) in steps {
            if ready {
                continue;
            }
            progress(event(step, StepStatus::Running, None));
            let download = |p: DownloadProgress| {
                progress(SetupProgress {
                    step,
                    status: StepStatus::Running,
                    downloaded_bytes: Some(p.downloaded_bytes),
                    total_bytes: Some(p.total_bytes),
                    message: (!p.file.is_empty()).then_some(p.file),
                })
            };
            let result = match step {
                SetupStep::VoiceModel => {
                    let cb = |p: ModelProgress| {
                        progress(SetupProgress {
                            step,
                            status: StepStatus::Running,
                            downloaded_bytes: p.downloaded_bytes,
                            total_bytes: p.total_bytes,
                            message: p.message,
                        })
                    };
                    self.install_model_locked(first_voice, &[], &cb, cancel)
                        .await
                }
                SetupStep::WhisperModel => match stt_pick {
                    Some(m) => {
                        let info = crate::stt::SttModelInfo::new(m, false, false);
                        match self.download_stt(&info, &download, cancel).await {
                            Ok(()) => {
                                let t = self.stt.clone();
                                let id = m.id;
                                tokio::task::spawn_blocking(move || t.select(id).map(|_| ()))
                                    .await
                                    .map_err(|e| EngineError::Internal(e.to_string()))
                                    .and_then(|r| r)
                            }
                            Err(e) => Err(e),
                        }
                    }
                    None => {
                        self.download_stt(&self.stt.active(), &download, cancel)
                            .await
                    }
                },
                SetupStep::SpeakerModel => self.speaker.install(&download, cancel).await,
                SetupStep::DiarizerModel => self.install_sortformer_locked(&download, cancel).await,
            };
            match result {
                Ok(()) => progress(event(step, StepStatus::Done, None)),
                Err(e) => {
                    progress(event(step, StepStatus::Error, Some(e.to_string())));
                    let optional =
                        matches!(step, SetupStep::SpeakerModel | SetupStep::DiarizerModel)
                            && !cancel.is_cancelled()
                            && !matches!(e, EngineError::Cancelled);
                    if optional {
                        log::warn!("setup: optional step {step:?} was not installed: {e}");
                        continue;
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// Downloads `model`'s file unless it is there (resumes a partial one).
    async fn download_stt(
        &self,
        model: &SttModelInfo,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let dest = model.path_in(self.stt.models_root());
        let url = format!(
            "{}/{}/resolve/{}/{}",
            self.models.endpoint(),
            model.repo,
            model.revision,
            model.file
        );
        self.models
            .ensure_url(
                &url,
                &model.file,
                model.bytes,
                model.sha256.as_deref(),
                &dest,
                progress,
                cancel,
            )
            .await?;
        if model.id.starts_with("hf-") && !model.installed_in(self.stt.models_root()) {
            let stt = self.stt.clone();
            let model = model.clone();
            tokio::task::spawn_blocking(move || stt.verify_online(&model))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            crate::pyenv::write_atomic(&dest.with_extension("ready"), b"verified").await?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ speech-to-text

    /// `listSttModels` in api.ts: every speech-to-text model, in display
    /// order, with whether it is installed and active (file stats, off the
    /// async threads).
    pub async fn list_stt_models(&self) -> Vec<SttModelInfo> {
        let stt = self.stt.clone();
        tokio::task::spawn_blocking(move || stt.list())
            .await
            .unwrap_or_default()
    }

    /// The model transcriptions use now.
    pub fn active_stt_model(&self) -> SttModelInfo {
        self.stt.active()
    }

    /// Sets the active speech-to-text model from the saved choice at app
    /// start (see [`Transcriber::restore`]). Blocking (file stats): call it
    /// outside the async runtime, as the app does when it builds its state.
    pub fn restore_stt_model(&self, saved: Option<&str>) -> SttModelInfo {
        self.stt.restore(saved)
    }

    /// `installSttModel` in api.ts: downloads one speech-to-text model's
    /// file with byte progress; resumes, checks the SHA-256, and returns at
    /// once (after one event at 100 %) if it is installed. Waits for a
    /// running setup or install first. `UnknownSttModel`, `Cancelled`,
    /// `Network`, `Download`, `Io`.
    pub async fn install_stt_model(
        &self,
        id: &str,
        progress: &(dyn Fn(SttModelProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let model = self
            .stt
            .lookup(id)
            .ok_or_else(|| EngineError::UnknownSttModel(id.to_string()))?;
        let _guard = self.setup_lock.lock().await;
        let cb = |p: DownloadProgress| {
            progress(SttModelProgress {
                model: model.id.to_string(),
                downloaded_bytes: Some(p.downloaded_bytes),
                total_bytes: Some(p.total_bytes),
                message: (!p.file.is_empty()).then_some(p.file),
            })
        };
        self.download_stt(&model, &cb, cancel).await
    }

    /// Whether the hands-free speech detector (Silero VAD, 0.9 MB) is on
    /// disk. A stat, off the async threads.
    pub async fn vad_installed(&self) -> bool {
        let root = self.models_root();
        tokio::task::spawn_blocking(move || crate::stt::vad::vad_installed(&root))
            .await
            .unwrap_or(false)
    }

    /// Downloads the speech detector (see [`crate::stt::vad`]): pinned
    /// commit, size and SHA-256, resumable, like every model. Returns at once
    /// if it is there. Does not wait for other installs: it is a separate
    /// file of under a megabyte. `Cancelled`, `Network`, `Download`, `Io`.
    pub async fn install_vad(
        &self,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        use crate::stt::vad::{VAD_FILE, VAD_REPO, VAD_REVISION, vad_path};
        let dest = vad_path(&self.models_root());
        self.models
            .ensure_file(VAD_REPO, VAD_REVISION, &VAD_FILE, &dest, progress, cancel)
            .await
    }

    /// Loads the speech detector on the CPU. Blocking: call it from a
    /// blocking thread. `Stt` when it is missing or unreadable.
    pub fn load_vad(&self) -> Result<crate::stt::vad::SileroVad> {
        crate::stt::vad::SileroVad::load(&crate::stt::vad::vad_path(&self.models_root()))
    }

    /// `removeSttModel` in api.ts: deletes the model's file and any partial
    /// download. Refused for the active model (`SttModelActive`) and for the
    /// only installed one (`LastSttModel`). Removing a model that is not
    /// there succeeds. Waits for a running setup or install first, so a
    /// download is never deleted under its feet.
    pub async fn remove_stt_model(&self, id: &str) -> Result<()> {
        let model = self
            .stt
            .lookup(id)
            .ok_or_else(|| EngineError::UnknownSttModel(id.to_string()))?;
        let _guard = self.setup_lock.lock().await;
        let stt = self.stt.clone();
        tokio::task::spawn_blocking(move || remove_stt_file(&stt, &model))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?
    }

    /// `selectSttModel` in api.ts: makes `id` the model transcriptions use
    /// and frees the loaded one; the next transcription loads the new one.
    /// `UnknownSttModel`, `SttModelNotInstalled`. Not persisted here: the
    /// app saves the choice and passes it to `restore_stt_model` at start.
    pub async fn select_stt_model(&self, id: &str) -> Result<SttModelInfo> {
        let stt = self.stt.clone();
        let id = id.to_string();
        tokio::task::spawn_blocking(move || stt.select(&id))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?
    }

    // ------------------------------------------------------------ models

    /// `listArtifacts` in api.ts, the engine's part: models, runtimes,
    /// voices and caches under the root, with their sizes. Walks tens of
    /// thousands of files (the venv), so it runs on a blocking thread and
    /// takes a second or so.
    pub async fn artifacts(&self) -> Result<Vec<Artifact>> {
        let root = self.root.clone();
        let pyenv = self.pyenv.clone();
        let zonos_runtime = self.zonos_runtime.clone();
        let chatterbox_runtime = self.chatterbox_runtime.clone();
        let audiocpp_runtime = self.audiocpp_runtime.clone();
        let llama_runtime = self.llama_runtime.clone();
        let voices = self.voices.dir().to_path_buf();
        let yt_dlp = self.media.bundled_yt_dlp_path();
        let (cleaners, models) = (self.cleaners.clone(), self.models.clone());
        let py = self.python_all();
        let speaker = self.speaker.clone();
        let downloads = self.downloads.clone();
        tokio::task::spawn_blocking(move || {
            let downloads = downloads.summary();
            let cleaners =
                (!cleaners.is_empty()).then(|| cleaners.iter().any(|c| c.installed(&models)));
            // The speaker model, only when this build offers one.
            let speaker_row = speaker.spec().map(|_| {
                Artifact::measure(
                    "speaker-model",
                    crate::ArtifactKind::Model,
                    &speaker.models_dir(),
                    Some(speaker.installed()),
                )
            });
            let mut rows = crate::artifacts::scan(&Layout {
                cleaners,
                tts_models: py.iter().any(|p| p.is_installed()),
                root: &root,
                pyenv: &pyenv,
                zonos_runtime: &zonos_runtime,
                chatterbox_runtime: &chatterbox_runtime,
                audiocpp_runtime: &audiocpp_runtime,
                llama_runtime: &llama_runtime,
                voices: &voices,
                yt_dlp: &yt_dlp,
                downloads: Some(downloads),
            });
            rows.extend(speaker_row);
            rows
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))
    }

    /// `listModels` in api.ts: every model, in display order, with whether
    /// it is installed (a few file stats, off the async threads).
    pub async fn list_models(&self) -> Vec<ModelInfo> {
        let mut out = Vec::new();
        let audiocpp = self.audiocpp_backend_here().await;
        for id in ModelId::all() {
            let installed = self.model_installed(id).await;
            let mut info = ModelInfo::new(id, installed);
            info.parameter_values = self.model_params(id);
            let plan = self.install_plan(id, &[]).await;
            if let Some(plan) = &plan {
                info.install_bytes = plan.bytes;
                info.languages_installed = plan
                    .installed
                    .as_ref()
                    .map(|s| s.languages.clone())
                    .unwrap_or_default();
                info.clones = plan
                    .installed
                    .as_ref()
                    .map_or(plan.next.cloning, |s| s.cloning);
                info.install_languages = plan.next.languages.clone();
                info.install_cloning = plan.next.cloning;
                info.cloning_needs_token = id.clones()
                    && id.manifest().is_some_and(|m| m.cloning_gated())
                    && !plan.installed.as_ref().is_some_and(|s| s.cloning)
                    && !plan.next.cloning;
            }
            info.cloning = Some(self.clone_state(id, installed, plan.as_ref()));
            // A model already in memory is counted in what is in use: its
            // own need against what is left would warn wrongly.
            if !self.tts_running(id).await {
                info.too_large = crate::hardware::too_large_here(id.memory().planning_bytes());
            }
            info.support = id.entry().map(crate::hardware::support);
            if let (EngineKind::AudiocppServer, Some((backend, untested))) = (id.kind(), &audiocpp)
            {
                info.support = info.support.map(|s| s.on_backend(backend, *untested));
            }
            out.push(info);
        }
        out
    }

    /// The backend audio.cpp's servers start with here when it is not the
    /// one detection gives (a build the user chose, a build that failed
    /// here), with whether that build is untested; `None`: detection's.
    async fn audiocpp_backend_here(&self) -> Option<(String, bool)> {
        let choice = self.audiocpp_build();
        let rt = self.audiocpp_runtime.clone();
        tokio::task::spawn_blocking(move || {
            let machine = crate::hardware::graphics_key_here();
            let w = rt.wanted(choice)?;
            let refused = rt.is_current(Some(w)) && rt.is_refused_on(machine);
            let detected = crate::audiocpp::wanted_variant();
            if !w.forced && !refused && detected.is_some_and(|d| d.id == w.variant.id) {
                return None;
            }
            let backend = if refused {
                crate::audiocpp::CPU
            } else {
                w.backend
            };
            Some((backend.to_string(), !w.variant.ran))
        })
        .await
        .ok()
        .flatten()
    }

    /// Every model the app knows with its facts, what is in memory now and
    /// what it takes (`facts.rs`). `vad_loaded`: whether hands-free
    /// listening holds the voice detector (the host knows, not the engine).
    pub async fn models_report(&self, vad_loaded: Option<bool>) -> crate::facts::ModelsReport {
        let voices = self.list_models().await;
        let mut processes = self.tts_processes().await;
        let mut manifest_paths = Vec::new();
        for m in voices.iter().filter(|m| m.removable) {
            if let Some(p) = self.model_paths(m.id).await {
                manifest_paths.push((m.id, p));
            }
        }
        let llm_loaded = self.llm.running_model().await.map(|m| m.id.to_string());
        if let Some(pid) = self.llm.pid().await {
            processes.push(("llama-server".to_string(), pid));
        }
        let cleaning = self.clean_lock.try_lock().is_err();
        let inputs = crate::facts::ReportInputs {
            models_root: self.models_root(),
            voice_installed: voices.iter().map(|m| (m.id, m.installed)).collect(),
            voice_active: self.active_model().await,
            voice_paths: manifest_paths,
            stt_active: Some(self.stt.active().id.to_string()),
            stt_loaded: self.stt.loaded_model(),
            stt_device: self.stt.loaded_device(),
            llm_selected: Some(self.active_llm_model().id.to_string()),
            llm_loaded,
            cleaners: Vec::new(),
            vad_loaded,
            speaker: None,
            processes,
            app_pid: Some(std::process::id()),
            total_bytes: None,
            available_bytes: None,
        };
        let (cleaners, models, probe, speaker) = (
            self.cleaners.clone(),
            self.models.clone(),
            self.memory_probe.clone(),
            self.speaker.clone(),
        );
        tokio::task::spawn_blocking(move || {
            let mut inputs = inputs;
            // Its installed check stats files: on this blocking thread.
            inputs.speaker = speaker
                .spec()
                .map(|s| (s, speaker.installed(), speaker.is_loaded()));
            inputs.cleaners = cleaners
                .iter()
                .map(|c| (*c.spec(), c.installed(&models), Some(cleaning)))
                .collect();
            inputs.total_bytes = crate::llm::memory::total_bytes();
            inputs.available_bytes = probe();
            crate::facts::build(&inputs, &crate::llm::memory::resident_bytes)
        })
        .await
        .map(|mut r| {
            // Whether each voice model clones now, from the installed state.
            for f in &mut r.models {
                if let Some(v) = f.voice.as_mut() {
                    v.cloning = voices
                        .iter()
                        .find(|m| m.id.as_str() == f.id)
                        .and_then(|m| m.cloning.clone());
                }
            }
            r
        })
        .unwrap_or_else(|_| crate::facts::ModelsReport {
            machine: crate::facts::Machine {
                total_bytes: None,
                available_bytes: None,
                app_resident_bytes: None,
                app_note: String::new(),
            },
            models: vec![],
            processes: vec![],
        })
    }

    /// `listUserCatalogue`: the user catalogue's entries as read when the
    /// engine started, valid (in the catalogue) and invalid (with why).
    pub fn user_catalogue(&self) -> Vec<crate::catalogue::UserEntry> {
        self.user_catalogue
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The user's audio.cpp build (`models.audiocppBuild`: `auto`, a build
    /// id, `cpu`; `None`: automatic). Cancels a background install of
    /// another build; the host then calls
    /// [`Engine::ensure_audiocpp_runtime`] to install this one.
    pub fn set_audiocpp_build(&self, value: Option<String>) {
        *self
            .audiocpp_choice
            .write()
            .unwrap_or_else(|e| e.into_inner()) = value;
        self.audiocpp_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel();
    }

    /// The choice in effect on this platform.
    pub fn audiocpp_build(&self) -> crate::audiocpp::BuildChoice {
        let v = self
            .audiocpp_choice
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        crate::audiocpp::BuildChoice::parse(v.as_deref(), &crate::llm::runtime::current_target()).0
    }

    /// The build automatic installs here, past the builds that failed on
    /// this machine: (id, backend).
    pub async fn audiocpp_detected(&self) -> Option<(&'static str, &'static str)> {
        let rt = self.audiocpp_runtime.clone();
        tokio::task::spawn_blocking(move || {
            rt.wanted(crate::audiocpp::BuildChoice::Auto)
                .map(|w| (w.variant.id, w.backend))
        })
        .await
        .ok()
        .flatten()
    }

    fn set_audiocpp_activity(&self, a: crate::runtimes::Activity) {
        *self
            .audiocpp_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = a;
    }

    /// Installs the runtime for the build chosen, held by the caller's
    /// lock, its progress kept for the lists ([`Engine::runtimes`]). The
    /// servers running on the previous build are stopped first.
    async fn install_audiocpp_runtime(
        &self,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        use crate::runtimes::Activity;
        for s in &self.audiocpp {
            s.server.shutdown().await;
        }
        self.set_audiocpp_activity(Activity::Installing { done: 0, total: 0 });
        let cb = |done: u64, total: u64, file: &str| {
            self.set_audiocpp_activity(Activity::Installing { done, total });
            progress(done, total, file);
        };
        let r = self
            .audiocpp_runtime
            .install(&self.models, self.audiocpp_build(), &cb, cancel)
            .await;
        self.set_audiocpp_activity(match &r {
            Err(e) if !matches!(e, EngineError::Cancelled) => Activity::Failed(e.to_string()),
            _ => Activity::Idle,
        });
        r
    }

    /// Installs audio.cpp's runtime when it is missing or is not the build
    /// wanted (the user's choice, else the one this machine wants: another
    /// graphics card, a CUDA build that found no device), whatever voice
    /// model is in use: the user's choice of 2026-12-06, so that any
    /// audio.cpp model later needs its weights only. Called by the app at
    /// launch, in the background, and when the user chooses another build.
    /// `Ok(None)`: nothing to do; `Ok(Some(id))`: the build installed.
    /// `progress(done, total, file)` counts the download. Cancelled
    /// (`EngineError::Cancelled`) by [`Engine::set_audiocpp_build`].
    pub async fn ensure_audiocpp_runtime(
        &self,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
    ) -> Result<Option<String>> {
        let cancel = {
            let mut c = self
                .audiocpp_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if c.is_cancelled() {
                *c = CancellationToken::new();
            }
            c.clone()
        };
        let _lock = self.audiocpp_install.lock().await;
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let rt = self.audiocpp_runtime.clone();
        let choice = self.audiocpp_build();
        let (current, wanted) = tokio::task::spawn_blocking(move || {
            let wanted = rt.wanted(choice);
            (rt.is_current(wanted), wanted)
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        let Some(wanted) = wanted.filter(|_| !current) else {
            self.set_audiocpp_activity(crate::runtimes::Activity::Idle);
            return Ok(None);
        };
        self.install_audiocpp_runtime(progress, &cancel).await?;
        Ok(Some(format!("{} ({})", wanted.variant.id, wanted.backend)))
    }

    /// The shared runtimes and what they run (`listRuntimes` in api.ts).
    /// Blocking reads on a blocking thread.
    pub async fn runtimes(&self) -> Vec<crate::runtimes::RuntimeInfo> {
        use crate::runtimes::{
            AudiocppFacts, Delivery, InstalledBuild, Purpose, RuntimeId, RuntimeInfo,
            RuntimeState as S,
        };
        let models_of = |id: RuntimeId| -> Vec<ModelId> {
            ModelId::all()
                .into_iter()
                .filter(|m| RuntimeId::of_kind(m.kind()) == id)
                .collect()
        };
        let choice = self
            .audiocpp_choice
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let activity = self
            .audiocpp_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let art = self.audiocpp_runtime.clone();
        let zrt = self.zonos_runtime.clone();
        let crt = self.chatterbox_runtime.clone();
        let cbuild = self.chatterbox_build_dir.clone();
        let lrt = self.llama_runtime.clone();
        let ldev = self.llama_dir.clone();
        let pyenv = self.pyenv.clone();
        let py = self.python_all();
        let (audiocpp_models, zonos_models, chatterbox_models, python_models) = (
            models_of(RuntimeId::Audiocpp),
            models_of(RuntimeId::ZonosServer),
            models_of(RuntimeId::ChatterboxCpp),
            models_of(RuntimeId::Python),
        );
        tokio::task::spawn_blocking(move || {
            let target = crate::llm::runtime::current_target();
            let machine = crate::hardware::graphics_key_here();
            let refused = art.refused_on(machine);
            let installed = art.is_installed().then(|| InstalledBuild {
                variant: art.variant(),
                backend: art.backend().unwrap_or_default(),
                bytes: art.installed_bytes().unwrap_or(0),
            });
            let mut out = vec![crate::runtimes::audiocpp_row(&AudiocppFacts {
                target: &target,
                nvidia: crate::hardware::nvidia(),
                choice: choice.as_deref(),
                refused: &refused,
                installed,
                activity,
                models: audiocpp_models,
            })];

            // ZONOS3-Mini's server: in the app's bundle (or a developer's
            // build), copied into place with the model.
            let z_installed = zrt.is_installed();
            let mut z = RuntimeInfo::new(
                RuntimeId::ZonosServer,
                Purpose::Voices,
                Delivery::Bundled,
                if z_installed {
                    S::Installed
                } else if zrt.bundle().is_some() {
                    S::Bundled
                } else {
                    S::WithModel
                },
            );
            z.backend = zrt.backend();
            z.bytes = Some(if z_installed {
                zrt.installed_bytes().unwrap_or(0)
            } else {
                crate::zonos::RUNTIME_BYTES_ESTIMATE
            });
            z.models = zonos_models;
            out.push(z);

            // chatterbox.cpp: the fork's release, downloaded with the model.
            let asset = crate::chatterbox::RELEASE.current_asset();
            let c_installed = crt.is_installed();
            let c_source = asset.is_some()
                || crt.bundle().is_some()
                || crate::zonos::runtime::dev_build_named(
                    &crate::chatterbox::RUNTIME,
                    cbuild.as_deref(),
                );
            let mut c = RuntimeInfo::new(
                RuntimeId::ChatterboxCpp,
                Purpose::Voices,
                Delivery::WithModel,
                if c_installed {
                    S::Installed
                } else if c_source {
                    S::WithModel
                } else {
                    S::Unavailable
                },
            );
            c.version = Some(crate::chatterbox::RELEASE.version.into());
            c.backend = crt
                .backend()
                .or_else(|| asset.map(|a| a.backend.to_string()));
            c.bytes = if c_installed {
                crt.installed_bytes()
            } else {
                asset.map(|a| a.size)
            };
            c.models = chatterbox_models;
            out.push(c);

            // uv, Python and one environment per model: their sizes are in
            // each model's.
            let p_installed = pyenv.is_ready() || py.iter().any(|p| p.is_installed());
            let mut p = RuntimeInfo::new(
                RuntimeId::Python,
                Purpose::Voices,
                Delivery::WithModel,
                if p_installed {
                    S::Installed
                } else {
                    S::WithModel
                },
            );
            p.version = Some(format!(
                "uv {} · Python {}",
                crate::pyenv::UV_DOWNLOAD_VERSION,
                crate::pyenv::MANAGED_PYTHON
            ));
            p.models = python_models;
            out.push(p);

            let mut t = RuntimeInfo::new(
                RuntimeId::TranscribeCpp,
                Purpose::SpeechToText,
                Delivery::InApp,
                S::InApp,
            );
            t.version = Some(crate::runtimes::TRANSCRIBE_CPP_VERSION.into());
            t.backend = Some(crate::runtimes::transcribe_backend().into());
            out.push(t);

            // llama.cpp: downloaded with the assistant's first local model.
            let l_asset = crate::llm::runtime::current_asset();
            let l_installed = lrt.is_installed();
            let mut l = RuntimeInfo::new(
                RuntimeId::LlamaCpp,
                Purpose::Assistant,
                Delivery::WithModel,
                if l_installed {
                    S::Installed
                } else if l_asset.is_some()
                    || crate::llm::runtime::dev_llama_dir(ldev.as_deref()).is_some()
                {
                    S::WithModel
                } else {
                    S::Unavailable
                },
            );
            l.version = lrt.build().or_else(|| l_asset.map(|a| a.build.to_string()));
            l.backend = l_asset.map(|a| {
                if a.target.starts_with("macos") {
                    "metal"
                } else {
                    "vulkan"
                }
                .to_string()
            });
            l.bytes = if l_installed {
                lrt.installed_bytes()
            } else {
                l_asset.map(|a| a.size)
            };
            out.push(l);
            out
        })
        .await
        .unwrap_or_default()
    }

    /// The runtime installing `model` would download first, when this
    /// machine lacks it: its name and size, for the install card to say
    /// it is a prerequisite. Read from the runtimes list, so every engine
    /// kind answers the same way: audio.cpp (installed at launch, so
    /// missing only when that did not run or failed), chatterbox.cpp
    /// (downloaded with its first model); zonos3-server comes with the app
    /// and the Python environments count in the model's own size.
    pub async fn missing_runtime(&self, model: ModelId) -> Option<(String, u64)> {
        let id = crate::runtimes::RuntimeId::of_kind(model.kind());
        self.runtimes()
            .await
            .iter()
            .find(|r| r.id == id)
            .and_then(crate::runtimes::RuntimeInfo::to_download)
    }

    fn audiocpp_slot(&self, model: ModelId) -> Option<&AudiocppSlot> {
        self.audiocpp.iter().find(|s| s.model == model)
    }

    /// Whether `model` can clone and generate now.
    pub async fn model_installed(&self, model: ModelId) -> bool {
        let env = self.pyenv.clone();
        let rt = self.zonos_runtime.clone();
        let crt = self.chatterbox_runtime.clone();
        let cbuild = self.chatterbox_build_dir.clone();
        let art = self.audiocpp_runtime.clone();
        let models_root = self.root.join("models");
        let py = self.python_tts(model);
        let kind = model.kind();
        tokio::task::spawn_blocking(move || match kind {
            EngineKind::OmnivoiceSidecar => {
                env.is_ready() && ModelStore::new(models_root).is_complete(&OMNIVOICE)
            }
            EngineKind::ZonosServer => zonos_installed(&rt, &models_root),
            EngineKind::ChatterboxServer => {
                chatterbox_installed(&crt, &models_root, cbuild.as_deref())
            }
            EngineKind::AudiocppServer => crate::models::audiocpp_spec(model)
                .is_some_and(|spec| audiocpp_installed(&art, &models_root, spec)),
            EngineKind::PythonHost => py.is_some_and(|p| p.is_installed()),
        })
        .await
        .unwrap_or(false)
    }

    /// `installModel` in api.ts: installs whatever `model` is missing.
    /// Finished parts are skipped and downloads resume, so it is safe to
    /// call again after an error or a cancel; an installed model returns at
    /// once (after one progress event at 100 %).
    ///
    /// - OmniVoice: the Python environment (progress: `message` = uv lines,
    ///   no bytes), then the weights (bytes of the weights).
    /// - ZONOS3-Mini: the native runtime (copied from the app's bundle, else
    ///   from a local build, see `zonos::runtime::find_source`), then the three GGUF files from
    ///   Hugging Face. Bytes count both together; `message` names the file.
    ///
    /// Errors: `Cancelled`, `RuntimeInstall`, `Network`, `Download`, `Io`,
    /// `Protocol`, `UvUnavailable`, `PythonEnv`. Waits for a running setup
    /// or install to finish first.
    pub async fn install_model(
        &self,
        model: ModelId,
        progress: &(dyn Fn(ModelProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let _guard = self.setup_lock.lock().await;
        let r = self
            .install_model_locked(model, &[], progress, cancel)
            .await;
        self.note_install_outcome(model, &r);
        r
    }

    /// [`Engine::install_model`] adding `languages` (ISO 639-1) to what a
    /// model split by language installs.
    pub async fn install_model_languages(
        &self,
        model: ModelId,
        languages: &[String],
        progress: &(dyn Fn(ModelProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let _guard = self.setup_lock.lock().await;
        let r = self
            .install_model_locked(model, languages, progress, cancel)
            .await;
        self.note_install_outcome(model, &r);
        r
    }

    async fn install_model_locked(
        &self,
        model: ModelId,
        extra: &[String],
        progress: &(dyn Fn(ModelProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let emit = |downloaded: Option<u64>, total: Option<u64>, message: Option<String>| {
            progress(ModelProgress {
                model,
                downloaded_bytes: downloaded,
                total_bytes: total,
                message,
            })
        };
        match model.kind() {
            EngineKind::OmnivoiceSidecar => {
                if !self.pyenv.is_ready() {
                    let log = |line: &str| emit(None, None, Some(line.to_string()));
                    self.pyenv.ensure(&log, cancel).await?;
                }
                let cb = |p: DownloadProgress| {
                    emit(
                        Some(p.downloaded_bytes),
                        Some(p.total_bytes),
                        (!p.file.is_empty()).then_some(p.file),
                    )
                };
                self.models.ensure(&OMNIVOICE, &cb, cancel).await
            }
            EngineKind::ZonosServer => {
                self.install_server_kind(
                    &self.zonos_runtime,
                    self.zonos3_build_dir.clone(),
                    &ZONOS3_MINI,
                    &emit,
                    cancel,
                )
                .await
            }
            EngineKind::ChatterboxServer => {
                // A server still running from a copy to replace would hold
                // its files open (Windows).
                self.chatterbox.shutdown().await;
                self.install_server_kind(
                    &self.chatterbox_runtime,
                    self.chatterbox_build_dir.clone(),
                    &CHATTERBOX,
                    &emit,
                    cancel,
                )
                .await?;
                // The ready-made voices' profiles, in the model's folder.
                if let Some(m) = model.entry() {
                    let cb = |p: DownloadProgress| {
                        emit(
                            Some(p.downloaded_bytes),
                            Some(p.total_bytes),
                            (!p.file.is_empty()).then_some(p.file),
                        )
                    };
                    let dir = self.models.dir(&CHATTERBOX).join(crate::voice_pack::DIR);
                    crate::voice_pack::install(m, &self.models, &dir, &cb, cancel).await?;
                }
                self.remove_superseded_python_install(model).await;
                Ok(())
            }
            EngineKind::AudiocppServer => {
                let slot = self
                    .audiocpp_slot(model)
                    .ok_or(EngineError::ModelNotInstalled(model))?;
                let weights: u64 = slot.spec.pinned.iter().map(|f| f.size).sum();
                let runtime_lock = self.audiocpp_install.lock().await;
                let rt = self.audiocpp_runtime.clone();
                let installed = tokio::task::spawn_blocking(move || {
                    rt.is_installed().then(|| rt.installed_bytes().unwrap_or(0))
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
                let runtime_bytes = match installed {
                    Some(n) => n,
                    None => {
                        let total = std::sync::atomic::AtomicU64::new(0);
                        let cb = |done: u64, t: u64, file: &str| {
                            total.store(t, std::sync::atomic::Ordering::Relaxed);
                            emit(
                                Some(done),
                                Some(t + weights),
                                (!file.is_empty()).then(|| file.to_string()),
                            )
                        };
                        self.install_audiocpp_runtime(&cb, cancel).await?;
                        total.load(std::sync::atomic::Ordering::Relaxed)
                    }
                };
                drop(runtime_lock);
                self.place_local_audiocpp_files(model, slot.spec, runtime_bytes, &emit, cancel)
                    .await?;
                let cb = |p: DownloadProgress| {
                    emit(
                        Some(runtime_bytes + p.downloaded_bytes),
                        Some(runtime_bytes + p.total_bytes),
                        (!p.file.is_empty()).then_some(p.file),
                    )
                };
                self.models.ensure(slot.spec, &cb, cancel).await
            }
            EngineKind::PythonHost => {
                let py = self
                    .python_tts(model)
                    .ok_or(EngineError::ModelNotInstalled(model))?;
                let p2 = py.clone();
                let installed = tokio::task::spawn_blocking(move || p2.installed())
                    .await
                    .map_err(|e| EngineError::Internal(e.to_string()))?;
                let sel = self.planned_selection(py.manifest(), installed.as_ref(), extra);
                let token = self
                    .install_prefs
                    .read()
                    .unwrap_or_else(|e| e.into_inner())
                    .hf_token
                    .clone();
                log::info!(
                    "{model}: installing languages {:?}, cloning parts {}",
                    sel.languages,
                    sel.cloning
                );
                let cb = |d: Option<u64>, t: Option<u64>, m: Option<String>| emit(d, t, m);
                py.install(
                    &self.models,
                    self.tts_model_dir.as_deref(),
                    &sel,
                    token.as_deref(),
                    &cb,
                    cancel,
                )
                .await
            }
        }
    }

    /// The development shortcut of the manifest models
    /// ([`EngineOptions::tts_model_dir`]) for an `audiocpp-server` entry:
    /// each of its files found there at its size is linked or copied into
    /// the model folder, hash checked, so that [`ModelStore::ensure`] finds
    /// it complete and downloads nothing.
    async fn place_local_audiocpp_files(
        &self,
        model: ModelId,
        spec: &'static ModelSpec,
        runtime_bytes: u64,
        emit: &(dyn Fn(Option<u64>, Option<u64>, Option<String>) + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let (Some(dir), Some(entry)) = (self.tts_model_dir.as_deref(), model.entry()) else {
            return Ok(());
        };
        let folder = self.models.dir(spec);
        let total = runtime_bytes + entry.files.iter().map(|f| f.size).sum::<u64>();
        let mut done = runtime_bytes;
        for f in &entry.files {
            let dest = folder.join(&f.path);
            if tokio::fs::metadata(&dest)
                .await
                .is_ok_and(|m| m.is_file() && m.len() == f.size)
            {
                done += f.size;
                continue;
            }
            let Some(src) = crate::tts_models::local_file_source(dir, entry, f) else {
                continue;
            };
            let (base, size, label) = (done, f.size, format!("copying {}", f.path));
            let checked = |read: u64| {
                emit(
                    Some(base + read.min(size)),
                    Some(total),
                    Some(label.clone()),
                )
            };
            crate::tts_models::place_local_file(&src, &dest, &f.sha256, &checked, cancel).await?;
            done += f.size;
        }
        Ok(())
    }

    /// Installs what a native server kind is missing: its runtime (copied
    /// from the app's bundle, else from a local build), then its pinned
    /// model files. Progress counts both.
    async fn install_server_kind(
        &self,
        runtime: &Runtime,
        build_dir: Option<PathBuf>,
        spec: &'static ModelSpec,
        emit: &(dyn Fn(Option<u64>, Option<u64>, Option<String>) + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let rspec = runtime.spec();
        let weights: u64 = spec.pinned.iter().map(|f| f.size).sum();
        let (rt, dev) = (runtime.clone(), build_dir.clone());
        let installed_rt = tokio::task::spawn_blocking(move || {
            // A copy that is not the bundle's, or not the pinned release's,
            // is replaced.
            (rt.is_installed() && !rt.bundle_differs() && !rt.release_differs(dev.as_deref()))
                .then(|| rt.installed_bytes().unwrap_or(0))
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        let runtime_bytes = match installed_rt {
            Some(n) => n,
            None => {
                let (bundle, dev) = (runtime.bundle().map(Path::to_path_buf), build_dir.clone());
                let source = tokio::task::spawn_blocking(move || {
                    crate::zonos::runtime::find_source_for(rspec, bundle.as_deref(), dev.as_deref())
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
                let total = std::sync::atomic::AtomicU64::new(0);
                let cb = |done: u64, t: u64, file: &str| {
                    total.store(t, std::sync::atomic::Ordering::Relaxed);
                    emit(
                        Some(done),
                        Some(t + weights),
                        (!file.is_empty()).then(|| file.to_string()),
                    )
                };
                runtime.install(&source, &self.models, &cb, cancel).await?;
                total.load(std::sync::atomic::Ordering::Relaxed)
            }
        };
        let cb = |p: DownloadProgress| {
            emit(
                Some(runtime_bytes + p.downloaded_bytes),
                Some(runtime_bytes + p.total_bytes),
                (!p.file.is_empty()).then_some(p.file),
            )
        };
        self.models.ensure(spec, &cb, cancel).await
    }

    /// Deletes what a former `python-host` version of `model` left under
    /// the root (its files and its own Python environment): no entry runs
    /// them any more, so nothing else would ever remove them. Failures are
    /// logged only.
    async fn remove_superseded_python_install(&self, model: ModelId) {
        for dir in [
            self.root.join("models").join("tts").join(model.as_str()),
            self.root.join("python-envs").join(model.as_str()),
        ] {
            match tokio::fs::remove_dir_all(&dir).await {
                Ok(()) => log::info!("{model}: removed the superseded {}", dir.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => log::warn!("{model}: could not remove {}: {e}", dir.display()),
            }
        }
    }

    /// The engine of a manifest model.
    pub fn python_tts(&self, model: ModelId) -> Option<Arc<PythonTts>> {
        self.python_all()
            .into_iter()
            .find(|p| p.manifest().id == model.as_str())
    }

    /// Every manifest engine, in display order.
    fn python_all(&self) -> Vec<Arc<PythonTts>> {
        self.python_tts
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// An entry the user accepted (`entry_proposal`): saved under the user
    /// catalogue (`<root>/catalogue/<id>/entry.toml`), validated again as
    /// any user entry, and joined to the catalogue now, with its engine, so
    /// it lists and installs without a restart. Downloads nothing.
    pub async fn add_catalogue_entry(
        &self,
        entry: &crate::entry_proposal::ProposedEntry,
    ) -> Result<ModelId> {
        let root = self.root.clone();
        let e = entry.clone();
        let saved = tokio::task::spawn_blocking(move || crate::entry_proposal::save(&root, &e))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?
            .map_err(EngineError::Protocol)?;
        let id = saved.id.clone();
        let added = crate::tts_models::register_user_entries(vec![saved]);
        if added.is_empty() {
            return Err(EngineError::Protocol(format!(
                "{id} is already in the catalogue"
            )));
        }
        let m = crate::tts_models::manifest(&id)
            .ok_or_else(|| EngineError::Internal(format!("{id}: not registered")))?;
        if let Some(py) = PythonTts::new(m, &self.python_parts) {
            self.python_tts
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .push(Arc::new(py));
        }
        let root = self.root.clone();
        let listing = tokio::task::spawn_blocking(move || crate::catalogue::load(&root).1)
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?;
        *self
            .user_catalogue
            .write()
            .unwrap_or_else(|e| e.into_inner()) = listing;
        log::info!("catalogue entry {id} added by the user (proposed by the assistant)");
        ModelId::named(&id).ok_or_else(|| EngineError::Internal(format!("{id}: no model id")))
    }

    /// Where a manifest model's files and environment are, and their size
    /// on disk now (`None` when nothing is there). Blocking walk off the
    /// async threads.
    pub async fn model_paths(&self, model: ModelId) -> Option<ModelPaths> {
        let py = self.python_tts(model)?;
        tokio::task::spawn_blocking(move || {
            let (files, env) = py.disk_bytes();
            ModelPaths {
                model_dir: py.model_dir().to_path_buf(),
                env_dir: py.env_dir(),
                model_bytes: files,
                env_bytes: env,
            }
        })
        .await
        .ok()
    }

    /// `removeModel`: stops a manifest model and deletes its files and its
    /// Python environment. The voices made with it are kept (they cannot
    /// speak until it is installed again). Refused for the built-in models
    /// (`NotRemovable`). Waits for a running install.
    pub async fn remove_model(&self, model: ModelId) -> Result<()> {
        let py = self
            .python_tts(model)
            .ok_or(EngineError::NotRemovable(model))?;
        let _guard = self.setup_lock.lock().await;
        // Out of the memory rule first: a request in flight finishes.
        let mut w = self.residency.write().await;
        if w.has_tts(model) {
            w.remove_tts(model);
            self.sync_residency(&w);
        }
        let env = py.env_dir();
        let sharing: Vec<Arc<PythonTts>> = self
            .python_all()
            .iter()
            .filter(|p| !Arc::ptr_eq(p, &py) && p.env_dir() == env)
            .cloned()
            .collect();
        let keep_env = tokio::task::spawn_blocking(move || {
            sharing.iter().any(|p| {
                crate::tts_models::installed_selection(p.manifest(), p.model_dir()).is_some()
            })
        })
        .await
        .unwrap_or(true);
        py.remove(keep_env).await?;
        drop(w);
        log::info!("{model} removed");
        Ok(())
    }

    /// Whether `model`'s process is running now (its model loaded or
    /// loading).
    pub async fn tts_running(&self, model: ModelId) -> bool {
        match model.kind() {
            EngineKind::OmnivoiceSidecar => self.tts.pid().await.is_some(),
            EngineKind::ZonosServer => self.zonos.pid().await.is_some(),
            EngineKind::ChatterboxServer => self.chatterbox.pid().await.is_some(),
            EngineKind::AudiocppServer => match self.audiocpp_slot(model) {
                Some(s) => s.server.pid().await.is_some(),
                None => false,
            },
            EngineKind::PythonHost => match self.python_tts(model) {
                Some(p) => p.pid().await.is_some(),
                None => false,
            },
        }
    }

    /// The device of `model`'s last load, when its engine reports one.
    pub fn tts_device(&self, model: ModelId) -> Option<String> {
        match model.kind() {
            EngineKind::OmnivoiceSidecar => self.tts.load_info().map(|i| i.device),
            // The bundle's backend; a development copy has none recorded,
            // and the macOS builds so far were Metal.
            EngineKind::ZonosServer => Some(self.zonos_runtime.backend().unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "metal".into()
                } else {
                    "cpu".into()
                }
            })),
            // The backend the runtime was built with, when its bundle
            // recorded one; a development copy does not.
            EngineKind::ChatterboxServer => self.chatterbox_runtime.backend(),
            EngineKind::AudiocppServer => self
                .audiocpp_slot(model)
                .and_then(|s| s.server.live_backend_now())
                .or_else(|| self.audiocpp_runtime.backend()),
            EngineKind::PythonHost => self
                .python_tts(model)
                .and_then(|p| p.load_info())
                .map(|i| i.device),
        }
    }

    /// The process of the voice model in memory, if it has one: (kind, pid).
    async fn tts_processes(&self) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        if let Some(pid) = self.tts.pid().await {
            out.push(("omnivoice-sidecar".to_string(), pid));
        }
        if let Some(pid) = self.zonos.pid().await {
            out.push(("zonos3-server".to_string(), pid));
        }
        if let Some(pid) = self.chatterbox.pid().await {
            out.push((EngineKind::ChatterboxServer.as_str().to_string(), pid));
        }
        for s in &self.audiocpp {
            if let Some(pid) = s.server.pid().await {
                out.push((format!("tts:{}", s.model.as_str()), pid));
            }
        }
        for p in &self.python_all() {
            if let Some(pid) = p.pid().await {
                out.push((format!("tts:{}", p.manifest().id), pid));
            }
        }
        out
    }

    /// Stops every voice model's process except `keep`'s.
    async fn stop_tts_except(&self, keep: &[ModelId]) {
        for other in ModelId::all() {
            if keep.contains(&other) {
                continue;
            }
            match other.kind() {
                EngineKind::OmnivoiceSidecar => self.tts.shutdown().await,
                EngineKind::ZonosServer => self.zonos.shutdown().await,
                EngineKind::ChatterboxServer => self.chatterbox.shutdown().await,
                EngineKind::AudiocppServer => {
                    if let Some(s) = self.audiocpp_slot(other) {
                        s.server.shutdown().await;
                    }
                }
                EngineKind::PythonHost => {
                    if let Some(p) = self.python_tts(other) {
                        p.shutdown().await;
                    }
                }
            }
        }
    }

    /// The memory rule of `llm/memory.rs`, applied before a heavy manifest
    /// model loads: refused with the figures when it clearly does not fit
    /// (nothing is unloaded then), counting what loading it frees (the other
    /// voice model's process and, for a heavy one, the local language
    /// model). Built-in models and models already running pass.
    async fn check_tts_memory(&self, model: ModelId) -> Result<()> {
        use crate::llm::memory::{MemoryFit, judge, resident_bytes};
        let Some(py) = self.python_tts(model) else {
            return Ok(());
        };
        if !py.heavy() || py.pid().await.is_some() || !self.check_install {
            return Ok(());
        }
        let Some(needed) = model.memory().planning_bytes() else {
            return Ok(());
        };
        let mut freed: Vec<u32> = self
            .tts_processes()
            .await
            .into_iter()
            .map(|p| p.1)
            .collect();
        if let Some(pid) = self.llm.pid().await {
            freed.push(pid);
        }
        let probe = self.memory_probe.clone();
        let available = tokio::task::spawn_blocking(move || {
            probe().map(|a| a + freed.iter().filter_map(|&p| resident_bytes(p)).sum::<u64>())
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        match (judge(needed, available), available) {
            (MemoryFit::DoesNotFit, Some(a)) => {
                log::warn!("not loading {model}: needs {needed} bytes, {a} available");
                Err(EngineError::TtsInsufficientMemory {
                    model,
                    needed_bytes: needed,
                    available_bytes: a,
                })
            }
            (MemoryFit::Tight, Some(a)) => {
                log::warn!("loading {model} with little memory: needs {needed}, {a} available");
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The engine of `model`.
    fn engine_for(&self, model: ModelId) -> Arc<dyn TtsEngine> {
        match model.kind() {
            EngineKind::OmnivoiceSidecar => self.tts.clone(),
            EngineKind::ZonosServer => self.zonos.clone(),
            EngineKind::ChatterboxServer => self.chatterbox.clone(),
            EngineKind::AudiocppServer => match self.audiocpp_slot(model) {
                Some(s) => s.server.clone(),
                None => self.tts.clone(),
            },
            EngineKind::PythonHost => match self.python_tts(model) {
                Some(p) => p,
                // Unreachable: a manifest id parses only for a shipped
                // manifest, which always has an engine. OmniVoice's sidecar
                // then fails with its own error rather than panicking.
                None => self.tts.clone(),
            },
        }
    }

    /// Makes `model` resident in memory, keeping a second voice model alongside
    /// it only when [`Hardware::can_coexist_tts`] says this machine has enough
    /// memory; otherwise stops the other voice models first (and the local
    /// language model, for OmniVoice).
    async fn use_model(&self, model: ModelId) -> tokio::sync::RwLockReadGuard<'_, Residency> {
        let fits = |r: &Residency| r.has_tts(model) && !(model.heavy() && r.llm);
        {
            let r = self.residency.read().await;
            if fits(&r) {
                return r;
            }
        }
        let mut w = self.residency.write().await;
        if !fits(&w) {
            if model.heavy() && w.llm {
                if let Some(m) = self.llm.shutdown().await {
                    log::info!("language model {} unloaded for {model}", m.id);
                    self.notify(ResidencyEvent::LlmUnloaded {
                        model: m.id.into(),
                        reason: UnloadReason::Omnivoice,
                    });
                }
                w.llm = false;
            }
            if !w.has_tts(model) {
                if let Some(prev) = w.tts
                    && self.hardware.can_coexist_tts(prev, model)
                {
                    self.stop_tts_except(&[prev, model]).await;
                    if let Some(dropped) = w.tts_extra.replace(prev) {
                        log::info!("voice model {dropped} unloaded to keep {prev} and {model}");
                    }
                    w.tts = Some(model);
                    log::info!(
                        "voice model {model} loaded alongside {prev} (hardware memory fits both)"
                    );
                } else {
                    self.stop_tts_except(&[model]).await;
                    if let Some(prev) = w.tts {
                        log::info!("voice model switched from {prev} to {model}; {prev} unloaded");
                    }
                    w.tts = Some(model);
                    w.tts_extra = None;
                }
            }
        }
        self.sync_residency(&w);
        w.downgrade()
    }

    fn sync_residency(&self, r: &Residency) {
        if let Ok(mut g) = self.residency_live.lock() {
            g.tts = r.tts;
            g.llm = r.llm;
        }
    }

    /// Tracker of running and recently finished heavy tasks.
    pub fn tasks(&self) -> &Arc<crate::runtime_diag::TaskTracker> {
        &self.tasks
    }

    /// Recent speech-to-text runs (bounded ring, durations and model id only).
    pub fn recent_stt_runs(&self) -> Vec<crate::runtime_diag::SttRun> {
        self.stt.recent_runs()
    }

    /// Sanitized snapshot of runtime diagnostics for `describe_runtime`:
    /// where loaded components run (never guessing when unknown), recent STT
    /// runs, active and finished heavy tasks, machine memory/GPU, and the
    /// memory residency rule's state.
    pub async fn runtime_snapshot(
        &self,
        vad_loaded: Option<bool>,
    ) -> crate::runtime_diag::EngineRuntimeSnapshot {
        use crate::runtime_diag::{
            EngineRuntimeSnapshot, GpuRuntime, LoadedComponent, MachineRuntime, ResidencyRuntime,
        };

        let mut components = Vec::new();

        // 1. Speech-to-text (non-blocking mirror updated on load/unload).
        if let Some((model_id, device)) = self.stt.loaded_info_now() {
            components.push(LoadedComponent {
                component: "speech_to_text".into(),
                model_id,
                engine: "transcribe.cpp".into(),
                device,
                detail: None,
            });
        }

        // Read tiny runtime manifests and OS memory probes off the async core.
        let zonos_running = self.zonos.is_running_now();
        let zonos_gpu = self.zonos.gpu_requested();
        let chatterbox_running = self.chatterbox.is_running_now();
        let chatterbox_gpu = self.chatterbox.gpu_requested();
        let audiocpp_live: Vec<(ModelId, String)> = self
            .audiocpp
            .iter()
            .filter_map(|s| s.server.live_backend_now().map(|b| (s.model, b)))
            .collect();
        let zonos_rt = self.zonos_runtime.clone();
        let chatterbox_rt = self.chatterbox_runtime.clone();
        let audiocpp_rt = self.audiocpp_runtime.clone();
        let probe = self.memory_probe.clone();

        let (zonos_backend, chatterbox_backend, audiocpp_variant, available_memory_bytes, gpu) =
            tokio::task::spawn_blocking(move || {
                let zb = if zonos_running {
                    zonos_rt.backend()
                } else {
                    None
                };
                let cb = if chatterbox_running {
                    chatterbox_rt.backend()
                } else {
                    None
                };
                let av = if !audiocpp_live.is_empty() {
                    audiocpp_rt.variant().map(|v| v.id.to_string())
                } else {
                    None
                };
                let avail = probe();
                let hw = &crate::hardware::here().0;
                let gpu = if let Some(g) = &hw.gpu {
                    Some(GpuRuntime {
                        name: g.name.clone(),
                        memory_bytes: Some(g.memory_bytes),
                        used_bytes: crate::llm::gpu::dedicated_memory_in_use_bytes(),
                    })
                } else {
                    crate::hardware::nvidia().first().map(|g| GpuRuntime {
                        name: g.name.clone(),
                        memory_bytes: None,
                        used_bytes: None,
                    })
                };
                (zb, cb, av, avail, gpu)
            })
            .await
            .unwrap_or((None, None, None, None, None));

        // 2. Voice models, each through its own engine kind's live state.
        for model in ModelId::all() {
            match model.kind() {
                EngineKind::OmnivoiceSidecar => {
                    if let Some((device, dtype)) = self.tts.live_info_now() {
                        components.push(LoadedComponent {
                            component: "voice".into(),
                            model_id: model.as_str().into(),
                            engine: "python-sidecar".into(),
                            device,
                            detail: dtype,
                        });
                    }
                }
                EngineKind::ZonosServer => {
                    if zonos_running {
                        components.push(LoadedComponent {
                            component: "voice".into(),
                            model_id: model.as_str().into(),
                            engine: "zonos3-server".into(),
                            device: if !zonos_gpu {
                                Some("cpu".into())
                            } else {
                                zonos_backend.clone()
                            },
                            detail: None,
                        });
                    }
                }
                EngineKind::ChatterboxServer => {
                    if chatterbox_running {
                        components.push(LoadedComponent {
                            component: "voice".into(),
                            model_id: model.as_str().into(),
                            engine: "chatterbox-server".into(),
                            device: if !chatterbox_gpu {
                                Some("cpu".into())
                            } else {
                                chatterbox_backend.clone()
                            },
                            detail: None,
                        });
                    }
                }
                EngineKind::AudiocppServer => {
                    if let Some(backend) = self
                        .audiocpp_slot(model)
                        .and_then(|s| s.server.live_backend_now())
                    {
                        components.push(LoadedComponent {
                            component: "voice".into(),
                            model_id: model.as_str().into(),
                            engine: "audio.cpp".into(),
                            device: Some(backend),
                            detail: audiocpp_variant.clone(),
                        });
                    }
                }
                EngineKind::PythonHost => {
                    if let Some((device, dtype)) =
                        self.python_tts(model).and_then(|p| p.live_device_now())
                    {
                        components.push(LoadedComponent {
                            component: "voice".into(),
                            model_id: model.as_str().into(),
                            engine: "python-sidecar".into(),
                            device,
                            detail: dtype,
                        });
                    }
                }
            }
        }

        // 3. Local LLM (llama-server).
        let llm_live = self.llm.live_info_now();
        if let Some(info) = &llm_live {
            let device = if info.gpu_layers == 0 {
                Some("cpu".to_string())
            } else {
                crate::llm::runtime::current_asset().map(|a| {
                    if a.target.starts_with("macos") {
                        "metal".to_string()
                    } else {
                        "vulkan".to_string()
                    }
                })
            };
            let detail = format!(
                "{}, flash_attention={}",
                info.offload_note,
                if info.flash_attention { "on" } else { "off" }
            );
            components.push(LoadedComponent {
                component: "local_llm".into(),
                model_id: info.model_id.into(),
                engine: "llama-server".into(),
                device,
                detail: Some(detail),
            });
        }

        // 4. Voice separator, cleaner, diarizer, speaker verification, VAD.
        for sep in &self.separators {
            if let Some((device, dtype)) = sep.live_device_now() {
                components.push(LoadedComponent {
                    component: "separator".into(),
                    model_id: sep.manifest().id.clone(),
                    engine: "python-sidecar".into(),
                    device: device.or_else(|| Some("cpu".into())),
                    detail: dtype,
                });
            }
        }
        if let Some(id) = self.active_cleaner.lock().ok().and_then(|g| g.clone()) {
            components.push(LoadedComponent {
                component: "cleaner".into(),
                model_id: id,
                engine: "tract-onnx".into(),
                device: Some("cpu".into()),
                detail: None,
            });
        }
        if let Some((id, device)) = self.active_diarizer.lock().ok().and_then(|g| g.clone()) {
            components.push(LoadedComponent {
                component: "diarizer".into(),
                model_id: id.into(),
                engine: "transcribe.cpp".into(),
                device: Some(device),
                detail: None,
            });
        }
        if self.speaker.is_loaded()
            && let Some(spec) = self.speaker.spec()
        {
            components.push(LoadedComponent {
                component: "speaker_verification".into(),
                model_id: spec.id.into(),
                engine: "tract-onnx".into(),
                device: Some("cpu".into()),
                detail: None,
            });
        }
        if vad_loaded == Some(true) {
            components.push(LoadedComponent {
                component: "voice_detector".into(),
                model_id: "silero-vad-v6.2".into(),
                engine: "transcribe.cpp".into(),
                device: Some("CPU".into()),
                detail: None,
            });
        }

        // 5. Residency state.
        let res_live = self
            .residency_live
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let tts = res_live.tts.map(|m| m.as_str().to_string());
        let tts_heavy = res_live.tts.is_some_and(ModelId::heavy);
        let llm_holder = if res_live.llm {
            llm_live
                .as_ref()
                .map(|i| i.model_id.to_string())
                .or_else(|| Some(self.active_llm_model().id.to_string()))
        } else {
            None
        };
        let separator_holder = res_live.separator;
        let heavy_holder = if let Some(sep) = &separator_holder {
            Some(format!("separator:{sep}"))
        } else if let Some(l) = &llm_holder {
            Some(format!("local_llm:{l}"))
        } else if tts_heavy {
            tts.as_ref().map(|t| format!("voice:{t}"))
        } else {
            None
        };

        let (active_tasks, recent_tasks) = self.tasks.snapshot();
        let total_memory_bytes = crate::hardware::here().0.total_memory_bytes;

        EngineRuntimeSnapshot {
            components,
            stt_runs: self.stt.recent_runs(),
            active_tasks,
            recent_tasks,
            machine: MachineRuntime {
                total_memory_bytes,
                available_memory_bytes,
                gpu,
                residency: ResidencyRuntime {
                    heavy_holder,
                    tts,
                    tts_heavy,
                    llm: llm_holder,
                    separator: separator_holder,
                },
            },
        }
    }

    /// Refuses a model that is not installed or does not speak `language`.
    /// OmniVoice's installation is checked by its sidecar when it starts,
    /// with a more precise error (`PythonEnvMissing`, `ModelMissing`).
    async fn check_model(&self, model: ModelId, language: &str) -> Result<()> {
        if !model.speaks(language) {
            return Err(EngineError::LanguageUnsupported {
                model,
                language: language.to_string(),
            });
        }
        if self.check_install
            && model.kind() != EngineKind::OmnivoiceSidecar
            && !self.model_installed(model).await
        {
            return Err(EngineError::ModelNotInstalled(model));
        }
        // A model with one component per language speaks only those
        // installed.
        if self.check_install
            && let Some(py) = self.python_tts(model)
            && py.manifest().split()
        {
            let lang = language.split(['-', '_']).next().unwrap_or("").to_string();
            let installed = tokio::task::spawn_blocking(move || py.installed())
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
            if installed.is_some_and(|s| !s.languages.contains(&lang))
                && model
                    .manifest()
                    .is_some_and(|m| !m.component_languages().is_empty())
            {
                return Err(EngineError::LanguageNotInstalled(model, lang));
            }
        }
        Ok(())
    }

    /// Whether `model` can clone with what is installed: a model that
    /// clones, and for one whose cloning parts are separate, those parts.
    pub async fn clones_now(&self, model: ModelId) -> bool {
        if !model.clones() {
            return false;
        }
        match self.python_tts(model) {
            Some(py) if py.manifest().split() => {
                tokio::task::spawn_blocking(move || py.installed().is_some_and(|s| s.cloning))
                    .await
                    .unwrap_or(false)
            }
            _ => true,
        }
    }

    // ------------------------------------------------------------ language model

    /// Receives every [`ResidencyEvent`] from now on (one listener; a new
    /// one replaces it). Called from engine tasks: keep it quick.
    pub fn set_residency_listener(&self, f: ResidencyListener) {
        if let Ok(mut l) = self.listener.lock() {
            *l = Some(f);
        }
    }

    fn notify(&self, e: ResidencyEvent) {
        let f = self.listener.lock().ok().and_then(|l| l.clone());
        if let Some(f) = f {
            f(e);
        }
    }

    /// How long the language model stays loaded without a request (default
    /// 5 minutes).
    pub fn set_llm_idle_timeout(&self, d: Duration) {
        self.llm.set_idle_timeout(d);
    }

    /// The `llama-server` runtime folder (`<root>/runtimes/llama`).
    pub fn llama_runtime(&self) -> &LlamaRuntime {
        &self.llama_runtime
    }

    /// The language model the assistant uses.
    pub fn active_llm_model(&self) -> &'static LlmModel {
        self.llm_selected
            .lock()
            .map(|m| *m)
            .unwrap_or_else(|e| *e.into_inner())
    }

    fn set_selected(&self, m: &'static LlmModel) {
        match self.llm_selected.lock() {
            Ok(mut s) => *s = m,
            Err(e) => *e.into_inner() = m,
        }
    }

    fn models_root(&self) -> PathBuf {
        self.root.join("models")
    }

    /// Sets the selected language model from the saved choice at app start:
    /// `saved` if it is known and installed, else an installed model, else
    /// `saved` if known, else the default. Blocking (file stats).
    pub fn restore_llm_model(&self, saved: Option<&str>) -> &'static LlmModel {
        let root = self.models_root();
        let saved = saved.and_then(llm_model);
        let m = saved
            .filter(|m| m.installed_in(&root))
            .or_else(|| LLM_MODELS.iter().find(|m| m.installed_in(&root)))
            .or(saved)
            .unwrap_or_else(default_llm_model);
        self.set_selected(m);
        m
    }

    /// `listLlmModels` in api.ts (file stats, off the async threads). A
    /// model being loaded is not `loaded` yet: the list never waits for the
    /// load (`LlmServer::running_model_now`).
    pub async fn list_llm_models(&self) -> Vec<LlmModelInfo> {
        let loaded = self.llm.running_model_now().map(|m| m.id);
        let selected = self.active_llm_model().id;
        let root = self.models_root();
        tokio::task::spawn_blocking(move || {
            LLM_MODELS
                .iter()
                .map(|m| {
                    LlmModelInfo::new(
                        m,
                        m.installed_in(&root),
                        m.id == selected,
                        loaded == Some(m.id),
                    )
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// `getLlmRuntime` in api.ts.
    pub async fn llm_runtime_status(&self) -> LlmRuntimeInfo {
        let rt = self.llama_runtime.clone();
        let (installed, build, bytes) = tokio::task::spawn_blocking(move || {
            (rt.is_installed(), rt.build(), rt.installed_bytes())
        })
        .await
        .unwrap_or((false, None, None));
        // Never waits for a load in progress: not running yet.
        let loaded = self.llm.running_model_now();
        LlmRuntimeInfo {
            installed,
            build: if installed { build } else { None },
            bytes: if installed { bytes } else { None },
            supported: crate::llm::current_asset().is_some()
                || crate::llm::runtime::dev_llama_dir(self.llama_dir.as_deref()).is_some(),
            running: loaded.is_some(),
            loaded_model_id: loaded.map(|m| m.id.to_string()),
        }
    }

    /// Whether `llama-server` runs now.
    pub async fn llm_loaded(&self) -> bool {
        self.llm.running_model().await.is_some()
    }

    /// The process id of `llama-server`, while it runs.
    pub async fn llm_pid(&self) -> Option<u32> {
        self.llm.pid().await
    }

    /// The folder of the development shortcut for model files.
    fn llm_model_dev_dir(&self) -> Option<PathBuf> {
        self.llm_model_dir.clone().or_else(|| {
            std::env::var_os(LLM_MODEL_DIR_VAR)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
    }

    /// `installLlmModel` in api.ts: installs the llama.cpp runtime if it is
    /// missing (the pinned release archive, hash-checked, or the
    /// `CLONE_STUDIO_LLAMA_DIR` folder), then the model's file (resumable,
    /// hash-checked download from Hugging Face, or a hard link or copy from
    /// `CLONE_STUDIO_LLM_MODEL_DIR`, where a file with the pinned name and
    /// size is taken as is: its hash is not computed again). Bytes count
    /// both together. Waits for a running setup or install first; returns at
    /// once when everything is there. Does not select the model.
    pub async fn install_llm_model(
        &self,
        id: &str,
        progress: &(dyn Fn(LlmModelProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let model = llm_model(id).ok_or_else(|| EngineError::UnknownLlmModel(id.to_string()))?;
        let _guard = self.setup_lock.lock().await;
        let emit = |done: u64, total: u64, message: Option<String>| {
            progress(LlmModelProgress {
                model: model.id.to_string(),
                downloaded_bytes: Some(done),
                total_bytes: Some(total),
                message,
            })
        };
        let rt = self.llama_runtime.clone();
        let rt_installed = tokio::task::spawn_blocking(move || rt.is_installed())
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?;
        let mut runtime_bytes = 0u64;
        if !rt_installed {
            let dev = crate::llm::runtime::dev_llama_dir(self.llama_dir.as_deref());
            let seen = std::sync::atomic::AtomicU64::new(0);
            let cb = |done: u64, total: u64, file: &str| {
                seen.store(total, std::sync::atomic::Ordering::Relaxed);
                emit(
                    done,
                    total + model.file.size,
                    (!file.is_empty()).then(|| file.to_string()),
                )
            };
            self.llama_runtime
                .install(&self.models, dev.as_deref(), &cb, cancel)
                .await?;
            runtime_bytes = seen.load(std::sync::atomic::Ordering::Relaxed);
        }
        let total = runtime_bytes + model.file.size;
        let dest = model.path_in(&self.models_root());
        if let Some(src) = self.dev_model_file(model).await {
            let cb = |done: u64| emit(runtime_bytes + done, total, Some(model.file_name().into()));
            return link_or_copy(&src, &dest, model.file.size, &cb, cancel).await;
        }
        let cb = |p: DownloadProgress| {
            emit(
                runtime_bytes + p.downloaded_bytes,
                total,
                Some(model.file_name().into()),
            )
        };
        self.models
            .ensure_file(model.repo, model.revision, &model.file, &dest, &cb, cancel)
            .await
    }

    /// The model's file in the development folder (or one folder below it),
    /// with the pinned size.
    async fn dev_model_file(&self, model: &'static LlmModel) -> Option<PathBuf> {
        let dir = self.llm_model_dev_dir()?;
        tokio::task::spawn_blocking(move || {
            let ok = |p: &Path| {
                std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == model.file.size)
            };
            let direct = dir.join(model.file_name());
            if ok(&direct) {
                return Some(direct);
            }
            let mut subs: Vec<PathBuf> = std::fs::read_dir(&dir)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            subs.sort();
            subs.into_iter()
                .map(|d| d.join(model.file_name()))
                .find(|p| ok(p))
        })
        .await
        .ok()
        .flatten()
    }

    /// `removeLlmModel` in api.ts: stops the server if it runs this model,
    /// then deletes the file and any partial download. Removing a model that
    /// is not there succeeds. Waits for a running install first.
    pub async fn remove_llm_model(&self, id: &str) -> Result<()> {
        let model = llm_model(id).ok_or_else(|| EngineError::UnknownLlmModel(id.to_string()))?;
        let _guard = self.setup_lock.lock().await;
        if self.llm.running_model().await.map(|m| m.id) == Some(model.id) {
            self.unload_llm(UnloadReason::Removed).await;
        }
        let path = model.path_in(&self.models_root());
        let mut part = path.clone().into_os_string();
        part.push(".part");
        for p in [path, PathBuf::from(part)] {
            match tokio::fs::remove_file(&p).await {
                Ok(()) => log::info!("removed {}", p.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(p, e)),
            }
        }
        Ok(())
    }

    /// `selectLlmModel` in api.ts: the model the next session loads. A
    /// server running another model is stopped (after the requests in
    /// flight). Refuses an unknown or uninstalled model. Not persisted here.
    pub async fn select_llm_model(&self, id: &str) -> Result<&'static LlmModel> {
        let model = llm_model(id).ok_or_else(|| EngineError::UnknownLlmModel(id.to_string()))?;
        let root = self.models_root();
        let installed = tokio::task::spawn_blocking(move || model.installed_in(&root))
            .await
            .unwrap_or(false);
        if self.check_install && !installed {
            return Err(EngineError::LlmModelNotInstalled(model.name));
        }
        self.set_selected(model);
        if self
            .llm
            .running_model()
            .await
            .is_some_and(|m| m.id != model.id)
        {
            self.unload_llm(UnloadReason::ModelChanged).await;
        }
        Ok(model)
    }

    /// Stops the language model (after the requests in flight); it reloads
    /// on the next session.
    pub async fn unload_llm(&self, reason: UnloadReason) {
        let mut w = self.residency.write().await;
        w.llm = false;
        self.sync_residency(&w);
        if let Some(m) = self.llm.shutdown().await {
            log::info!("language model {} unloaded ({reason:?})", m.id);
            self.notify(ResidencyEvent::LlmUnloaded {
                model: m.id.into(),
                reason,
            });
        }
    }

    /// The right to use the language model for one request (see
    /// [`LlmSession`]): stops OmniVoice first if it is the voice model in
    /// memory (after its request in flight), starts `llama-server` with the
    /// selected model if needed, and emits the matching [`ResidencyEvent`]s.
    /// ZONOS3-Mini and the speech-to-text model stay loaded.
    /// `LlmRuntimeMissing`, `LlmModelNotInstalled`, `LlmStart`.
    pub async fn llm_session(&self) -> Result<LlmSession> {
        let model = self.active_llm_model();
        let gguf = model.path_in(&self.models_root());
        if self.check_install {
            let (rt, g) = (self.llama_runtime.clone(), gguf.clone());
            let (rt_ok, model_ok) = tokio::task::spawn_blocking(move || {
                (
                    rt.is_installed(),
                    std::fs::metadata(&g).is_ok_and(|m| m.len() == model.file.size),
                )
            })
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?;
            if !rt_ok {
                return Err(EngineError::LlmRuntimeMissing);
            }
            if !model_ok {
                return Err(EngineError::LlmModelNotInstalled(model.name));
            }
        }
        let running = self.llm.running_model().await.map(|m| m.id) == Some(model.id);
        // Before anything is unloaded for it: a refused load leaves OmniVoice
        // where it was.
        let memory_warning = if running {
            None
        } else {
            self.check_llm_memory(model).await?
        };
        let residency = self.llm_residency().await;
        let in_flight = self.llm.begin_request();
        if !running {
            self.notify(ResidencyEvent::LlmLoading {
                model: model.id.into(),
            });
        }
        match self.llm.start(model, &gguf).await {
            Ok(endpoint) => {
                if let Some(secs) = endpoint.load_secs {
                    self.notify(ResidencyEvent::LlmReady {
                        model: model.id.into(),
                        load_secs: secs,
                    });
                }
                Ok(LlmSession {
                    endpoint,
                    model,
                    memory_warning,
                    _residency: Some(residency),
                    _in_flight: in_flight,
                })
            }
            Err(e) => {
                self.notify(ResidencyEvent::LlmLoadFailed {
                    model: model.id.into(),
                    error: e.to_string(),
                });
                Err(e)
            }
        }
    }

    /// Memory available after unloading the processes a new LLM would replace.
    pub async fn available_for_llm(&self) -> Result<Option<u64>> {
        use crate::llm::memory::resident_bytes;
        let mut freed_pids = Vec::new();
        // The heavy voice models (OmniVoice, a heavy manifest model) are
        // unloaded before the model loads.
        if let Some(pid) = self.tts.pid().await {
            freed_pids.push(pid);
        }
        for p in self.python_all().iter().filter(|p| p.heavy()) {
            if let Some(pid) = p.pid().await {
                freed_pids.push(pid);
            }
        }
        if let Some(pid) = self.llm.pid().await {
            freed_pids.push(pid);
        }
        let probe = self.memory_probe.clone();
        tokio::task::spawn_blocking(move || {
            probe().map(|a| {
                a + freed_pids
                    .iter()
                    .filter_map(|&p| resident_bytes(p))
                    .sum::<u64>()
            })
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))
    }

    /// Whether `model` fits in memory now (see `llm/memory.rs`), counting
    /// what loading it frees: OmniVoice, and a language model of another id.
    /// `Err(LlmInsufficientMemory)` when it clearly does not; the shortfall
    /// when it is tight; `None` when it fits or nothing can be read.
    async fn check_llm_memory(
        &self,
        model: &'static LlmModel,
    ) -> Result<Option<crate::llm::MemoryShortfall>> {
        use crate::llm::memory::{MemoryFit, judge};
        let available = self.available_for_llm().await?;
        let shortfall = |available| crate::llm::MemoryShortfall {
            model: model.id.to_string(),
            needed_bytes: model.approx_memory_bytes,
            available_bytes: available,
        };
        match (judge(model.approx_memory_bytes, available), available) {
            (MemoryFit::DoesNotFit, Some(a)) => {
                let s = shortfall(a);
                log::warn!("not loading {}: {}", model.id, s.describe());
                Err(EngineError::LlmInsufficientMemory(s))
            }
            (MemoryFit::Tight, Some(a)) => {
                let s = shortfall(a);
                log::warn!("loading {} with little memory: {}", model.id, s.describe());
                Ok(Some(s))
            }
            _ => Ok(None),
        }
    }

    /// Tests: the available memory the next loads will see.
    #[doc(hidden)]
    pub fn set_memory_probe(&mut self, probe: crate::llm::MemoryProbe) {
        self.memory_probe = probe;
    }

    async fn llm_residency(&self) -> tokio::sync::OwnedRwLockReadGuard<Residency> {
        let fits = |r: &Residency| r.llm && !r.all_tts().any(ModelId::heavy);
        {
            let r = self.residency.clone().read_owned().await;
            if fits(&r) {
                return r;
            }
        }
        let mut w = self.residency.clone().write_owned().await;
        let heavies: Vec<ModelId> = w.all_tts().filter(|m| m.heavy()).collect();
        for heavy in heavies {
            let was_running = match self.python_tts(heavy) {
                Some(p) => p.pid().await.is_some(),
                None => self.tts.pid().await.is_some(),
            };
            match self.python_tts(heavy) {
                Some(p) => p.shutdown().await,
                None => self.tts.shutdown().await,
            }
            w.remove_tts(heavy);
            if was_running {
                log::info!("{heavy} unloaded for the language model");
                self.notify(ResidencyEvent::TtsUnloaded {
                    model: heavy,
                    reason: "llm".into(),
                });
            }
        }
        w.llm = true;
        self.sync_residency(&w);
        w.downgrade()
    }

    /// Tests: run manifest model `model` through `program args` (the real
    /// `host.py` with a fake adapter), and skip installation checks.
    #[doc(hidden)]
    pub fn use_test_tts_program(&mut self, model: ModelId, program: PathBuf, args: Vec<OsString>) {
        let parts = PythonTtsParts {
            root: self.root.clone(),
            uv_path: None,
            device: DevicePreference::Auto,
            log: Arc::new(|_| {}),
            registry: Some(self.children.clone()),
            env: Vec::new(),
        };
        if let Some(m) = model.manifest()
            && let Some(p) = PythonTts::with_program(m, &parts, program, args)
            && let Some(slot) = self
                .python_tts
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .iter_mut()
                .find(|s| s.manifest().id == m.id)
        {
            *slot = Arc::new(p);
        }
        self.check_install = false;
    }

    /// Tests and examples: run `program` (e.g. `tests/fake_llama_server.py`)
    /// instead of the installed `llama-server`, and skip the runtime and
    /// model file checks, and the memory check (`set_memory_probe` brings
    /// it back with injected readings).
    #[doc(hidden)]
    pub fn use_test_llm_program(&mut self, program: PathBuf) {
        let mut cfg = LlmServerConfig::new(&self.llama_runtime);
        cfg.program = program;
        cfg.env.clear();
        cfg.start_timeout = Duration::from_secs(20);
        cfg.log = Arc::new(|_| {});
        // Windows: a fake runs under a batch file whose Python is its child;
        // tracking gives the pair a job, so both die with the server.
        if cfg!(windows) {
            cfg.registry = Some(self.children.clone());
        }
        self.llm = Arc::new(LlmServer::new(cfg));
        attach_idle_listener(&self.llm, &self.listener, &self.residency_live);
        self.check_install = false;
        self.memory_probe = Arc::new(|| None);
    }

    // ------------------------------------------------------------ voices

    /// All voices, newest first. Broken or unknown folders are skipped.
    pub async fn list_voices(&self) -> Vec<VoiceMeta> {
        self.voices.list().await
    }

    pub async fn voice(&self, id: &str) -> Option<VoiceMeta> {
        self.voices.get(id).await
    }

    /// Clones a new voice with `model` from a reference WAV (any rate,
    /// mono or not). For a model that needs a transcript, `ref_text` is what
    /// is said (in the app: checked by the user), stored as
    /// [`RefTextSource::Confirmed`]; `None` or blank is `TranscriptRequired`.
    /// For a model that does not, `ref_text` is ignored and the voice is
    /// stored with an empty transcript and [`RefTextSource::None`].
    ///
    /// Checked before any work: the name (`InvalidVoiceName`), the language
    /// (`LanguageUnsupported`), the transcript, ZONOS3-Mini installed
    /// (`ModelNotInstalled`; OmniVoice's sidecar reports `PythonEnvMissing`
    /// or `ModelMissing` when it starts). Stops the other model first.
    pub async fn clone_voice(
        &self,
        name: &str,
        language: &str,
        model: ModelId,
        ref_wav: &Path,
        ref_text: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        self.clone_voice_with(
            CloneTarget::New {
                name,
                language,
                model,
            },
            ref_wav,
            RefText::Given(ref_text),
            Provenance::default(),
            progress,
        )
        .await
    }

    /// `createVoice` in api.ts, script mode: for a model that needs a
    /// transcript, transcribes the reference with Whisper (`samples_16k`:
    /// the same recording, 16 kHz mono) and falls back to `script_text` when
    /// transcription fails or comes back empty. For a model that does not,
    /// Whisper is skipped and this is `clone_voice(.., None, ..)`.
    #[allow(clippy::too_many_arguments)]
    pub async fn clone_voice_from_recording(
        &self,
        name: &str,
        language: &str,
        model: ModelId,
        ref_wav: &Path,
        samples_16k: Vec<f32>,
        script_text: &str,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        self.clone_voice_with(
            CloneTarget::New {
                name,
                language,
                model,
            },
            ref_wav,
            RefText::Recording {
                samples_16k,
                script: script_text,
            },
            Provenance::default(),
            progress,
        )
        .await
    }

    /// Clones a voice from a reference WAV, either a new one or an existing
    /// one in place (`CloneTarget`), and stores `provenance` with it: the
    /// source, checked with [`ReferenceSource::checked`] (`None` for a
    /// recorded reference), and how the reference was cleaned (`None` when
    /// the original audio was used).
    ///
    /// `CloneTarget::New` behaves as [`Engine::clone_voice`] and
    /// [`Engine::clone_voice_from_recording`] describe.
    ///
    /// `CloneTarget::Existing(id)` re-clones voice `id` with its own model
    /// and language, keeping its id, name and creation time, so everything
    /// that refers to it (settings, generated audio) still does. Refused
    /// before any work if the voice does not exist (`VoiceNotFound`) or its
    /// model is not installed (`ModelNotInstalled`, for both models). The new
    /// profile is built aside and swapped in only on success: a failure
    /// leaves the voice exactly as it was. Generation reads the profile from
    /// disk at every request (the OmniVoice sidecar caches it by file
    /// identity, which the swap changes), so the next one uses the new one.
    pub async fn clone_voice_with(
        &self,
        target: CloneTarget<'_>,
        ref_wav: &Path,
        text: RefText<'_>,
        provenance: Provenance,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        let Provenance {
            source,
            cleaning,
            uncleaned,
            group,
        } = provenance;
        // Before any work; a designed source is refused here (only
        // `adopt_designed_voice` records one).
        let source = source.map(ReferenceSource::checked).transpose()?;
        self.clone_checked(
            target,
            ref_wav,
            CloneText::Public(text),
            source,
            Taken {
                cleaning,
                uncleaned,
                text_source: None,
                group,
            },
            progress,
        )
        .await
    }

    /// The audio kept with voice `id` (`original.wav`, and `cleaned.wav`
    /// when that was the version cloned), when it has one.
    pub async fn voice_original(&self, id: &str) -> Option<crate::voices::OriginalAudio> {
        self.voices.original(id).await
    }

    /// Deletes the recording kept with voice `id`, by the user's choice
    /// (not kept at clone time, or deleted later); the voice stays.
    pub async fn forget_original(&self, id: &str) -> Result<VoiceMeta> {
        let meta = self.voices.forget_original(id).await?;
        log::info!("voice {id}: its original recording deleted");
        Ok(meta)
    }

    /// Makes a **new** voice named `name` with `model` from the audio kept
    /// with voice `id` (the version that was cloned), in the old voice's
    /// language; the old voice is left as it is. Its source and cleaning go
    /// with it, and its kept audio is copied into the new voice. The
    /// transcript, for a model that needs one: `text` when given (checked by
    /// the user), else the one kept, else the speech-to-text model's
    /// (`TranscriptRequired` when it hears nothing). The usual pipeline
    /// follows (`clone_checked`: loudness, edges, conditions).
    ///
    /// The consent to clone a person's voice is the caller's to obtain,
    /// exactly as for a new recording. `NoOriginal` when the voice keeps no
    /// audio (made before it was kept, or nobody was recorded).
    pub async fn clone_from_original(
        &self,
        id: &str,
        name: &str,
        model: ModelId,
        text: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        self.clone_from_original_over(id, name, model, text, None, progress)
            .await
    }

    /// [`Self::clone_from_original`], the new voice taking the place of
    /// voice `replace` when given (same name and model: the user chose to
    /// overwrite it, see [`CloneTarget::Overwrite`]).
    pub async fn clone_from_original_over(
        &self,
        id: &str,
        name: &str,
        model: ModelId,
        text: Option<&str>,
        replace: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        let voice = self
            .voices
            .get(id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?;
        let kept = self
            .voices
            .original(id)
            .await
            .ok_or_else(|| EngineError::NoOriginal(id.to_string()))?;
        if matches!(
            voice.source,
            Some(
                ReferenceSource::Designed(_)
                    | ReferenceSource::Preset(_)
                    | ReferenceSource::Default(_)
            )
        ) {
            return Err(EngineError::NoOriginal(id.to_string()));
        }
        let name = normalize_voice_name(name)?;
        let text = text.map(str::trim).filter(|t| !t.is_empty());
        let given = text.map(String::from).or_else(|| {
            let t = kept.record.text.trim();
            (!t.is_empty()).then(|| t.to_string())
        });
        let used = kept.used().to_path_buf();
        let heard = match (&given, model.needs_transcript()) {
            (None, true) => {
                // Checked before the transcription: a model that cannot
                // make this voice is said first.
                if !model.clones() {
                    return Err(EngineError::CloningUnsupported(model));
                }
                self.check_model(model, &voice.language).await?;
                let wav = used.clone();
                let samples = blocking(move || -> Result<Vec<f32>> {
                    let mono = crate::zonos::audio::read_wav(&wav)?;
                    Ok(crate::zonos::audio::resample(&mono, 16_000)?.samples)
                })
                .await??;
                let t = self
                    .transcribe(samples, Some(voice.language.clone()))
                    .await?;
                let t = crate::usable_transcript(&t.text);
                if t.is_empty() {
                    return Err(EngineError::TranscriptRequired(model));
                }
                Some(t)
            }
            _ => None,
        };
        // The kept transcript keeps saying where it came from; one the
        // user gave now or heard now is new.
        let kept_source = match (&text, &heard) {
            (None, None) => kept.record.text_source.clone(),
            (None, Some(_)) => Some(RefTextSource::Whisper),
            _ => None,
        };
        let text = given.or(heard);
        let cleaned = kept.record.used == crate::voices::OriginalVersion::Cleaned;
        let target = match replace {
            Some(r) => CloneTarget::Overwrite {
                id: r,
                name: &name,
                language: &voice.language,
                model,
            },
            None => CloneTarget::New {
                name: &name,
                language: &voice.language,
                model,
            },
        };
        self.clone_checked(
            target,
            &used,
            CloneText::Public(RefText::Given(text.as_deref())),
            voice.source.clone(),
            Taken {
                cleaning: voice.cleaning.clone().filter(|_| cleaned),
                uncleaned: cleaned.then(|| kept.original.clone()),
                text_source: kept_source,
                group: Some(if kept.record.group.is_empty() {
                    voice.id.clone()
                } else {
                    kept.record.group.clone()
                }),
            },
            progress,
        )
        .await
    }

    /// `clone_voice_with` once its source is checked (or made by the
    /// engine itself).
    async fn clone_checked(
        &self,
        target: CloneTarget<'_>,
        ref_wav: &Path,
        text: CloneText<'_>,
        source: Option<ReferenceSource>,
        taken: Taken,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        let Taken {
            cleaning,
            uncleaned,
            text_source: offered_source,
            group,
        } = taken;
        let began = std::time::Instant::now();
        // A transcript given with the audio, kept with it even when this
        // model clones without one (another model may need it later).
        let offered = match &text {
            CloneText::Public(RefText::Given(Some(t))) if !t.trim().is_empty() => Some((
                t.trim().to_string(),
                offered_source.clone().unwrap_or(RefTextSource::Confirmed),
            )),
            _ => None,
        };
        // The audio as given, before the copies made below (loudness,
        // edges): kept with the voice when someone was recorded.
        let as_taken = ref_wav.to_path_buf();
        let keeps_original = !matches!(text, CloneText::Designed(_))
            && !matches!(
                source,
                Some(
                    ReferenceSource::Designed(_)
                        | ReferenceSource::Preset(_)
                        | ReferenceSource::Default(_)
                )
            );
        let (text, designed_text) = match text {
            CloneText::Public(t) => (t, None),
            CloneText::Designed(t) => (RefText::Given(None), Some(t)),
        };
        // `identity`: an overwrite's new name and language.
        let (name, language, model, existing, identity) = match target {
            CloneTarget::New {
                name,
                language,
                model,
            } => {
                let name = normalize_voice_name(name)?;
                self.check_name_free(&name, model).await?;
                (name, language.to_string(), model, None, None)
            }
            CloneTarget::Existing(id) => {
                let voice = self
                    .voices
                    .get(id)
                    .await
                    .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?;
                if self.check_install && !self.model_installed(voice.model).await {
                    return Err(EngineError::ModelNotInstalled(voice.model));
                }
                (
                    voice.name,
                    voice.language,
                    voice.model,
                    Some(voice.id),
                    None,
                )
            }
            CloneTarget::Overwrite {
                id,
                name,
                language,
                model,
            } => {
                let name = normalize_voice_name(name)?;
                let voice = self
                    .voices
                    .get(id)
                    .await
                    .ok_or_else(|| EngineError::VoiceNotFound(id.to_string()))?;
                // Only a voice the new one collides with is overwritten.
                if voice.model != model
                    || crate::voices::voice_name_key(&voice.name)
                        != crate::voices::voice_name_key(&name)
                {
                    return Err(EngineError::NotOverwritable(id.to_string()));
                }
                let identity = Some((name.clone(), language.to_string()));
                (name, language.to_string(), model, Some(voice.id), identity)
            }
        };
        let overwriting = identity.is_some();
        checked_language(&language)?;
        if !model.clones() {
            return Err(EngineError::CloningUnsupported(model));
        }
        if self.check_install && !self.clones_now(model).await {
            return Err(EngineError::CloningNotInstalled(model));
        }
        // The text, when it is known without Whisper.
        let given = if let Some(t) = designed_text {
            Some((t, RefTextSource::Designed))
        } else if model.needs_transcript() {
            match &text {
                RefText::Given(t) => match t.map(str::trim) {
                    Some(t) if !t.is_empty() => Some((
                        t.to_string(),
                        offered_source.clone().unwrap_or(RefTextSource::Confirmed),
                    )),
                    _ => return Err(EngineError::TranscriptRequired(model)),
                },
                RefText::Recording { .. } => None,
            }
        } else {
            Some((String::new(), RefTextSource::None))
        };
        self.check_model(model, &language).await?;
        // The reference at the common loudness (`loudness`), whatever its
        // origin: a copy, the original left as it is.
        let normalised = self.normalised_reference(ref_wav).await?;
        let (ref_wav, reference_level) = match &normalised {
            Some((p, level)) => (p.as_path(), Some(*level)),
            None => (ref_wav, None),
        };
        if reference_level.is_some_and(|l| l.weak) {
            log::info!("loudness: very faint reference, raised by the maximum");
        }
        // A model that continues from its reference: the reference ends
        // at a pause, with faded edges and a short silence after it
        // (`reference_edges`), so the speech it makes does not begin with
        // the end of a cut word.
        let edged = if model.continues_from_reference() {
            self.edged_reference(ref_wav).await
        } else {
            None
        };
        let ref_wav = match &edged {
            Some((p, _)) => p.as_path(),
            None => ref_wav,
        };
        let trimmed_16k = edged.as_ref().and_then(|(_, t)| t.clone());
        let conditions = if model.kind() == EngineKind::ZonosServer {
            self.measure_conditions(ref_wav, &language, &text, progress)
                .await
        } else {
            None
        };
        let (ref_text, ref_source) = match (given, text) {
            (Some(known), _) => known,
            (
                None,
                RefText::Recording {
                    samples_16k,
                    script,
                },
            ) => {
                self.reference_transcript(&language, samples_16k, script, progress)
                    .await
            }
            (None, RefText::Given(_)) => return Err(EngineError::TranscriptRequired(model)),
        };
        // The transcript of the whole audio as taken, kept with it.
        let (whole_text, whole_source) = match offered {
            Some(o) if ref_text.trim().is_empty() || ref_text.trim() == o.0 => o,
            _ => (ref_text.clone(), ref_source.clone()),
        };
        // The end was cut to a pause: the transcript must stop where the
        // audio now stops. The user's own words are kept, as many as the
        // speech-to-text model hears in what is left.
        let ref_text = match trimmed_16k {
            Some(samples) if !ref_text.trim().is_empty() => {
                match self.transcribe(samples, Some(language.clone())).await {
                    Ok(t) => {
                        let kept = crate::reference_edges::keep_words(&ref_text, &t.text);
                        log::info!(
                            "reference: ended at a pause; transcript {} -> {} words",
                            ref_text.split_whitespace().count(),
                            kept.split_whitespace().count()
                        );
                        kept
                    }
                    Err(e) => {
                        log::warn!("reference: the trimmed end could not be transcribed: {e}");
                        ref_text
                    }
                }
            }
            _ => ref_text,
        };
        let staging = self.voices.stage(existing.as_deref()).await?;
        let original = if keeps_original {
            keep_original(
                &staging.dir,
                &as_taken,
                cleaning.as_ref().and(uncleaned.as_deref()),
                &whole_text,
                &whole_source,
            )
            .await
            .map(|mut k| {
                // A re-clone in place stays in its group; an overwrite is
                // a new recording, so a group of its own.
                k.group = group
                    .clone()
                    .or_else(|| existing.clone().filter(|_| !overwriting))
                    .unwrap_or_else(|| {
                        if overwriting {
                            crate::voices::new_group_id()
                        } else {
                            staging.id.clone()
                        }
                    });
                k
            })
        } else {
            None
        };
        let task = self.tasks.start(
            crate::runtime_diag::TaskKind::Clone,
            Some(model.as_str().to_string()),
            Some("cloning"),
        );
        let on_progress = |p: VoiceProgress| {
            task.set_phase(voice_stage_name(p.stage));
            progress(p);
        };
        let built = self
            .build_profile(staging, model, ref_wav, &ref_text, &language, &on_progress)
            .await;
        if let Some((p, _)) = &normalised {
            let _ = tokio::fs::remove_file(p).await;
        }
        if let Some((p, _)) = &edged {
            let _ = tokio::fs::remove_file(p).await;
        }
        task.set_device(self.tts_device(model));
        task.finish(crate::runtime_diag::task_outcome_of(&built));
        let (staging, info) = built?;
        let engine = model.engine_tag().to_string();
        let clone_secs = Some((began.elapsed().as_secs_f64() * 100.0).round() / 100.0);
        if existing.is_some() {
            let meta = self
                .voices
                .replace_as(staging, identity, |m| {
                    m.ref_text = info.ref_text;
                    m.ref_text_source = ref_source;
                    m.engine = engine;
                    m.source = source;
                    m.cleaning = cleaning;
                    m.conditions = conditions;
                    m.reference_level = reference_level;
                    // A new profile: its output is measured again.
                    m.output_level = None;
                    m.original = original;
                    m.clone_secs = clone_secs;
                    m.original_dropped = false;
                })
                .await?;
            if overwriting {
                log::info!("voice {}: overwritten by a new voice of its name", meta.id);
            }
            self.record_clone(&meta).await;
            return Ok(meta);
        }
        let meta = VoiceMeta {
            id: staging.id.clone(),
            name,
            language,
            model,
            ref_text: info.ref_text,
            ref_text_source: ref_source,
            created_unix: now_unix(),
            engine,
            source,
            cleaning,
            conditions,
            tuning: None,
            reference_level,
            output_level: None,
            original,
            clone_secs,
            original_dropped: false,
        };
        self.voices.commit(staging, &meta).await?;
        self.record_clone(&meta).await;
        Ok(meta)
    }

    /// The durable timings (`stats`): what clones and generations took.
    pub fn timings(&self) -> Arc<crate::stats::TimingStore> {
        self.timings.clone()
    }

    async fn record_timing(&self, rec: crate::stats::TimingRecord) {
        let store = self.timings.clone();
        let _ = tokio::task::spawn_blocking(move || store.record(&rec)).await;
    }

    /// A voice made: its clone time, the model, the length cloned from.
    async fn record_clone(&self, meta: &VoiceMeta) {
        let Some(secs) = meta.clone_secs else {
            return;
        };
        self.record_timing(crate::stats::TimingRecord {
            kind: crate::stats::TimingKind::Clone,
            model: meta.model.as_str().to_string(),
            voice: meta.id.clone(),
            group: meta.original.as_ref().map(|k| {
                if k.group.is_empty() {
                    meta.id.clone()
                } else {
                    k.group.clone()
                }
            }),
            secs,
            infer_secs: None,
            audio_secs: meta.original.as_ref().map(|k| k.secs),
            chars: None,
            unix: now_unix(),
        })
        .await;
    }

    /// A copy of `ref_wav` prepared for a model that continues from it
    /// (`reference_edges::prepare_for_continuation`) under `cache/`, and,
    /// when its end was cut to a pause, the kept audio at 16 kHz (to
    /// transcribe again). `None`: not a WAV the decoder reads (used as is).
    async fn edged_reference(&self, ref_wav: &Path) -> Option<(PathBuf, Option<Vec<f32>>)> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let src = ref_wav.to_path_buf();
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let out = self
            .root
            .join("cache")
            .join(format!("reference-edged-{}-{n}.wav", std::process::id()));
        tokio::task::spawn_blocking(move || {
            let mono = crate::zonos::audio::read_wav(&src).ok()?;
            let p = crate::reference_edges::prepare_for_continuation(&mono.samples, mono.rate);
            if p.ends_mid_sound {
                log::info!("reference: ends mid-sound and no pause was found near its end");
            }
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir).ok()?;
            }
            write_wav_16(&out, &p.samples, mono.rate).ok()?;
            let trimmed = (p.trimmed_secs > 0.0)
                .then(|| {
                    let speech = crate::zonos::audio::Mono {
                        samples: p.samples,
                        rate: mono.rate,
                    };
                    crate::zonos::audio::resample(&speech, 16_000)
                        .ok()
                        .map(|m| m.samples)
                })
                .flatten();
            if p.trimmed_secs > 0.0 {
                log::info!(
                    "reference: ended at a pause, {:.2} s removed",
                    p.trimmed_secs
                );
            }
            Some((out, trimmed))
        })
        .await
        .ok()
        .flatten()
    }

    /// A copy of `ref_wav` at the common loudness under `cache/`, and what
    /// was measured and applied; `None` when nothing could be measured
    /// (the original is used as it is).
    async fn normalised_reference(
        &self,
        ref_wav: &Path,
    ) -> Result<Option<(PathBuf, crate::loudness::ReferenceLevel)>> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let src = ref_wav.to_path_buf();
        let dir = self.root.join("cache");
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let out = dir.join(format!("reference-{}-{n}.wav", std::process::id()));
        tokio::task::spawn_blocking(
            move || -> Result<Option<(PathBuf, crate::loudness::ReferenceLevel)>> {
                // Not a WAV the decoder reads: cloned as it is (the model
                // says what is wrong with it).
                let Ok((mut samples, rate)) = crate::edit::read_mono(&src) else {
                    return Ok(None);
                };
                let Some(level) = crate::loudness::normalise_reference(&mut samples, rate) else {
                    return Ok(None);
                };
                std::fs::create_dir_all(&dir).map_err(|e| EngineError::io(&dir, e))?;
                write_wav_16(&out, &samples, rate)?;
                Ok(Some((out, level)))
            },
        )
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?
    }

    // ------------------------------------------------------------ ready-made voices

    /// The previews of designed voices (`cache/designed/`).
    pub fn designs(&self) -> &DesignStore {
        &self.designs
    }

    /// Voice design (OmniVoice only, `design.rs`): a sample of about 8 s
    /// of the fixed sentence of `language`, in the voice `spec` describes,
    /// with `seed`. Cached by everything that decides the audio: the same
    /// arguments give the same preview (from the cache, or generated again
    /// identically on the same device). Goes through the residency rule
    /// like any OmniVoice request.
    pub async fn design_voice(
        &self,
        spec: VoiceSpec,
        seed: u32,
        language: &str,
        progress: ProgressFn<'_>,
    ) -> Result<DesignedPreview> {
        checked_language(language)?;
        let text = design_text(language).ok_or_else(|| EngineError::LanguageUnsupported {
            model: designer(),
            language: language.to_string(),
        })?;
        let revision = OMNIVOICE.revision;
        let id = preview_id(&spec, seed, language, text, revision);
        if let Some((p, _)) = self.designed_preview(&id).await {
            return Ok(p);
        }
        let _one = self.design_lock.lock().await;
        if let Some((p, _)) = self.designed_preview(&id).await {
            return Ok(p);
        }
        let folder = self
            .designs
            .folder(&id)
            .ok_or_else(|| EngineError::Internal("bad preview id".into()))?;
        tokio::fs::create_dir_all(&folder)
            .await
            .map_err(|e| EngineError::io(&folder, e))?;
        let req = DesignRequest {
            text: text.to_string(),
            language: language.to_string(),
            instruct: spec.instruct(),
            seed,
            output_wav: folder.join(PREVIEW_WAV),
        };
        let info = {
            let _model = self.use_model(designer()).await;
            self.tts.design(&req, progress).await
        };
        let done = match info {
            Ok(info) => {
                let p = DesignedPreview {
                    id: id.clone(),
                    spec,
                    seed,
                    language: language.to_string(),
                    text: text.to_string(),
                    model_revision: revision.to_string(),
                    duration_secs: info.duration_secs,
                    sample_rate: info.sample_rate,
                    created_unix: now_unix(),
                };
                let store = self.designs.clone();
                let rec = p.clone();
                blocking(move || store.commit(&rec)).await?.map(|_| p)
            }
            Err(e) => Err(e),
        };
        if done.is_err() {
            let _ = tokio::fs::remove_dir_all(&folder).await;
        }
        done
    }

    /// The preview `id` and its WAV, if the engine made it (see
    /// [`DesignStore::get`]).
    pub async fn designed_preview(&self, id: &str) -> Option<(DesignedPreview, PathBuf)> {
        let (store, id) = (self.designs.clone(), id.to_string());
        blocking(move || store.get(&id)).await.ok().flatten()
    }

    /// Makes the designed preview `preview_id` a voice named `name`: the
    /// preview is cloned like any reference (OmniVoice, its language, its
    /// sentence as the transcript), so the voice keeps sounding the same,
    /// and `voice.json` records its origin (`source.kind = designed`, the
    /// spec, the seed). Takes nothing but the id of a preview this engine
    /// generated: no path, no audio, so no recording of a real person can
    /// come in this way (`DesignedPreviewNotFound` otherwise), and no
    /// consent step is needed.
    pub async fn adopt_designed_voice(
        &self,
        preview_id: &str,
        name: &str,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        self.adopt_designed_voice_over(preview_id, name, None, progress)
            .await
    }

    /// [`Self::adopt_designed_voice`], the new voice taking the place of
    /// voice `replace` when given (same name and model, the user's choice:
    /// [`CloneTarget::Overwrite`]).
    pub async fn adopt_designed_voice_over(
        &self,
        preview_id: &str,
        name: &str,
        replace: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceMeta> {
        let (p, wav) = self
            .designed_preview(preview_id)
            .await
            .ok_or_else(|| EngineError::DesignedPreviewNotFound(preview_id.to_string()))?;
        let card = crate::design::GALLERY
            .iter()
            .find(|c| c.spec == p.spec && c.seed == p.seed)
            .map(|c| c.id.to_string());
        let source = ReferenceSource::Designed(DesignedSource {
            spec: p.spec,
            seed: p.seed,
            card,
            preview_id: p.id.clone(),
            model_revision: p.model_revision.clone(),
        });
        let target = match replace {
            Some(id) => CloneTarget::Overwrite {
                id,
                name,
                language: &p.language,
                model: designer(),
            },
            None => CloneTarget::New {
                name,
                language: &p.language,
                model: designer(),
            },
        };
        self.clone_checked(
            target,
            &wav,
            CloneText::Designed(p.text.clone()),
            Some(source),
            Taken::default(),
            progress,
        )
        .await
    }

    /// ZONOS3-Mini's prompt conditions for a reference (`zonos::conditions`).
    /// The speaking rate needs the words: the transcript the caller gave,
    /// else the active speech-to-text model's transcription of the reference
    /// (about a second; it is not stored). Never fails the clone: whatever
    /// cannot be measured or trusted stays unknown.
    async fn measure_conditions(
        &self,
        ref_wav: &Path,
        language: &str,
        text: &RefText<'_>,
        progress: ProgressFn<'_>,
    ) -> Option<ReferenceConditions> {
        let wav = ref_wav.to_path_buf();
        let read = blocking(move || -> Result<_> {
            let mono = crate::zonos::audio::read_wav(&wav)?;
            let signal = measure_signal(&mono.samples, mono.rate);
            let s16 = crate::zonos::audio::resample(&mono, WHISPER_SAMPLE_RATE)?;
            Ok((signal, s16.samples))
        })
        .await
        .and_then(|r| r);
        let (signal, samples_16k) = match read {
            Ok(v) => v,
            Err(e) => {
                log::warn!("could not measure the reference: {e}");
                return None;
            }
        };
        let transcript = match text {
            RefText::Given(Some(t)) if !t.trim().is_empty() => Some(t.to_string()),
            _ if signal.span.is_none() => None,
            _ => {
                progress(VoiceProgress {
                    stage: VoiceStage::Transcribing,
                    message: None,
                });
                match self
                    .transcribe(samples_16k, Some(language.to_string()))
                    .await
                {
                    Ok(t) => Some(t.text),
                    Err(e) => {
                        log::warn!("no transcript to measure the speaking rate: {e}");
                        None
                    }
                }
            }
        };
        let conditions = signal.with_transcript(transcript.as_deref());
        log::info!("reference conditions: {conditions:?}");
        (!conditions.is_empty()).then_some(conditions)
    }

    /// `addPresetVoice`: one of a model's preset voices becomes a voice of
    /// the user's (`source.kind = "preset"`). Nobody is cloned, so no
    /// consent is involved; nothing is loaded. `language` defaults to the
    /// preset's own and must be one the model speaks. `UnknownPreset`,
    /// `InvalidVoiceName`, `LanguageUnsupported`, `ModelNotInstalled`.
    pub async fn add_preset_voice(
        &self,
        model: ModelId,
        preset: &str,
        name: Option<&str>,
        language: Option<&str>,
    ) -> Result<VoiceMeta> {
        let m = model.entry().ok_or(EngineError::NotRemovable(model))?;
        let p = m
            .preset(preset)
            .ok_or_else(|| EngineError::UnknownPreset(model, preset.to_string()))?;
        let name = normalize_voice_name(name.unwrap_or(&p.name))?;
        // A model with one component per language: the preset belongs to
        // its language's component.
        let language = if m.split() {
            p.language.clone()
        } else {
            language.unwrap_or(&p.language).to_string()
        };
        checked_language(&language)?;
        self.check_name_free(&name, model).await?;
        self.check_model(model, &language).await?;
        let staging = self.voices.stage(None).await?;
        let profile = staging.profile_path(model);
        let ref_text = match self
            .write_preset_profile(model, p, &language, &profile)
            .await
        {
            Ok(t) => t,
            Err(e) => {
                self.voices.discard(staging).await;
                return Err(e);
            }
        };
        let meta = VoiceMeta {
            id: staging.id.clone(),
            name,
            language,
            model,
            ref_text_source: if ref_text.is_empty() {
                RefTextSource::None
            } else {
                RefTextSource::Confirmed
            },
            ref_text,
            created_unix: now_unix(),
            engine: model.engine_tag().to_string(),
            source: Some(ReferenceSource::Preset(crate::voices::PresetSource {
                model: model.as_str().to_string(),
                preset: p.id.clone(),
                preset_name: p.name.clone(),
            })),
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        };
        self.voices.commit(staging, &meta).await?;
        Ok(meta)
    }

    /// Right after `model` was installed: its ready-made voices for
    /// `language` made from the recordings shipped with the app
    /// ([`crate::tts_models::Manifest::reference_presets`]: a woman's and a
    /// man's), created as [`Engine::add_preset_voice`] creates them, so that
    /// a model that only clones speaks at once. Nothing is created when the
    /// model has no such preset for the language, or already has a voice
    /// in it that is not one of them (the user's own); a preset already
    /// adopted, or whose name the model's voices already use, is skipped,
    /// so nothing is overwritten. `progress` gets each voice's name before
    /// it is made. A failure is reported per preset and does not stop the
    /// other.
    pub async fn add_reference_voices(
        &self,
        model: ModelId,
        language: &str,
        progress: &(dyn Fn(&str) + Send + Sync),
    ) -> ReferenceVoices {
        let mut out = ReferenceVoices::default();
        let Some(m) = model.entry() else {
            return out;
        };
        let presets = m.reference_presets(language);
        if presets.is_empty() {
            return out;
        }
        let of_preset = |v: &VoiceMeta| -> Option<String> {
            match &v.source {
                Some(ReferenceSource::Preset(p)) if p.model == model.as_str() => {
                    Some(p.preset.clone())
                }
                _ => None,
            }
        };
        let voices: Vec<VoiceMeta> = self
            .voices
            .list()
            .await
            .into_iter()
            .filter(|v| v.model == model)
            .collect();
        let lang = &presets[0].language;
        let own = voices.iter().any(|v| {
            &v.language == lang
                && !of_preset(v).is_some_and(|id| presets.iter().any(|p| p.id == id))
        });
        if own {
            return out;
        }
        for p in presets {
            let adopted = voices
                .iter()
                .any(|v| of_preset(v).as_deref() == Some(p.id.as_str()));
            let named = self
                .name_conflicts(&p.name, &[model])
                .await
                .map_or(true, |c| !c.is_empty());
            if adopted || named {
                continue;
            }
            progress(&p.name);
            match self.add_preset_voice(model, &p.id, None, Some(lang)).await {
                Ok(v) => out.created.push(v),
                Err(e) => out.failed.push((p.id.clone(), e.to_string())),
            }
        }
        out
    }

    /// Writes the profile of a ready-made voice at `profile` and returns
    /// the transcript kept with it (empty when none): the name of a voice
    /// embedded in the model, or, for a preset made from a recording shipped
    /// with the app (`reference_voices`), that recording cloned by the
    /// model's own engine, as a recording of the user's would be. Nothing
    /// of the user's is recorded or cloned.
    async fn write_preset_profile(
        &self,
        model: ModelId,
        p: &crate::tts_models::Preset,
        language: &str,
        profile: &Path,
    ) -> Result<String> {
        if p.profile.is_some() {
            // A profile computed ahead: copied from the model's folder.
            let dir = self.models.dir(&CHATTERBOX).join(crate::voice_pack::DIR);
            let (p, dest) = (p.clone(), profile.to_path_buf());
            tokio::task::spawn_blocking(move || crate::voice_pack::copy_profile(&p, &dir, &dest))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
            return Ok(String::new());
        }
        let Some(key) = &p.reference else {
            let body = serde_json::to_vec(&serde_json::json!({ "preset": p.runtime_voice() }))
                .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(profile, &body).await?;
            return Ok(String::new());
        };
        let r = crate::reference_voices::get(key)
            .ok_or_else(|| EngineError::UnknownPreset(model, p.id.clone()))?;
        // The engine reads its reference from a file: the recording is
        // written beside the profile for the time of the clone.
        let ref_wav = profile.with_extension("reference.wav");
        crate::pyenv::write_atomic(&ref_wav, r.wav).await?;
        let ref_text = if model.needs_transcript() {
            r.text.clone()
        } else {
            String::new()
        };
        let req = CreateVoiceRequest {
            ref_wav: ref_wav.clone(),
            ref_text,
            language: language.to_string(),
            profile_path: profile.to_path_buf(),
        };
        let result = match self.check_tts_memory(model).await {
            Err(e) => Err(e),
            Ok(()) => {
                let _model = self.use_model(model).await;
                self.engine_for(model).create_voice(&req, &|_| {}).await
            }
        };
        let _ = tokio::fs::remove_file(&ref_wav).await;
        result.map(|info| info.ref_text)
    }

    /// A preview of a preset voice: a sentence in `language` (default the
    /// preset's) generated on first request and cached under
    /// `<root>/cache/presets/<model>/`. Returns the WAV's path.
    pub async fn preview_preset(
        &self,
        model: ModelId,
        preset: &str,
        language: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<PathBuf> {
        self.preset_line(model, preset, language, None, progress)
            .await
    }

    /// `line` said with a preset voice that is not a voice of the user's
    /// yet (a choice still open), cached as [`Self::preview_preset`]'s
    /// sample is, keyed by the line's hash. Returns the WAV's path.
    pub async fn say_with_preset(
        &self,
        model: ModelId,
        preset: &str,
        line: &str,
        progress: ProgressFn<'_>,
    ) -> Result<PathBuf> {
        self.preset_line(model, preset, None, Some(line), progress)
            .await
    }

    async fn preset_line(
        &self,
        model: ModelId,
        preset: &str,
        language: Option<&str>,
        line: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<PathBuf> {
        let m = model.entry().ok_or(EngineError::NotRemovable(model))?;
        let p = m
            .preset(preset)
            .ok_or_else(|| EngineError::UnknownPreset(model, preset.to_string()))?;
        let language = if m.split() {
            p.language.clone()
        } else {
            language.unwrap_or(&p.language).to_string()
        };
        checked_language(&language)?;
        self.check_model(model, &language).await?;
        let dir = self.root.join("cache").join("presets").join(&m.id);
        let wav = dir.join(match line {
            None => format!("{}-{language}.wav", p.id),
            Some(l) => format!("{}-{language}-{}.wav", p.id, line_tag(l)),
        });
        if tokio::fs::try_exists(&wav).await.unwrap_or(false) {
            return Ok(wav);
        }
        let profile = dir.join(format!("{}.{}", p.id, m.profile_file));
        self.write_preset_profile(model, p, &language, &profile)
            .await?;
        let req = GenerateRequest {
            text: line
                .unwrap_or_else(|| crate::tts_models::sample_text(&language))
                .to_string(),
            language: Some(language),
            profile_path: profile,
            output_wav: wav.clone(),
            options: GenerateOptions::default(),
            conditions: None,
            params: Default::default(),
        };
        self.check_tts_memory(model).await?;
        let _model = self.use_model(model).await;
        self.engine_for(model).generate(&req, progress).await?;
        Ok(wav)
    }

    /// One of the ZONOS3-Mini default voices shipped with the app
    /// (`default_voices.rs`) becomes a voice of the user's: its embedding
    /// copied as the profile, its measured conditions kept, `source.kind =
    /// "default"` with the credit. Nothing is recorded or cloned, so no
    /// consent is involved; nothing is loaded. Once: an existing voice made
    /// from it is returned. `name` defaults to the shipped neutral name.
    pub async fn add_default_voice(&self, id: &str, name: Option<&str>) -> Result<VoiceMeta> {
        let v = crate::default_voices::get(id)
            .ok_or_else(|| EngineError::UnknownPreset(zonos_model(), id.to_string()))?;
        if let Some(existing) = self
            .voices
            .list()
            .await
            .into_iter()
            .find(|m| matches!(&m.source, Some(ReferenceSource::Default(d)) if d.id == v.id))
        {
            return Ok(existing);
        }
        let model = zonos_model();
        let name = normalize_voice_name(name.unwrap_or(&v.name))?;
        self.check_model(model, &v.language).await?;
        let staging = self.voices.stage(None).await?;
        let profile = staging.profile_path(model);
        if let Err(e) = crate::pyenv::write_atomic(&profile, v.npy).await {
            self.voices.discard(staging).await;
            return Err(e);
        }
        let meta = VoiceMeta {
            id: staging.id.clone(),
            name,
            language: v.language.clone(),
            model,
            ref_text: String::new(),
            ref_text_source: RefTextSource::None,
            created_unix: now_unix(),
            engine: model.engine_tag().to_string(),
            source: Some(ReferenceSource::Default(v.reference_source())),
            cleaning: None,
            conditions: Some(v.conditions),
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        };
        self.voices.commit(staging, &meta).await?;
        Ok(meta)
    }

    /// A sample of a default voice: its language's greeting, generated
    /// through the normal ZONOS3-Mini path on first request and cached under
    /// `<root>/cache/default-voices/` (keyed by the embedding's hash).
    pub async fn preview_default_voice(
        &self,
        id: &str,
        progress: ProgressFn<'_>,
    ) -> Result<PathBuf> {
        self.default_voice_line(id, None, progress).await
    }

    /// `line` said with a default voice that is not a voice of the user's
    /// yet (a choice still open), cached beside its sample, keyed by the
    /// line's hash. Returns the WAV's path.
    pub async fn say_with_default_voice(
        &self,
        id: &str,
        line: &str,
        progress: ProgressFn<'_>,
    ) -> Result<PathBuf> {
        self.default_voice_line(id, Some(line), progress).await
    }

    async fn default_voice_line(
        &self,
        id: &str,
        line: Option<&str>,
        progress: ProgressFn<'_>,
    ) -> Result<PathBuf> {
        let v = crate::default_voices::get(id)
            .ok_or_else(|| EngineError::UnknownPreset(zonos_model(), id.to_string()))?;
        let model = zonos_model();
        self.check_model(model, &v.language).await?;
        let dir = self.root.join("cache").join("default-voices");
        let stem = format!("{}-{}", v.id, &v.sha256[..12]);
        let wav = dir.join(match line {
            None => format!("{stem}.wav"),
            Some(l) => format!("{stem}-{}.wav", line_tag(l)),
        });
        if tokio::fs::try_exists(&wav).await.unwrap_or(false) {
            return Ok(wav);
        }
        let profile = dir.join(format!("{stem}.npy"));
        crate::pyenv::write_atomic(&profile, v.npy).await?;
        let text = line.unwrap_or_else(|| crate::default_voices::greeting(&v.language));
        let req = GenerateRequest {
            text: text.to_string(),
            language: Some(v.language.clone()),
            profile_path: profile,
            output_wav: wav.clone(),
            options: GenerateOptions::default(),
            conditions: crate::tuning::zonos_conditions(Some(v.conditions), None),
            params: Default::default(),
        };
        self.check_tts_memory(model).await?;
        let _model = self.use_model(model).await;
        self.engine_for(model).generate(&req, progress).await?;
        Ok(wav)
    }

    /// Changes a voice's display name. `VoiceNotFound` if it does not
    /// exist, `VoiceNameTaken` if another voice has that name with its
    /// model (a rename never overwrites).
    pub async fn rename_voice(&self, id: &str, name: &str) -> Result<VoiceMeta> {
        self.voices.rename(id, name).await
    }

    /// Renames a whole name section (every voice of `ids`), all or nothing,
    /// as [`Self::rename_voice`].
    pub async fn rename_voices(&self, ids: &[&str], name: &str) -> Result<Vec<VoiceMeta>> {
        self.voices.rename_all(ids, name).await
    }

    /// The voices a new voice named `name` made with each of `models` would
    /// collide with (same name, same model), the one in the list first;
    /// empty when the name is free for them. `InvalidVoiceName` first.
    pub async fn name_conflicts(&self, name: &str, models: &[ModelId]) -> Result<Vec<VoiceMeta>> {
        let name = normalize_voice_name(name)?;
        let all = self.voices.list().await;
        Ok(crate::voices::name_conflicts(&all, &name, models, &[])
            .into_iter()
            .cloned()
            .collect())
    }

    /// `VoiceNameTaken` when a voice named `name` already exists with
    /// `model`: a new voice never silently doubles one.
    async fn check_name_free(&self, name: &str, model: ModelId) -> Result<()> {
        if self.name_conflicts(name, &[model]).await?.is_empty() {
            Ok(())
        } else {
            Err(EngineError::VoiceNameTaken {
                name: name.to_string(),
                model,
            })
        }
    }

    /// `updateVoiceTuning`: changes a voice's tuning (all or nothing); the
    /// next generation with it uses it.
    pub async fn set_voice_tuning(
        &self,
        id: &str,
        patch: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<VoiceMeta> {
        self.voices.set_tuning(id, patch).await
    }

    /// Deletes a voice; succeeds if it does not exist.
    pub async fn remove_voice(&self, id: &str) -> Result<()> {
        self.voices.delete(id).await
    }

    /// `generateSpeech` in api.ts: speaks `text` with voice `voice_id`, with
    /// the voice's model and in the voice's language, into `output_wav`
    /// (mono 16-bit at `GenerateInfo::sample_rate`: 24 kHz for OmniVoice,
    /// 44.1 kHz for ZONOS3-Mini). `GenerateInfo::model` says which model
    /// spoke. `options` apply to OmniVoice only. Stops the other model first.
    /// Errors: `VoiceNotFound`, `ModelNotInstalled`, the engine's errors.
    pub async fn generate_speech(
        &self,
        voice_id: &str,
        text: &str,
        output_wav: &Path,
        options: GenerateOptions,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        let began = std::time::Instant::now();
        let voice = self
            .voices
            .get(voice_id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(voice_id.to_string()))?;
        self.check_model(voice.model, &voice.language).await?;
        // The voice's tuning, mapped to the engine's own control (`tuning.rs`);
        // absent, the request is exactly as before.
        let mut options = options;
        let conditions = match voice.model.kind() {
            EngineKind::ZonosServer => {
                crate::tuning::zonos_conditions(voice.conditions, voice.tuning.as_ref())
            }
            EngineKind::OmnivoiceSidecar => {
                options.speed =
                    crate::tuning::omnivoice_speed(options.speed, voice.tuning.as_ref());
                voice.conditions
            }
            // No speed control and no prompt conditions.
            EngineKind::ChatterboxServer | EngineKind::AudiocppServer => {
                options.speed = None;
                None
            }
            EngineKind::PythonHost => {
                options.speed = if voice.model.manifest().is_some_and(|m| m.capabilities.speed) {
                    crate::tuning::omnivoice_speed(options.speed, voice.tuning.as_ref())
                } else {
                    None
                };
                None
            }
        };
        // The model's parameters (`model_params`): one value everywhere
        // it speaks; explicit options from a caller win.
        let declared = crate::model_params::declared(voice.model);
        let values = self.model_params(voice.model);
        let mut params = serde_json::Map::new();
        match voice.model.kind() {
            EngineKind::OmnivoiceSidecar if options.num_step.is_none() => {
                let (steps, guidance) = crate::model_params::omnivoice_request(&values);
                options.num_step = Some(steps);
                options.guidance_scale = options.guidance_scale.or(guidance);
            }
            // The declared parameters are the request's own fields.
            EngineKind::PythonHost | EngineKind::ChatterboxServer | EngineKind::AudiocppServer => {
                params = crate::model_params::adapter_args(&declared, &values);
            }
            _ => {}
        }
        let output_key = crate::model_params::output_key(&declared, &values);
        let req = GenerateRequest {
            text: text.to_string(),
            profile_path: self.voices.profile_path(voice_id, voice.model)?,
            language: Some(voice.language.clone()),
            output_wav: output_wav.to_path_buf(),
            options,
            conditions,
            params,
        };
        self.check_tts_memory(voice.model).await?;
        let task = self.tasks.start(
            crate::runtime_diag::TaskKind::Generation,
            Some(voice.model.as_str().to_string()),
            Some("generating"),
        );
        let on_progress = |p: VoiceProgress| {
            task.set_phase(voice_stage_name(p.stage));
            progress(p);
        };
        let _model = self.use_model(voice.model).await;
        let gen_result = self
            .engine_for(voice.model)
            .generate(&req, &on_progress)
            .await;
        task.set_device(self.tts_device(voice.model));
        if let Ok(info) = &gen_result {
            task.set_audio_secs(info.duration_secs);
        }
        task.finish(crate::runtime_diag::task_outcome_of(&gen_result));
        let mut info = gen_result?;
        info.model = voice.model;
        drop(_model);
        // Every voice at the same loudness (`loudness`).
        if let Err(e) = self.level_output(&voice, output_wav, &output_key).await {
            log::warn!("loudness: voice {}: {e}", voice.id);
        }
        // What it took, kept (`stats`): never the text, only its length.
        info.total_secs = Some((began.elapsed().as_secs_f64() * 100.0).round() / 100.0);
        self.record_timing(crate::stats::TimingRecord {
            kind: crate::stats::TimingKind::Generate,
            model: voice.model.as_str().to_string(),
            voice: voice.id.clone(),
            group: None,
            secs: info.total_secs.unwrap_or(info.elapsed_secs),
            infer_secs: Some(info.elapsed_secs),
            audio_secs: Some(info.duration_secs),
            chars: Some(text.chars().count().min(u32::MAX as usize) as u32),
            unix: now_unix(),
        })
        .await;
        Ok(info)
    }

    /// The user's values for `model`'s parameters, defaults filled.
    pub fn model_params(&self, model: ModelId) -> crate::model_params::Values {
        let declared = crate::model_params::declared(model);
        let stored = self
            .model_values
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(model.as_str())
            .cloned();
        crate::model_params::resolve(&declared, stored.as_ref())
    }

    /// For a model split by language or variant: what is installed, what
    /// the next install takes (with `extra` languages) and what it would
    /// download (the files not there yet, plus the environment when it is
    /// missing). `None` for any other model.
    pub async fn install_plan(&self, model: ModelId, extra: &[String]) -> Option<InstallPlan> {
        let py = self.python_tts(model).filter(|p| p.manifest().split())?;
        let m = py.manifest();
        let p2 = py.clone();
        let installed = tokio::task::spawn_blocking(move || p2.installed())
            .await
            .ok()
            .flatten();
        let next = self.planned_selection(m, installed.as_ref(), extra);
        let have: Vec<&str> = installed
            .as_ref()
            .map(|s| m.files_for(s).map(|f| f.path.as_str()).collect())
            .unwrap_or_default();
        let bytes = m
            .files_for(&next)
            .filter(|f| !have.contains(&f.path.as_str()))
            .map(|f| f.size)
            .sum::<u64>()
            + if installed.is_some() {
                0
            } else {
                m.environment_bytes()
            };
        // The same with the cloning parts, token or not: what "install
        // cloning" downloads.
        let mut with = next.clone();
        with.cloning = m.capabilities.clones;
        let cloning_bytes = m
            .files_for(&with)
            .filter(|f| !have.contains(&f.path.as_str()))
            .map(|f| f.size)
            .sum::<u64>()
            + if installed.is_some() {
                0
            } else {
                m.environment_bytes()
            };
        Some(InstallPlan {
            installed,
            next,
            bytes,
            cloning_bytes,
        })
    }

    /// What an install of a model split by language takes (the assistant's
    /// and the interface's languages, the voices' languages), and the
    /// user's Hugging Face token for gated files. Set by the app at launch
    /// and on every change.
    pub fn set_install_preferences(&self, languages: Vec<String>, hf_token: Option<String>) {
        let mut p = self
            .install_prefs
            .write()
            .unwrap_or_else(|e| e.into_inner());
        p.languages = languages;
        let token = hf_token.filter(|t| !t.trim().is_empty());
        if token != p.hf_token {
            // Another token: earlier refusals say nothing about it.
            self.gate_refusals
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
        }
        p.hf_token = token;
    }

    /// Adds a language to what installs take for this run (the first-run
    /// wizard's language, which the settings may not name).
    pub fn add_install_language(&self, language: &str) {
        let code = language.split(['-', '_']).next().unwrap_or("").to_string();
        let mut p = self
            .install_prefs
            .write()
            .unwrap_or_else(|e| e.into_inner());
        if !code.is_empty() && !p.languages.contains(&code) {
            p.languages.push(code);
        }
    }

    /// Whether `model` can clone now, and if not what is missing: from what
    /// its entry declares (a cloning capability, gated cloning parts) and
    /// what is installed (`plan`: [`Engine::install_plan`], for a model
    /// split into components).
    pub fn clone_state(
        &self,
        model: ModelId,
        installed: bool,
        plan: Option<&InstallPlan>,
    ) -> crate::registry::CloneState {
        let m = model.manifest();
        let gate = m.and_then(|m| m.gate.as_ref());
        crate::registry::CloneState::of(crate::registry::CloneFacts {
            declared: model.clones(),
            installed,
            cloning_installed: match plan {
                Some(p) => p.installed.as_ref().is_some_and(|s| s.cloning),
                None => installed,
            },
            gated: m.is_some_and(|m| m.cloning_gated()),
            token: self.hf_token_set(),
            refused: self.gate_refused(model),
            bytes: match plan {
                Some(p) => p.cloning_bytes,
                None => crate::registry::ModelInfo::new(model, installed).install_bytes,
            },
            page: gate.map(|g| g.url.clone()).unwrap_or_default(),
        })
    }

    /// The Hub refused the token for `model`'s gated files at its last
    /// install (terms not accepted, or a token it does not take); forgotten
    /// when the token changes or an install succeeds.
    pub fn gate_refused(&self, model: ModelId) -> bool {
        self.gate_refusals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(model.as_str())
    }

    fn note_install_outcome(&self, model: ModelId, r: &Result<()>) {
        let mut g = self.gate_refusals.lock().unwrap_or_else(|e| e.into_inner());
        match r {
            Err(EngineError::HfAccess {
                reason:
                    crate::error::HfAccessReason::TermsNotAccepted
                    | crate::error::HfAccessReason::TokenInvalid,
                ..
            }) => {
                g.insert(model.as_str().to_string());
            }
            Ok(()) => {
                g.remove(model.as_str());
            }
            _ => {}
        }
    }

    /// Whether a Hugging Face token is set (never the token itself).
    pub fn hf_token_set(&self) -> bool {
        self.install_prefs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .hf_token
            .is_some()
    }

    /// What an install of `m` takes now: what is installed, plus the
    /// preferred languages and `extra`, among the languages it has files
    /// for; the cloning parts when they are installed already or can be
    /// fetched (not gated, or a token is set).
    pub fn planned_selection(
        &self,
        m: &crate::tts_models::Manifest,
        installed: Option<&crate::tts_models::Selection>,
        extra: &[String],
    ) -> crate::tts_models::Selection {
        let prefs = self
            .install_prefs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        plan_selection(
            m,
            installed,
            &prefs.languages,
            extra,
            prefs.hf_token.is_some(),
        )
    }

    /// The app's stored values for every model (from its settings).
    pub fn set_model_values(
        &self,
        values: std::collections::HashMap<String, crate::model_params::Values>,
    ) {
        *self.model_values.write().unwrap_or_else(|e| e.into_inner()) = values;
    }

    /// The voice's output gain on a generated file: its measured level when
    /// calibrated for these parameters, else the provisional one while it
    /// is measured (from the sentence after), plus the voice's volume
    /// tuning. Writes the file again only when a gain applies.
    async fn level_output(&self, voice: &VoiceMeta, wav: &Path, key: &str) -> Result<()> {
        let path = wav.to_path_buf();
        let (mut samples, rate) =
            tokio::task::spawn_blocking(move || crate::edit::read_mono(&path))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
        let calibrated = voice
            .output_level
            .as_ref()
            .filter(|l| l.params == key)
            .map(|l| l.gain_db);
        let mut store = None;
        let gain = match calibrated {
            Some(g) => Some(g),
            None => {
                let mut cals = self.calibrations.lock().unwrap_or_else(|e| e.into_inner());
                let cal = cals.entry(voice.id.clone()).or_default();
                let before = cal.provisional;
                match cal.offer(&samples, rate, key, crate::voices::now_unix()) {
                    crate::loudness::Calibrated::Final(level) => {
                        log::info!(
                            "loudness: voice {} measured {:.1} LUFS over {:.0} s, gain {:+.1} dB",
                            voice.id,
                            level.measured_lufs,
                            level.seconds,
                            level.gain_db
                        );
                        store = Some(level);
                        cals.remove(&voice.id);
                    }
                    crate::loudness::Calibrated::Provisional(g) if before.is_none() => {
                        log::info!("loudness: voice {} provisional gain {g:+.1} dB", voice.id);
                    }
                    _ => {}
                }
                // This sentence keeps the gain known before it.
                before
            }
        };
        if let Some(level) = store {
            self.voices.set_output_level(&voice.id, Some(level)).await?;
        }
        let total =
            gain.unwrap_or(0.0) + crate::tuning::VoiceTuning::volume_db(voice.tuning.as_ref());
        if total.abs() < 0.05 {
            return Ok(());
        }
        let path = wav.to_path_buf();
        tokio::task::spawn_blocking(move || -> Result<()> {
            crate::loudness::apply_gain(&mut samples, rate, total);
            write_wav_16(&path, &samples, rate)
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?
    }

    async fn reference_transcript(
        &self,
        language: &str,
        samples_16k: Vec<f32>,
        script_text: &str,
        progress: ProgressFn<'_>,
    ) -> (String, RefTextSource) {
        progress(VoiceProgress {
            stage: VoiceStage::Transcribing,
            message: None,
        });
        let whisper = self
            .transcribe(samples_16k, Some(language.to_string()))
            .await
            .map(|t| t.text);
        script_mode_transcript(whisper, script_text)
    }

    /// Runs `model`'s engine into `staging`; on failure the staging folder
    /// is removed and nothing else changed.
    async fn build_profile(
        &self,
        staging: Staging,
        model: ModelId,
        ref_wav: &Path,
        ref_text: &str,
        language: &str,
        progress: ProgressFn<'_>,
    ) -> Result<(Staging, VoiceInfo)> {
        let req = CreateVoiceRequest {
            ref_wav: ref_wav.to_path_buf(),
            ref_text: ref_text.trim().to_string(),
            language: language.to_string(),
            profile_path: staging.profile_path(model),
        };
        let result = match self.check_tts_memory(model).await {
            Err(e) => Err(e),
            Ok(()) => {
                let _model = self.use_model(model).await;
                self.engine_for(model).create_voice(&req, progress).await
            }
        };
        match result {
            Ok(info) => Ok((staging, info)),
            Err(e) => {
                self.voices.discard(staging).await;
                Err(e)
            }
        }
    }

    // ------------------------------------------------------------ legacy
    // Language-keyed voices (`voices/<language>/`, id = language). Kept while
    // the Tauri layer moves to the id-based methods above; to be removed.

    /// Legacy: clones into `voices/<language>/`, replacing it. Use `clone_voice`.
    pub async fn create_voice(
        &self,
        language: &str,
        ref_wav: &Path,
        ref_text: &str,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        self.legacy_create(
            language,
            ref_wav,
            ref_text,
            RefTextSource::Confirmed,
            progress,
        )
        .await
    }

    /// Legacy: like `clone_voice_from_recording`, into `voices/<language>/`.
    pub async fn create_voice_from_recording(
        &self,
        language: &str,
        ref_wav: &Path,
        samples_16k: Vec<f32>,
        script_text: &str,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        checked_language(language)?;
        let (text, source) = self
            .reference_transcript(language, samples_16k, script_text, progress)
            .await;
        self.legacy_create(language, ref_wav, &text, source, progress)
            .await
    }

    async fn legacy_create(
        &self,
        language: &str,
        ref_wav: &Path,
        ref_text: &str,
        source: RefTextSource,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        checked_language(language)?;
        let staging = self.voices.stage(Some(language)).await?;
        // Legacy voices are OmniVoice voices (the id's default).
        let model = ModelId::default();
        let (staging, info) = self
            .build_profile(staging, model, ref_wav, ref_text, language, progress)
            .await?;
        let meta = VoiceMeta {
            id: staging.id.clone(),
            name: language.to_string(),
            language: language.to_string(),
            model,
            ref_text: info.ref_text.clone(),
            ref_text_source: source,
            created_unix: now_unix(),
            engine: model.engine_tag().into(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        };
        self.voices.commit(staging, &meta).await?;
        Ok(info)
    }

    /// Legacy: metadata of `voices/<language>/`. Use `voice(id)`.
    pub async fn voice_meta(&self, language: &str) -> Option<VoiceMeta> {
        self.voices.get(language).await
    }

    /// Legacy: removes `voices/<language>/`. Use `remove_voice(id)`.
    pub async fn delete_voice(&self, language: &str) -> Result<()> {
        checked_language(language)?;
        self.voices.delete(language).await
    }

    /// Legacy: speaks with the voice in `voices/<language>/`. Use
    /// `generate_speech(voice_id, ..)`.
    pub async fn generate(
        &self,
        language: &str,
        text: &str,
        output_wav: &Path,
        options: GenerateOptions,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        let profile = self.voice_profile_path(language)?;
        if !tokio::fs::try_exists(&profile).await.unwrap_or(false) {
            return Err(EngineError::VoiceMissing(language.to_string()));
        }
        let req = GenerateRequest {
            text: text.to_string(),
            language: Some(language.to_string()),
            profile_path: profile,
            output_wav: output_wav.to_path_buf(),
            options,
            conditions: None,
            params: Default::default(),
        };
        let _model = self.use_model(ModelId::default()).await;
        self.tts.generate(&req, progress).await
    }

    // ------------------------------------------------------------ engines

    /// Loads `model` ahead of its first request (e.g. when the studio opens
    /// on a voice), stopping the other model first. For OmniVoice,
    /// [`Engine::load_info`] then tells the device and timings.
    /// `ModelNotInstalled` for a ZONOS3-Mini that is not installed.
    pub async fn preload_tts(&self, model: ModelId, progress: ProgressFn<'_>) -> Result<()> {
        if self.check_install
            && model.kind() != EngineKind::OmnivoiceSidecar
            && !self.model_installed(model).await
        {
            return Err(EngineError::ModelNotInstalled(model));
        }
        self.check_tts_memory(model).await?;
        let _model = self.use_model(model).await;
        self.engine_for(model).preload(progress).await
    }

    /// Preloads the model of voice `voice_id` and returns it.
    pub async fn preload_voice(&self, voice_id: &str, progress: ProgressFn<'_>) -> Result<ModelId> {
        let voice = self
            .voices
            .get(voice_id)
            .await
            .ok_or_else(|| EngineError::VoiceNotFound(voice_id.to_string()))?;
        self.preload_tts(voice.model, progress).await?;
        Ok(voice.model)
    }

    /// Transcribes 16 kHz mono samples with the active speech-to-text model
    /// on a blocking thread, loading it first if needed; the result carries
    /// the timings, which are also logged.
    pub async fn transcribe(
        &self,
        samples_16k: Vec<f32>,
        language: Option<String>,
    ) -> Result<Transcription> {
        let stt = self.stt.clone();
        tokio::task::spawn_blocking(move || stt.transcribe(&samples_16k, language.as_deref()))
            .await
            .map_err(|e| EngineError::Internal(format!("transcription task: {e}")))?
    }

    /// Loads the active speech-to-text model now, on a blocking thread, so
    /// that the first utterance does not wait for it. The load time when it
    /// loaded one; `None` when it was in memory already.
    pub async fn preload_stt(&self) -> Result<Option<f64>> {
        let stt = self.stt.clone();
        tokio::task::spawn_blocking(move || stt.load())
            .await
            .map_err(|e| EngineError::Internal(format!("speech-to-text load task: {e}")))?
    }

    /// Frees the speech-to-text model (it reloads on the next transcription).
    pub async fn unload_stt(&self) {
        let stt = self.stt.clone();
        let _ = tokio::task::spawn_blocking(move || stt.unload()).await;
    }

    /// Call on app exit: stops the sidecar cleanly, kills the ZONOS3-Mini
    /// server and frees the speech-to-text model.
    /// ggml's Metal backend (transcribe.cpp's, as whisper.cpp's did) aborts
    /// the process at exit (`GGML_ASSERT([rsets->data count] == 0)`, checked
    /// on 2026-11-20 with both families) if a model is still loaded,
    /// so this must run before the process ends. Dropping the engine also
    /// kills the sidecar, but without waiting.
    pub async fn shutdown(&self) {
        let t = Instant::now();
        let mut parts: Vec<(&str, f64)> = Vec::new();
        let mut lap = |name: &'static str, since: &mut Instant| {
            parts.push((name, since.elapsed().as_secs_f64()));
            *since = Instant::now();
        };
        let mut since = Instant::now();
        self.tts.shutdown().await;
        lap(EngineKind::OmnivoiceSidecar.as_str(), &mut since);
        self.zonos.shutdown().await;
        lap(EngineKind::ZonosServer.as_str(), &mut since);
        self.chatterbox.shutdown().await;
        lap(EngineKind::ChatterboxServer.as_str(), &mut since);
        for s in &self.audiocpp {
            s.server.shutdown().await;
        }
        lap(EngineKind::AudiocppServer.as_str(), &mut since);
        for p in &self.python_all() {
            p.shutdown().await;
        }
        lap("python models", &mut since);
        if let Some(m) = self.llm.shutdown().await {
            self.notify(ResidencyEvent::LlmUnloaded {
                model: m.id.into(),
                reason: UnloadReason::Shutdown,
            });
        }
        lap("language model", &mut since);
        *self.residency.write().await = Residency::default();
        self.sync_residency(&Residency::default());
        if let Ok(mut g) = self.residency_live.lock() {
            g.separator = None;
        }
        lap("residency", &mut since);
        self.unload_stt().await;
        lap("speech to text", &mut since);
        let slow: Vec<String> = parts
            .iter()
            .filter(|(_, s)| *s >= 0.2)
            .map(|(n, s)| format!("{n} {s:.2} s"))
            .collect();
        log::info!(
            "engine stopped in {:.2} s{}",
            t.elapsed().as_secs_f64(),
            if slow.is_empty() {
                String::new()
            } else {
                format!(" ({})", slow.join(", "))
            }
        );
    }
}

/// The rules of `remove_stt_model`, then the deletion. Blocking.
fn remove_stt_file(stt: &Transcriber, model: &SttModelInfo) -> Result<()> {
    if stt.active().id == model.id {
        return Err(EngineError::SttModelActive(model.name.clone()));
    }
    if model.installed_in(stt.models_root())
        && !stt.list().iter().any(|m| m.id != model.id && m.installed)
    {
        return Err(EngineError::LastSttModel(model.name.clone()));
    }
    let path = model.path_in(stt.models_root());
    if model.id.starts_with("hf-") {
        return std::fs::remove_dir_all(path.parent().expect("online model directory"))
            .map_err(|e| EngineError::io(&path, e));
    }
    let mut part = path.clone().into_os_string();
    part.push(".part");
    for p in [path, PathBuf::from(part)] {
        match std::fs::remove_file(&p) {
            Ok(()) => log::info!("removed {}", p.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(EngineError::io(p, e)),
        }
    }
    Ok(())
}

/// Turns the idle reaper's stop into an `LlmUnloaded { reason: Idle }`.
fn attach_idle_listener(
    llm: &LlmServer,
    listener: &Arc<std::sync::Mutex<Option<ResidencyListener>>>,
    residency_live: &Arc<std::sync::Mutex<ResidencyLive>>,
) {
    let l = listener.clone();
    let rl = residency_live.clone();
    llm.set_on_idle(move |m| {
        if let Ok(mut g) = rl.lock() {
            g.llm = false;
        }
        let f = l.lock().ok().and_then(|g| g.clone());
        if let Some(f) = f {
            f(ResidencyEvent::LlmUnloaded {
                model: m.id.into(),
                reason: UnloadReason::Idle,
            });
        }
    });
}

/// Puts `src` (`size` bytes) at `dest`: a hard link when both are on the
/// same volume (instant, no extra space), else a copy through a `.part`
/// file with byte progress. Leaves an existing complete `dest` alone.
async fn link_or_copy(
    src: &Path,
    dest: &Path,
    size: u64,
    progress: &(dyn Fn(u64) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if tokio::fs::metadata(dest)
        .await
        .is_ok_and(|m| m.len() == size)
    {
        progress(size);
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| EngineError::io(parent, e))?;
    }
    let _ = tokio::fs::remove_file(dest).await;
    if tokio::fs::hard_link(src, dest).await.is_ok() {
        log::info!("linked {} to {}", dest.display(), src.display());
        progress(size);
        return Ok(());
    }
    let mut part = dest.as_os_str().to_os_string();
    part.push(".part");
    let part = PathBuf::from(part);
    let mut input = tokio::fs::File::open(src)
        .await
        .map_err(|e| EngineError::io(src, e))?;
    let mut out = tokio::fs::File::create(&part)
        .await
        .map_err(|e| EngineError::io(&part, e))?;
    let mut buf = vec![0u8; 8 << 20];
    let mut done = 0u64;
    let mut throttle = crate::progress::Throttle::new(Duration::from_millis(100));
    loop {
        if cancel.is_cancelled() {
            drop(out);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(EngineError::Cancelled);
        }
        let n = input
            .read(&mut buf)
            .await
            .map_err(|e| EngineError::io(src, e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])
            .await
            .map_err(|e| EngineError::io(&part, e))?;
        done += n as u64;
        if throttle.ready() {
            progress(done);
        }
    }
    out.flush().await.map_err(|e| EngineError::io(&part, e))?;
    drop(out);
    if done != size {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(EngineError::Download {
            file: src.display().to_string(),
            reason: format!("copied {done} bytes, expected {size}"),
        });
    }
    tokio::fs::rename(&part, dest)
        .await
        .map_err(|e| EngineError::io(dest, e))?;
    progress(size);
    Ok(())
}

/// Runtime and weights of ZONOS3-Mini present. Blocking (file stats).
/// The model run by ZONOS3-Mini's server kind (its default voices, its
/// runtime's errors).
fn zonos_model() -> ModelId {
    ModelId::of_kind(EngineKind::ZonosServer).unwrap_or_default()
}

/// The model whose sidecar designs ready-made voices (`design.rs`): the
/// entry that declares it, run by OmniVoice's sidecar kind.
fn designer() -> ModelId {
    ModelId::all()
        .into_iter()
        .find(|m| m.designs_voices() && m.kind() == EngineKind::OmnivoiceSidecar)
        .unwrap_or_default()
}

fn zonos_installed(runtime: &Runtime, models_root: &Path) -> bool {
    server_kind_installed(runtime, models_root, &ZONOS3_MINI)
}

/// Runtime and pinned model files of a native server kind present.
/// Blocking (file stats).
/// One entry `audiocpp_server` runs: its own server process and files.
struct AudiocppSlot {
    model: ModelId,
    spec: &'static ModelSpec,
    server: Arc<crate::audiocpp::AudiocppServer>,
}

fn audiocpp_installed(
    runtime: &crate::audiocpp::AudiocppRuntime,
    models_root: &Path,
    spec: &ModelSpec,
) -> bool {
    runtime.is_installed() && ModelStore::new(models_root).is_complete(spec)
}

fn server_kind_installed(runtime: &Runtime, models_root: &Path, spec: &ModelSpec) -> bool {
    runtime.is_installed() && ModelStore::new(models_root).is_complete(spec)
}

/// Chatterbox can clone and speak: its runtime (the pinned release's, where
/// one is published and no other source is named), its two model files and
/// the profiles of its ready-made voices.
fn chatterbox_installed(runtime: &Runtime, models_root: &Path, build: Option<&Path>) -> bool {
    let store = ModelStore::new(models_root);
    server_kind_installed(runtime, models_root, &CHATTERBOX)
        && !runtime.release_differs(build)
        && crate::chatterbox::model().entry().is_none_or(|m| {
            crate::voice_pack::is_installed(m, &store.dir(&CHATTERBOX).join(crate::voice_pack::DIR))
        })
}

fn event(step: SetupStep, status: StepStatus, message: Option<String>) -> SetupProgress {
    SetupProgress {
        step,
        status,
        downloaded_bytes: None,
        total_bytes: None,
        message,
    }
}

/// Script mode: Whisper's transcript of the take when it has words, else the
/// script the user was asked to read.
fn script_mode_transcript(whisper: Result<String>, script_text: &str) -> (String, RefTextSource) {
    match whisper {
        Ok(t) if !t.trim().is_empty() => (t, RefTextSource::Whisper),
        Ok(_) => (script_text.to_string(), RefTextSource::Script),
        Err(e) => {
            log::warn!("reference transcription failed, using the script: {e}");
            (script_text.to_string(), RefTextSource::Script)
        }
    }
}

/// Language ids become directory names: keep them boring.
fn checked_language(language: &str) -> Result<&str> {
    let ok = !language.is_empty()
        && language.len() <= 16
        && language
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(language)
    } else {
        Err(EngineError::Internal(format!(
            "invalid language id {language:?}"
        )))
    }
}

/// Offline, and every cache any library might use kept under the root.
fn sidecar_env(root: &Path) -> Vec<(OsString, OsString)> {
    let cache = root.join("cache");
    let mut env: Vec<(OsString, OsString)> = [
        ("HF_HUB_OFFLINE", "1"),
        ("TRANSFORMERS_OFFLINE", "1"),
        ("HF_DATASETS_OFFLINE", "1"),
        ("HF_HUB_DISABLE_TELEMETRY", "1"),
        ("DO_NOT_TRACK", "1"),
        ("GRADIO_ANALYTICS_ENABLED", "False"),
        // Ops MPS lacks run on the CPU instead of failing.
        ("PYTORCH_ENABLE_MPS_FALLBACK", "1"),
        ("PYTHONIOENCODING", "utf-8"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect();
    for (k, sub) in [
        ("HF_HOME", "huggingface"),
        ("TORCH_HOME", "torch"),
        ("XDG_CACHE_HOME", "xdg"),
        ("MPLCONFIGDIR", "matplotlib"),
        ("NUMBA_CACHE_DIR", "numba"),
    ] {
        env.push((k.into(), cache.join(sub).into()));
    }
    env
}

/// Mono 16-bit WAV (the generated files' format), written in place.
fn write_wav_16(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let bad = |e: hound::Error| EngineError::Internal(format!("wav {}: {e}", path.display()));
    let mut w = hound::WavWriter::create(path, spec).map_err(bad)?;
    for s in samples {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
            .map_err(bad)?;
    }
    w.finalize().map_err(bad)
}

/// What [`Engine::add_reference_voices`] did: the voices created, and the
/// presets that failed with the reason.
#[derive(Debug, Default)]
pub struct ReferenceVoices {
    pub created: Vec<VoiceMeta>,
    pub failed: Vec<(String, String)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::stt_model;
    use crate::voices::VideoSource;
    use serde_json::json;

    /// An engine whose TTS is the fake sidecar (no Python env, no model).
    fn fake_engine(root: &Path) -> Engine {
        let mut e = Engine::new(root, EngineOptions::default());
        let mut cfg = SidecarConfig::new(
            crate::testutil::PYTHON.into(),
            vec![
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fake_sidecar.py")
                    .into(),
            ],
            root.join("models/omnivoice"),
        );
        cfg.log = Arc::new(|_| {});
        e.tts = Arc::new(Sidecar::new(cfg));
        e.zonos = Arc::new(ZonosServer::new(crate::zonos::server::tests::fake_config(
            &root.join("zonos-fake"),
        )));
        e.check_install = false;
        e
    }

    #[tokio::test]
    async fn designed_voice_preview_cache_and_adoption() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let card = crate::design::GALLERY[0];
        let p = engine
            .design_voice(card.spec, card.seed, "fr", &|_| {})
            .await
            .unwrap();
        assert_eq!(p.id, p.expected_id());
        assert_eq!(p.text, design_text("fr").unwrap());
        assert_eq!(p.model_revision, OMNIVOICE.revision);
        // Cached: the same card again generates nothing.
        let again = engine
            .design_voice(card.spec, card.seed, "fr", &|_| {})
            .await
            .unwrap();
        assert_eq!(again, p);
        let n = |v: serde_json::Value| v["designs"].as_u64().unwrap();
        let args = || engine.tts.call("design_args", json!({}), false, &|_| {});
        assert_eq!(n(args().await.unwrap()), 1);
        let v = args().await.unwrap();
        assert_eq!(v["last"]["seed"], card.seed);
        assert_eq!(v["last"]["instruct"], card.spec.instruct());
        // Another seed or language is another preview.
        let other = engine
            .design_voice(card.spec, card.seed + 1, "fr", &|_| {})
            .await
            .unwrap();
        assert_ne!(other.id, p.id);
        let en = engine
            .design_voice(card.spec, card.seed, "en", &|_| {})
            .await
            .unwrap();
        assert_ne!(en.id, p.id);
        assert_eq!(n(args().await.unwrap()), 3);
        assert!(matches!(
            engine.design_voice(card.spec, 1, "zz", &|_| {}).await,
            Err(EngineError::LanguageUnsupported { .. })
        ));

        // Adopted: a normal OmniVoice voice that records where it came from.
        let meta = engine
            .adopt_designed_voice(&p.id, "  Clara ", &|_| {})
            .await
            .unwrap();
        assert_eq!(meta.name, "Clara");
        assert_eq!(meta.language, "fr");
        assert_eq!(meta.model, ModelId::Omnivoice);
        assert_eq!(meta.ref_text_source, RefTextSource::Designed);
        assert_eq!(meta.ref_text, p.text);
        let Some(ReferenceSource::Designed(src)) = &meta.source else {
            panic!("{:?}", meta.source)
        };
        assert_eq!(src.spec, card.spec);
        assert_eq!(src.seed, card.seed);
        assert_eq!(src.card.as_deref(), Some(card.id));
        assert_eq!(src.preview_id, p.id);
        // Nobody was recorded: no audio is kept with it, and it cannot be
        // made again from one.
        assert_eq!(meta.original, None);
        assert!(engine.voice_original(&meta.id).await.is_none());
        assert!(matches!(
            engine
                .clone_from_original(&meta.id, "x", ModelId::Omnivoice, None, &|_| {})
                .await,
            Err(EngineError::NoOriginal(_))
        ));
        // voice.json round trip.
        assert_eq!(engine.voice(&meta.id).await.unwrap(), meta);
        let raw: serde_json::Value = serde_json::from_slice(
            &std::fs::read(tmp.path().join("voices").join(&meta.id).join("voice.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(raw["source"]["kind"], "designed");
        assert_eq!(raw["source"]["seed"], card.seed);
        assert_eq!(raw["source"]["spec"], json!(card.spec));
        assert_eq!(raw["refTextSource"], "designed");
        // A seed of no card is still a designed voice, without a card.
        let meta2 = engine
            .adopt_designed_voice(&other.id, "Autre", &|_| {})
            .await
            .unwrap();
        let Some(ReferenceSource::Designed(src)) = &meta2.source else {
            panic!()
        };
        assert_eq!(src.card, None);
    }

    /// The designed path takes only a preview the engine made, by id: no
    /// path, no forged record, no recording passed off as designed.
    #[tokio::test]
    async fn designed_path_refuses_anything_but_an_engine_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let rec = tmp.path().join("someone.wav");
        // The fake sidecar does not read it; a real person's take, say.
        std::fs::write(&rec, b"RIFF0000WAVEfmt ").unwrap();
        for id in [
            "",
            "../someone",
            rec.to_str().unwrap(),
            "0123456789abcdef0123456789abcdef",
            "voices",
        ] {
            assert!(
                matches!(
                    engine.adopt_designed_voice(id, "X", &|_| {}).await,
                    Err(EngineError::DesignedPreviewNotFound(_))
                ),
                "{id}"
            );
        }
        // A recording dropped into the cache with a record of its own: the
        // record does not hash to the folder's id.
        let id = "00112233445566778899aabbccddeeff";
        let folder = tmp.path().join("cache/designed").join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(&rec, folder.join(crate::design::PREVIEW_WAV)).unwrap();
        let forged = crate::design::DesignedPreview {
            id: id.into(),
            spec: crate::design::GALLERY[0].spec,
            seed: 1,
            language: "fr".into(),
            text: "Bonjour.".into(),
            model_revision: OMNIVOICE.revision.into(),
            duration_secs: 3.0,
            sample_rate: 24000,
            created_unix: 0,
        };
        std::fs::write(
            folder.join(crate::design::PREVIEW_JSON),
            serde_json::to_vec(&forged).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            engine.adopt_designed_voice(id, "X", &|_| {}).await,
            Err(EngineError::DesignedPreviewNotFound(_))
        ));
        // The public clone path does not take a designed source either.
        let src = ReferenceSource::Designed(DesignedSource {
            spec: forged.spec,
            seed: 1,
            card: None,
            preview_id: id.into(),
            model_revision: forged.model_revision.clone(),
        });
        let err = engine
            .clone_voice_with(
                CloneTarget::New {
                    name: "X",
                    language: "fr",
                    model: ModelId::Omnivoice,
                },
                &rec,
                RefText::Given(Some("Bonjour.")),
                Provenance::from(Some(src)),
                &|_| {},
            )
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::InvalidReference(_)), "{err:?}");
        assert!(engine.list_voices().await.is_empty());
    }

    #[test]
    fn language_ids_are_checked() {
        assert!(checked_language("fr").is_ok());
        assert!(checked_language("zh-Hans").is_ok());
        assert!(checked_language("../x").is_err());
        assert!(checked_language("").is_err());
    }

    /// Pocket TTS declares cloning with gated parts: listed with what it
    /// needs (a token, then the install), and the token itself is never in
    /// what the models say.
    #[tokio::test]
    async fn a_gated_cloning_model_says_what_it_needs_and_never_the_token() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(tmp.path(), EngineOptions::default());
        let pocket = ModelId::named("pocket-tts").unwrap();
        let state = |models: &[ModelInfo]| {
            models
                .iter()
                .find(|m| m.id == pocket)
                .and_then(|m| m.cloning.clone())
                .unwrap()
        };
        let m = engine.list_models().await;
        assert!(
            matches!(state(&m), crate::registry::CloneState::NeedsToken { ref page, bytes }
                if page.starts_with("https://huggingface.co/") && bytes > 0),
            "{:?}",
            state(&m)
        );
        let secret = "hf_NotARealTokenButSecret0123456789";
        engine.set_install_preferences(vec!["fr".into()], Some(secret.into()));
        let m = engine.list_models().await;
        assert!(
            matches!(
                state(&m),
                crate::registry::CloneState::NeedsInstall {
                    component: crate::registry::Component::Model,
                    ..
                }
            ),
            "{:?}",
            state(&m)
        );
        assert!(!serde_json::to_string(&m).unwrap().contains(secret));
        let report = engine.models_report(None).await;
        assert!(!serde_json::to_string(&report).unwrap().contains(secret));
        // Kokoro does not clone.
        let kokoro = ModelId::named("kokoro").unwrap();
        assert_eq!(
            m.iter()
                .find(|x| x.id == kokoro)
                .and_then(|x| x.cloning.clone()),
            Some(crate::registry::CloneState::NotSupported)
        );
    }

    /// Every catalogue entry's id reads back as its model, run by the kind
    /// its entry names: the speech path dispatches a voice of any kind
    /// (the greeting's and the answers' path start from this).
    #[test]
    fn every_entry_dispatches_to_its_own_engine_kind() {
        for m in crate::tts_models::entries() {
            let id: ModelId = m.id.parse().unwrap();
            assert_eq!(id.as_str(), m.id);
            assert_eq!(id.kind(), m.engine, "{}", m.id);
            let back: ModelId = serde_json::from_value(serde_json::json!(m.id)).unwrap();
            assert_eq!(back, id);
        }
        for kind in [EngineKind::OmnivoiceSidecar, EngineKind::ZonosServer] {
            assert!(ModelId::of_kind(kind).is_some(), "{kind:?}");
        }
    }

    #[tokio::test]
    async fn fresh_root_reports_nothing_ready() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(tmp.path(), EngineOptions::default());
        let s = engine.setup_status().await;
        assert!(!s.setup_complete());
        assert_eq!(s.voice_count, 0);
        assert!(engine.list_voices().await.is_empty());
        let err = engine
            .generate_speech(
                "nope",
                "Bonjour",
                &tmp.path().join("o.wav"),
                Default::default(),
                &|_| {},
            )
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::VoiceNotFound(_)));
        // The real sidecar refuses to start without the Python env.
        let err = engine
            .clone_voice(
                "Moi",
                "fr",
                ModelId::Omnivoice,
                &tmp.path().join("ref.wav"),
                Some("Bonjour."),
                &|_| {},
            )
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::PythonEnvMissing), "{err:?}");
        let err = engine
            .clone_voice(
                "Moi",
                "fr",
                ModelId::Zonos3Mini,
                &tmp.path().join("ref.wav"),
                None,
                &|_| {},
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, EngineError::ModelNotInstalled(ModelId::Zonos3Mini)),
            "{err:?}"
        );
        let err = engine
            .preload_tts(ModelId::Zonos3Mini, &|_| {})
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::ModelNotInstalled(_)), "{err:?}");
        assert!(engine.list_models().await.iter().all(|m| !m.installed));
        // Without the stopgap's build directory the install says why.
        let err = Engine::new(
            tmp.path(),
            EngineOptions {
                zonos3_build_dir: Some(tmp.path().join("no-build")),
                ..Default::default()
            },
        )
        .install_model(ModelId::Zonos3Mini, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
        assert!(matches!(err, EngineError::RuntimeInstall { .. }), "{err:?}");
        assert!(
            engine.list_voices().await.is_empty(),
            "failed clone leaves nothing"
        );
    }

    /// Sparse files at the pinned sizes: installed without the bytes.
    fn install_stt(root: &Path, ids: &[&str]) {
        for id in ids {
            let m = stt_model(id).unwrap();
            let p = m.path_in(&root.join("models"));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p)
                .unwrap()
                .set_len(m.file.size)
                .unwrap();
        }
    }

    #[tokio::test]
    async fn stt_models_select_and_remove_rules() {
        use crate::stt::DEFAULT_STT_MODEL as DEFAULT;
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(tmp.path(), EngineOptions::default());
        assert!(!engine.setup_status().await.whisper_model_ready);
        install_stt(tmp.path(), &[DEFAULT]);
        assert!(engine.setup_status().await.whisper_model_ready);

        // The only installed model, and the active one: not removable.
        assert!(matches!(
            engine.remove_stt_model(DEFAULT).await,
            Err(EngineError::SttModelActive(_))
        ));
        // Not installed: refused for selection, removal is a no-op that
        // also clears a partial download.
        assert!(matches!(
            engine.select_stt_model("whisper-base").await,
            Err(EngineError::SttModelNotInstalled(name)) if name=="Whisper base"
        ));
        let base = stt_model("whisper-base").unwrap();
        let part = tmp.path().join("models/whisper/ggml-base.bin.part");
        std::fs::create_dir_all(part.parent().unwrap()).unwrap();
        std::fs::write(&part, b"partial").unwrap();
        engine.remove_stt_model("whisper-base").await.unwrap();
        assert!(!part.exists());
        assert!(matches!(
            engine.remove_stt_model("whisper-nope").await,
            Err(EngineError::UnknownSttModel(_))
        ));
        assert!(matches!(
            engine
                .install_stt_model("whisper-nope", &|_| {}, &CancellationToken::new())
                .await,
            Err(EngineError::UnknownSttModel(_))
        ));

        // Two installed: select the other, then the default can go, but not
        // the last one left even if it were not active.
        install_stt(tmp.path(), &["whisper-base"]);
        engine.select_stt_model("whisper-base").await.unwrap();
        assert_eq!(engine.active_stt_model().id, "whisper-base");
        let list = engine.list_stt_models().await;
        let row = |id: &str| list.iter().find(|m| m.id == id).unwrap().clone();
        assert!(row("whisper-base").active && row("whisper-base").installed);
        assert!(!row(DEFAULT).active && row(DEFAULT).installed && row(DEFAULT).is_default);
        engine.remove_stt_model(DEFAULT).await.unwrap();
        assert!(
            !engine
                .transcriber()
                .is_installed(crate::stt::default_stt_model())
        );
        assert!(
            engine.setup_status().await.whisper_model_ready,
            "base is active"
        );
        // Only base is left: refused as the last one (and as active).
        let err = remove_stt_file(engine.transcriber(), &SttModelInfo::new(base, true, false));
        assert!(
            matches!(err, Err(EngineError::SttModelActive(_))),
            "{err:?}"
        );
        engine.transcriber().restore(Some(DEFAULT)); // gone: falls back to base
        assert_eq!(engine.active_stt_model().id, "whisper-base");
        let t = Transcriber::new(tmp.path().join("models"));
        install_stt(tmp.path(), &["whisper-small"]);
        t.restore(Some("whisper-small"));
        std::fs::remove_file(t.path(stt_model("whisper-small").unwrap())).unwrap();
        assert!(matches!(
            remove_stt_file(&t, &SttModelInfo::new(base,true,false)),
            Err(EngineError::LastSttModel(name)) if name=="Whisper base"
        ));
        assert!(t.is_installed(base));
    }

    #[test]
    fn script_mode_transcript_source() {
        let script = "Il y a 70 ans.";
        assert_eq!(
            script_mode_transcript(Ok(" Il y a soixante-dix ans. ".into()), script),
            (" Il y a soixante-dix ans. ".into(), RefTextSource::Whisper)
        );
        for heard_nothing in ["", "  \n"] {
            assert_eq!(
                script_mode_transcript(Ok(heard_nothing.into()), script),
                (script.into(), RefTextSource::Script)
            );
        }
        assert_eq!(
            script_mode_transcript(Err(EngineError::ModelMissing("Whisper")), script),
            (script.into(), RefTextSource::Script)
        );
    }

    #[tokio::test]
    async fn several_voices_by_id() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        let a = engine
            .clone_voice(
                " Papa ",
                "fr",
                ModelId::Omnivoice,
                &ref_wav,
                Some("Bonjour."),
                &|_| {},
            )
            .await
            .unwrap();
        // No Whisper model here: falls back to the script text.
        let b = engine
            .clone_voice_from_recording(
                "Mum",
                "en",
                ModelId::Omnivoice,
                &ref_wav,
                vec![0.0; 16000],
                "Hello.",
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(a.name, "Papa");
        assert_eq!(
            (b.ref_text.as_str(), &b.ref_text_source),
            ("Hello.", &RefTextSource::Script)
        );
        assert_eq!(a.ref_text_source, RefTextSource::Confirmed);
        assert_eq!(
            engine.voice(&a.id).await.unwrap().ref_text_source,
            RefTextSource::Confirmed
        );
        assert_ne!(a.id, b.id);
        let listed: Vec<_> = engine
            .list_voices()
            .await
            .into_iter()
            .map(|v| v.id)
            .collect();
        assert_eq!(listed, vec![b.id.clone(), a.id.clone()]);
        assert_eq!(engine.setup_status().await.voice_count, 2);

        // Generation uses the chosen voice's profile and language.
        for v in [&a, &b] {
            engine
                .generate_speech(
                    &v.id,
                    "x",
                    &tmp.path().join("o.wav"),
                    Default::default(),
                    &|_| {},
                )
                .await
                .unwrap();
            let args = engine
                .tts
                .call("generate_args", json!({}), false, &|_| {})
                .await
                .unwrap();
            assert_eq!(args["language"], v.language.as_str());
            assert_eq!(
                args["voice"],
                engine
                    .voices
                    .profile_path(&v.id, ModelId::Omnivoice)
                    .unwrap()
                    .to_str()
                    .unwrap()
            );
        }

        let r = engine.rename_voice(&a.id, "Papa 2").await.unwrap();
        assert_eq!(engine.voice(&a.id).await.unwrap().name, r.name);
        assert!(matches!(
            engine.rename_voice("missing", "x").await,
            Err(EngineError::VoiceNotFound(_))
        ));
        engine.remove_voice(&a.id).await.unwrap();
        engine.remove_voice(&a.id).await.unwrap();
        assert!(engine.voice(&a.id).await.is_none());
        assert_eq!(engine.list_voices().await.len(), 1);

        // Invalid names and missing transcripts fail before any work.
        assert!(matches!(
            engine
                .clone_voice("  ", "fr", ModelId::Omnivoice, &ref_wav, Some("x"), &|_| {})
                .await,
            Err(EngineError::InvalidVoiceName(_))
        ));
        for text in [None, Some("  ")] {
            assert!(matches!(
                engine
                    .clone_voice("A", "fr", ModelId::Omnivoice, &ref_wav, text, &|_| {})
                    .await,
                Err(EngineError::TranscriptRequired(ModelId::Omnivoice))
            ));
        }
    }

    #[tokio::test]
    async fn failed_or_crashed_creation_leaves_no_voice() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        let omni = |name: &'static str, text: &'static str| {
            let engine = &engine;
            let ref_wav = ref_wav.clone();
            async move {
                engine
                    .clone_voice(
                        name,
                        "fr",
                        ModelId::Omnivoice,
                        &ref_wav,
                        Some(text),
                        &|_| {},
                    )
                    .await
            }
        };
        let err = omni("A", "fail").await.unwrap_err();
        assert!(matches!(err, EngineError::Sidecar { .. }));
        let err = omni("B", "crash").await.unwrap_err();
        assert!(matches!(err, EngineError::SidecarCrashed(_)), "{err:?}");
        assert!(engine.list_voices().await.is_empty());
        let leftovers: Vec<_> = std::fs::read_dir(engine.voices_dir())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(leftovers.is_empty(), "staging cleaned up: {leftovers:?}");
        // The engine recovers and the next clone works.
        omni("C", "ok").await.unwrap();
        assert_eq!(engine.list_voices().await.len(), 1);
    }

    fn vsrc(start: f64, end: f64) -> VideoSource {
        VideoSource::new(
            "https://youtu.be/dQw4w9WgXcQ",
            start,
            end,
            Some("Talk".into()),
        )
        .unwrap()
    }

    fn video(start: f64, end: f64) -> ReferenceSource {
        vsrc(start, end).into()
    }

    #[tokio::test]
    async fn a_name_and_model_is_one_voice_overwritten_only_on_purpose() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        let new = |name: &'static str| CloneTarget::New {
            name,
            language: "fr",
            model: ModelId::Omnivoice,
        };
        let v = engine
            .clone_voice_with(
                new("Alice"),
                &ref_wav,
                RefText::Given(Some("first")),
                Some(video(10.0, 20.0)).into(),
                &|_| {},
            )
            .await
            .unwrap();
        engine
            .set_voice_tuning(
                &v.id,
                &serde_json::json!({"speed": 1.1})
                    .as_object()
                    .unwrap()
                    .clone(),
            )
            .await
            .unwrap();
        // Same name (another case and accents), same model: refused.
        assert!(matches!(
            engine
                .clone_voice_with(
                    new(" alice "),
                    &ref_wav,
                    RefText::Given(Some("x")),
                    Provenance::default(),
                    &|_| {}
                )
                .await,
            Err(EngineError::VoiceNameTaken {
                model: ModelId::Omnivoice,
                ..
            })
        ));
        let conflicts = engine
            .name_conflicts("ALICE", &[ModelId::Omnivoice, ModelId::Zonos3Mini])
            .await
            .unwrap();
        assert_eq!(
            conflicts.iter().map(|c| &c.id).collect::<Vec<_>>(),
            vec![&v.id]
        );
        assert!(
            engine
                .name_conflicts("Bob", &[ModelId::Omnivoice])
                .await
                .unwrap()
                .is_empty()
        );
        let profile = engine
            .voices
            .profile_path(&v.id, ModelId::Omnivoice)
            .unwrap();
        let before = engine.voice(&v.id).await.unwrap();
        let overwrite = |text: &'static str, id: String| {
            let (engine, ref_wav) = (&engine, ref_wav.clone());
            async move {
                engine
                    .clone_voice_with(
                        CloneTarget::Overwrite {
                            id: &id,
                            name: "alice",
                            language: "en",
                            model: ModelId::Omnivoice,
                        },
                        &ref_wav,
                        RefText::Given(Some(text)),
                        Some(video(1.0, 9.0)).into(),
                        &|_| {},
                    )
                    .await
            }
        };
        // A failed clone leaves the old voice exactly as it was.
        assert!(overwrite("fail", v.id.clone()).await.is_err());
        assert_eq!(engine.voice(&v.id).await.unwrap(), before);
        assert_eq!(std::fs::read(&profile).unwrap(), b"profile:first");
        // Another model's voice of that name is not overwritable.
        assert!(matches!(
            engine
                .clone_voice_with(
                    CloneTarget::Overwrite {
                        id: &v.id,
                        name: "Alice",
                        language: "fr",
                        model: ModelId::Zonos3Mini,
                    },
                    &ref_wav,
                    RefText::Given(Some("x")),
                    Provenance::default(),
                    &|_| {}
                )
                .await,
            Err(EngineError::NotOverwritable(_))
        ));
        // Success: same id, model, creation time and tuning; the new
        // name, language, recording and profile.
        let after = overwrite("second", v.id.clone()).await.unwrap();
        assert_eq!(
            (&after.id, after.model, after.created_unix),
            (&v.id, v.model, v.created_unix)
        );
        assert_eq!(
            (after.name.as_str(), after.language.as_str()),
            ("alice", "en")
        );
        assert_eq!(after.ref_text, "second");
        assert_eq!(after.source, Some(video(1.0, 9.0)));
        assert_eq!(after.tuning, before.tuning);
        assert!(after.output_level.is_none());
        assert_eq!(std::fs::read(&profile).unwrap(), b"profile:second");
        assert_eq!(engine.list_voices().await.len(), 1);
    }

    #[tokio::test]
    async fn a_rename_never_makes_two_voices_of_one_name_and_model() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        let mut ids = Vec::new();
        for name in ["Alice", "Bob", "Carol"] {
            let v = engine
                .clone_voice_with(
                    CloneTarget::New {
                        name,
                        language: "fr",
                        model: ModelId::Omnivoice,
                    },
                    &ref_wav,
                    RefText::Given(Some("x")),
                    Provenance::default(),
                    &|_| {},
                )
                .await
                .unwrap();
            ids.push(v.id);
        }
        assert!(matches!(
            engine.rename_voice(&ids[1], "alice").await,
            Err(EngineError::VoiceNameTaken { .. })
        ));
        // A section of two voices of one model cannot become one name.
        assert!(matches!(
            engine.rename_voices(&[&ids[1], &ids[2]], "Dan").await,
            Err(EngineError::VoiceNameTaken { .. })
        ));
        assert_eq!(engine.voice(&ids[1]).await.unwrap().name, "Bob");
        // Its own name in another case is fine.
        assert_eq!(
            engine.rename_voice(&ids[0], "ALICE").await.unwrap().name,
            "ALICE"
        );
    }

    #[tokio::test]
    async fn reclone_in_place_swaps_only_on_success() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        let new_voice = CloneTarget::New {
            name: "Papa",
            language: "fr",
            model: ModelId::Omnivoice,
        };
        let v = engine
            .clone_voice_with(
                new_voice,
                &ref_wav,
                RefText::Given(Some("first")),
                Some(video(10.0, 20.0)).into(),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(v.source, Some(video(10.0, 20.0)));
        assert_eq!(engine.voice(&v.id).await.unwrap(), v);
        let profile = engine
            .voices
            .profile_path(&v.id, ModelId::Omnivoice)
            .unwrap();
        assert_eq!(std::fs::read(&profile).unwrap(), b"profile:first");
        engine.rename_voice(&v.id, "Papa 2").await.unwrap();
        let before = engine.voice(&v.id).await.unwrap();
        let leftovers = || {
            std::fs::read_dir(engine.voices_dir())
                .unwrap()
                .flatten()
                .map(|e| e.file_name().into_string().unwrap())
                .collect::<Vec<_>>()
        };

        // Failures before any work, and engine failures: nothing changes.
        let reclone = |text: Option<&'static str>, source: Option<ReferenceSource>| {
            let (engine, ref_wav, id) = (&engine, ref_wav.clone(), v.id.clone());
            async move {
                engine
                    .clone_voice_with(
                        CloneTarget::Existing(&id),
                        &ref_wav,
                        RefText::Given(text),
                        source.into(),
                        &|_| {},
                    )
                    .await
            }
        };
        assert!(matches!(
            reclone(None, Some(video(1.0, 9.0))).await,
            Err(EngineError::TranscriptRequired(ModelId::Omnivoice))
        ));
        let bad_source = VideoSource {
            end_secs: 0.5,
            ..vsrc(1.0, 9.0)
        };
        assert!(matches!(
            reclone(Some("x"), Some(bad_source.into())).await,
            Err(EngineError::InvalidRange(_))
        ));
        assert!(matches!(
            reclone(Some("fail"), Some(video(1.0, 9.0))).await,
            Err(EngineError::Sidecar { .. })
        ));
        assert!(matches!(
            reclone(Some("crash"), Some(video(1.0, 9.0))).await,
            Err(EngineError::SidecarCrashed(_))
        ));
        assert_eq!(engine.voice(&v.id).await.unwrap(), before);
        assert_eq!(std::fs::read(&profile).unwrap(), b"profile:first");
        assert_eq!(leftovers(), vec![v.id.clone()], "staging cleaned up");
        assert!(matches!(
            engine
                .clone_voice_with(
                    CloneTarget::Existing("missing"),
                    &ref_wav,
                    RefText::Given(Some("x")),
                    Provenance::default(),
                    &|_| {}
                )
                .await,
            Err(EngineError::VoiceNotFound(_))
        ));

        // A first generation caches nothing that outlives the swap.
        let out = tmp.path().join("o.wav");
        engine
            .generate_speech(&v.id, "x", &out, Default::default(), &|_| {})
            .await
            .unwrap();

        // Success: same id, name, language, model and creation time; new
        // profile, transcript and source.
        let after = reclone(Some(" second "), Some(video(30.0, 41.5)))
            .await
            .unwrap();
        assert_eq!(
            (
                &after.id,
                &after.name,
                &after.language,
                after.model,
                after.created_unix
            ),
            (&v.id, &before.name, &v.language, v.model, v.created_unix)
        );
        assert_eq!(after.ref_text, "second");
        assert_eq!(after.ref_text_source, RefTextSource::Confirmed);
        assert_eq!(after.source, Some(video(30.0, 41.5)));
        assert_eq!(engine.voice(&v.id).await.unwrap(), after);
        assert_eq!(std::fs::read(&profile).unwrap(), b"profile:second");
        assert_eq!(leftovers(), vec![v.id.clone()]);
        assert_eq!(engine.list_voices().await.len(), 1);
        // Generation still finds the voice by id, at the same profile path.
        engine
            .generate_speech(&v.id, "x", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        let args = engine
            .tts
            .call("generate_args", json!({}), false, &|_| {})
            .await
            .unwrap();
        assert_eq!(args["voice"], profile.to_str().unwrap());

        // Re-cloned from a recording: the source goes.
        let mic = reclone(Some("third"), None).await.unwrap();
        assert_eq!(mic.source, None);
        assert_eq!(engine.voice(&v.id).await.unwrap().source, None);
    }

    #[tokio::test]
    async fn cleaning_needs_an_installed_cleaner_and_is_kept_with_the_voice() {
        let tmp = tempfile::tempdir().unwrap();
        let mut engine = fake_engine(tmp.path());
        // DeepFilterNet 3 is offered, not installed: nothing can run.
        let list = engine.list_cleaners().await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "deepfilternet3");
        assert!(!list[0].installed);
        let cancel = CancellationToken::new();
        let none = engine
            .clean_audio(vec![0.1; 16_000], 16_000, Arc::new(|_, _| {}), &cancel)
            .await;
        assert!(matches!(none, Err(EngineError::NoCleaner)));
        assert!(matches!(
            engine.install_cleaner("nope", &|_| {}, &cancel).await,
            Err(EngineError::UnknownCleaner(_))
        ));

        engine.register_cleaner(Arc::new(crate::clean::test_double::TestCleaner::default()));
        let list = engine.list_cleaners().await;
        assert_eq!(list.len(), 2);
        assert!(list[1].installed);
        engine
            .install_cleaner("test-double", &|_| {}, &cancel)
            .await
            .unwrap();
        let seen = Arc::new(std::sync::Mutex::new(0.0f32));
        let s2 = seen.clone();
        let (out, record) = engine
            .clean_audio(
                vec![0.1; 16_000],
                16_000,
                Arc::new(move |f, _| *s2.lock().unwrap() = f),
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(out.len(), 16_000);
        assert_eq!(*seen.lock().unwrap(), 1.0);
        // Only what is installed runs.
        assert_eq!(record.stages.len(), 1);
        assert_eq!(record.stages[0].cleaner, "test-double");

        // The record and the source are stored with the voice, and replaced
        // by a re-clone.
        let ref_wav = tmp.path().join("ref.wav");
        let v = engine
            .clone_voice_with(
                CloneTarget::New {
                    name: "C",
                    language: "fr",
                    model: ModelId::Omnivoice,
                },
                &ref_wav,
                RefText::Given(Some("ok")),
                Provenance {
                    source: Some(video(1.0, 9.0)),
                    cleaning: Some(record.clone()),
                    ..Default::default()
                },
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(v.cleaning.as_ref(), Some(&record));
        assert_eq!(engine.voice(&v.id).await.unwrap().cleaning, Some(record));
        let again = engine
            .clone_voice_with(
                CloneTarget::Existing(&v.id),
                &ref_wav,
                RefText::Given(Some("ok")),
                Some(video(2.0, 9.0)).into(),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(again.cleaning, None);
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert!(matches!(
            engine
                .clean_audio(vec![0.1; 16], 16_000, Arc::new(|_, _| {}), &cancelled)
                .await,
            Err(EngineError::Cancelled)
        ));
    }

    #[tokio::test]
    async fn reclone_needs_the_installed_model() {
        let tmp = tempfile::tempdir().unwrap();
        // The real engine: nothing is installed.
        let engine = Engine::new(tmp.path(), EngineOptions::default());
        for model in [ModelId::Omnivoice, ModelId::Zonos3Mini] {
            let st = engine.voices.stage(None).await.unwrap();
            std::fs::write(st.profile_path(model), b"old").unwrap();
            let meta = VoiceMeta {
                id: st.id.clone(),
                name: "V".into(),
                language: "fr".into(),
                model,
                ref_text: String::new(),
                ref_text_source: RefTextSource::None,
                created_unix: 1,
                engine: model.engine_tag().into(),
                source: None,
                cleaning: None,
                conditions: None,
                tuning: None,
                reference_level: None,
                output_level: None,
                original: None,
                clone_secs: None,
                original_dropped: false,
            };
            engine.voices.commit(st, &meta).await.unwrap();
            let err = engine
                .clone_voice_with(
                    CloneTarget::Existing(&meta.id),
                    &tmp.path().join("ref.wav"),
                    RefText::Given(Some("x")),
                    Provenance::default(),
                    &|_| {},
                )
                .await
                .unwrap_err();
            assert!(
                matches!(err, EngineError::ModelNotInstalled(m) if m == model),
                "{err:?}"
            );
            assert_eq!(engine.voice(&meta.id).await.unwrap(), meta);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reclone_a_zonos_voice_in_place() {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        write_wav(&ref_wav);
        let z = engine
            .clone_voice("Z", "fr", ModelId::Zonos3Mini, &ref_wav, None, &|_| {})
            .await
            .unwrap();
        assert_eq!(z.source, None);
        // Measured on the reference (a 2 s tone): bandwidth and loudness;
        // no speaking rate (no speech-to-text model here, too short anyway).
        let c = z.conditions.expect("conditions measured");
        assert_eq!(c.speaking_rate, None);
        assert!(c.fmax_hz.is_some_and(|f| f < 12_000.0), "{c:?}");
        assert!(
            c.loudness_lufs.is_some_and(|l| (-20.0..-5.0).contains(&l)),
            "{c:?}"
        );
        let profile = engine
            .voices
            .profile_path(&z.id, ModelId::Zonos3Mini)
            .unwrap();
        let inode = std::fs::metadata(&profile).unwrap().ino();
        // A text is ignored, as at creation.
        let after = engine
            .clone_voice_with(
                CloneTarget::Existing(&z.id),
                &ref_wav,
                RefText::Given(Some("ignored")),
                Some(video(5.0, 15.0)).into(),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(
            (after.id.as_str(), after.model),
            (z.id.as_str(), ModelId::Zonos3Mini)
        );
        assert_eq!(
            (after.ref_text.as_str(), &after.ref_text_source),
            ("", &RefTextSource::None)
        );
        assert_eq!(after.source, Some(video(5.0, 15.0)));
        assert_eq!(after.conditions, Some(c), "measured again, same audio");
        assert_ne!(
            std::fs::metadata(&profile).unwrap().ino(),
            inode,
            "profile swapped"
        );
        let info = engine
            .generate_speech(
                &z.id,
                "Bonjour",
                &tmp.path().join("o.wav"),
                Default::default(),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(info.model, ModelId::Zonos3Mini);
        engine.shutdown().await;
    }

    /// A ready-made voice whose profile was computed ahead: the profile
    /// installed from the entry's archive is copied as the voice's, checked
    /// against its declared hash, and the server is handed that file.
    #[tokio::test]
    async fn a_ready_made_profile_is_copied_from_the_installed_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let mut engine = fake_engine(tmp.path());
        engine.chatterbox = Arc::new(ChatterboxServer::new(
            crate::chatterbox::server::tests::fake_config(&tmp.path().join("chatterbox-fake")),
        ));
        let model = crate::chatterbox::model();
        let (m, files) = crate::voice_pack::tests::small_entry();
        let zip = tmp.path().join("pack.zip");
        crate::voice_pack::tests::archive(&zip, &files);
        let dir = engine.models.dir(&CHATTERBOX).join(crate::voice_pack::DIR);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        crate::voice_pack::install_from_archive(m, &zip, &dir).unwrap();

        let p = &m.presets[0];
        let profile = tmp.path().join("v").join("voice.cbv");
        let text = engine
            .write_preset_profile(model, p, "fr", &profile)
            .await
            .unwrap();
        // No transcript, nothing cloned: the server was never started.
        assert!(text.is_empty() && engine.chatterbox.starts().await == 0);
        assert_eq!(std::fs::read(&profile).unwrap(), files[0].1);

        let out = tmp.path().join("o.wav");
        let req = GenerateRequest {
            text: "Bonjour".into(),
            language: Some("fr".into()),
            profile_path: profile.clone(),
            output_wav: out.clone(),
            options: GenerateOptions::default(),
            conditions: None,
            params: Default::default(),
        };
        engine
            .engine_for(model)
            .generate(&req, &|_| {})
            .await
            .unwrap();
        assert!(out.is_file());

        // A profile damaged after the install is not handed over.
        std::fs::write(dir.join(&p.profile.as_ref().unwrap().file), b"other").unwrap();
        let err = engine
            .write_preset_profile(model, p, "fr", &tmp.path().join("w.cbv"))
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Corrupt { .. }), "{err}");
        engine.shutdown().await;
    }

    /// The published default voices through the engine, when a copy of the
    /// archive is at hand (`CLONE_STUDIO_CHATTERBOX_VOICES=<zip>`): one is
    /// adopted as a ready-made voice, with no consent and its preset kept
    /// as its source, and it speaks through the server.
    #[tokio::test]
    #[ignore = "needs the published archive"]
    async fn a_published_default_voice_is_adopted() {
        let zip = PathBuf::from(std::env::var_os("CLONE_STUDIO_CHATTERBOX_VOICES").unwrap());
        let tmp = tempfile::tempdir().unwrap();
        let mut engine = fake_engine(tmp.path());
        engine.chatterbox = Arc::new(ChatterboxServer::new(
            crate::chatterbox::server::tests::fake_config(&tmp.path().join("chatterbox-fake")),
        ));
        let model = crate::chatterbox::model();
        let m = model.entry().unwrap();
        let dir = engine.models.dir(&CHATTERBOX).join(crate::voice_pack::DIR);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        crate::voice_pack::install_from_archive(m, &zip, &dir).unwrap();
        let v = engine
            .add_preset_voice(model, "default-ja-f", None, None)
            .await
            .unwrap();
        assert_eq!((v.model, v.language.as_str()), (model, "ja"));
        assert!(
            matches!(&v.source, Some(ReferenceSource::Preset(p)) if p.preset == "default-ja-f")
        );
        assert_eq!(v.name, m.preset("default-ja-f").unwrap().name);
        let info = engine
            .generate_speech(
                &v.id,
                "こんにちは",
                &tmp.path().join("o.wav"),
                Default::default(),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(info.model, model);
        // The first-run offer reads the same presets, credited.
        let offer = crate::first_voice::for_model(model).unwrap().voices();
        assert!(offer.iter().filter(|x| x.credit.is_some()).count() >= 20);
        engine.shutdown().await;
    }

    /// A default voice becomes a ZONOS voice from its shipped embedding:
    /// no cloning, its conditions and credit kept, once; it speaks, and its
    /// sample is generated once then cached.
    #[tokio::test]
    async fn a_default_voice_is_adopted_from_its_embedding() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let shipped = crate::default_voices::get("default-fr-m").unwrap();
        let v = engine
            .add_default_voice("default-fr-m", None)
            .await
            .unwrap();
        assert_eq!(v.model, ModelId::Zonos3Mini);
        assert_eq!(v.name, "Voix masculine (français)");
        assert_eq!(v.language, "fr");
        assert_eq!(v.original, None);
        assert_eq!(v.conditions, Some(shipped.conditions));
        assert_eq!(v.ref_text_source, RefTextSource::None);
        let Some(ReferenceSource::Default(src)) = &v.source else {
            panic!("{:?}", v.source)
        };
        assert_eq!(src.id, "default-fr-m");
        assert_eq!(src.licence, "CC0 1.0");
        assert!(!src.attribution.is_empty());
        let profile = engine
            .voices
            .profile_path(&v.id, ModelId::Zonos3Mini)
            .unwrap();
        assert_eq!(std::fs::read(&profile).unwrap(), shipped.npy);
        // Idempotent; the policy recognises it.
        let again = engine
            .add_default_voice("default-fr-m", None)
            .await
            .unwrap();
        assert_eq!(again.id, v.id);
        assert_eq!(engine.list_voices().await.len(), 1);
        let policy = crate::first_voice::default_voices();
        assert!(policy.is(&v, "default-fr-m"));
        assert!(!policy.is(&v, "default-fr-f"));
        assert_eq!(
            policy.adopt(&engine, "default-fr-m").await.unwrap().id,
            v.id
        );
        // Nobody can pass a recording off as a default voice.
        assert!(ReferenceSource::Default(src.clone()).checked().is_err());
        assert!(
            engine
                .add_default_voice("default-xx-f", None)
                .await
                .is_err()
        );
        // It speaks through the normal path, and its sample is cached.
        let info = engine
            .generate_speech(
                &v.id,
                "Bonjour",
                &tmp.path().join("o.wav"),
                Default::default(),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(info.model, ModelId::Zonos3Mini);
        let wav = engine
            .preview_default_voice("default-fr-f", &|_| {})
            .await
            .unwrap();
        assert!(wav.is_file());
        let modified = std::fs::metadata(&wav).unwrap().modified().unwrap();
        let wav2 = engine
            .preview_default_voice("default-fr-f", &|_| {})
            .await
            .unwrap();
        assert_eq!(wav, wav2);
        assert_eq!(
            std::fs::metadata(&wav2).unwrap().modified().unwrap(),
            modified
        );
        engine.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_audio_taken_is_kept_and_a_new_voice_is_made_from_it() {
        use crate::voices::{CLEANED_FILE, ORIGINAL_FILE, OriginalVersion};
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        write_wav(&ref_wav);
        let dir = |id: &str| tmp.path().join("voices").join(id);
        // A ZONOS voice clones without a transcript; the one given is kept
        // with the audio for a model that needs one.
        let z = engine
            .clone_voice_with(
                CloneTarget::New {
                    name: "Alice",
                    language: "fr",
                    model: ModelId::Zonos3Mini,
                },
                &ref_wav,
                RefText::Given(Some(" Bonjour à tous ")),
                Some(video(3.0, 12.0)).into(),
                &|_| {},
            )
            .await
            .unwrap();
        let kept = z.original.clone().expect("the audio is kept");
        assert_eq!(kept.used, OriginalVersion::Original);
        assert_eq!(kept.rate, 24_000);
        assert!((kept.secs - 2.0).abs() < 1e-6, "{}", kept.secs);
        assert_eq!(kept.text, "Bonjour à tous");
        assert_eq!(kept.text_source, Some(RefTextSource::Confirmed));
        assert_eq!(z.ref_text, "");
        // The file as given, byte for byte, readable by the user only.
        let original = dir(&z.id).join(ORIGINAL_FILE);
        assert_eq!(
            std::fs::read(&original).unwrap(),
            std::fs::read(&ref_wav).unwrap()
        );
        assert_eq!(
            std::fs::metadata(&original).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!dir(&z.id).join(CLEANED_FILE).exists());
        assert_eq!(engine.voice(&z.id).await.unwrap(), z);

        // Made again with OmniVoice: a new voice, the old one untouched.
        let o = engine
            .clone_from_original(
                &z.id,
                "Alice (OmniVoice)",
                ModelId::Omnivoice,
                None,
                &|_| {},
            )
            .await
            .unwrap();
        assert_ne!(o.id, z.id);
        assert_eq!(o.model, ModelId::Omnivoice);
        assert_eq!(o.language, "fr");
        assert_eq!(o.name, "Alice (OmniVoice)");
        assert_eq!(o.source, z.source);
        assert_eq!(o.ref_text, "Bonjour à tous");
        let o_kept = o.original.clone().unwrap();
        assert_eq!(o_kept.text, "Bonjour à tous");
        assert_eq!(o_kept.text_source, Some(RefTextSource::Confirmed));
        assert_eq!(
            std::fs::read(dir(&o.id).join(ORIGINAL_FILE)).unwrap(),
            std::fs::read(&ref_wav).unwrap()
        );
        assert_eq!(engine.voice(&z.id).await.unwrap(), z);
        assert_eq!(engine.list_voices().await.len(), 2);
        // And back, with a text the user corrected.
        let z2 = engine
            .clone_from_original(
                &o.id,
                "Alice 2",
                ModelId::Zonos3Mini,
                Some("Bonjour."),
                &|_| {},
            )
            .await
            .unwrap();
        let z2_kept = z2.original.clone().unwrap();
        assert_eq!(z2_kept.text, "Bonjour.");
        // One group: the first voice's id, passed on from voice to voice.
        assert_eq!(kept.group, z.id);
        assert_eq!(o.original.as_ref().unwrap().group, z.id);
        assert_eq!(z2_kept.group, z.id);
        // Every clone is timed.
        assert!(z.clone_secs.is_some() && o.clone_secs.is_some());

        // Refused: no such voice; a name that is not one; a model that
        // does not clone. Nothing is made.
        assert!(matches!(
            engine
                .clone_from_original("0000", "x", ModelId::Omnivoice, None, &|_| {})
                .await,
            Err(EngineError::VoiceNotFound(_))
        ));
        assert!(matches!(
            engine
                .clone_from_original(&z.id, "  ", ModelId::Omnivoice, None, &|_| {})
                .await,
            Err(EngineError::InvalidVoiceName(_))
        ));
        assert_eq!(engine.list_voices().await.len(), 3);

        // Re-cloned in place from another take: its audio replaces the
        // kept one.
        let other = tmp.path().join("other.wav");
        write_wav_16(&other, &vec![0.1; 16_000 * 3], 16_000).unwrap();
        let again = engine
            .clone_voice_with(
                CloneTarget::Existing(&z.id),
                &other,
                RefText::Given(None),
                Provenance::default(),
                &|_| {},
            )
            .await
            .unwrap();
        let k = again.original.unwrap();
        assert_eq!((k.rate, k.text.as_str()), (16_000, ""));
        // Re-cloned in place: still its own group.
        assert_eq!(k.group, z.id);
        assert_eq!(
            std::fs::read(&original).unwrap(),
            std::fs::read(&other).unwrap()
        );

        // A voice saved before the audio was kept: nothing to make it from.
        let mut old = engine.voice(&z.id).await.unwrap();
        old.original = None;
        crate::voices::write_meta(&dir(&z.id), &old).await.unwrap();
        std::fs::remove_file(&original).unwrap();
        assert!(matches!(
            engine
                .clone_from_original(&z.id, "x", ModelId::Omnivoice, None, &|_| {})
                .await,
            Err(EngineError::NoOriginal(_))
        ));

        // Its recording deleted by the user: the files and the transcript
        // go, the voice stays, it says why it cannot be made again.
        assert!(dir(&z2.id).join(ORIGINAL_FILE).exists());
        let gone = engine.forget_original(&z2.id).await.unwrap();
        assert!(gone.original.is_none() && gone.original_dropped);
        assert!(!dir(&z2.id).join(ORIGINAL_FILE).exists());
        assert!(dir(&z2.id).exists());
        assert_eq!(engine.voice(&z2.id).await.unwrap(), gone);
        assert!(matches!(
            engine
                .clone_from_original(&z2.id, "x", ModelId::Omnivoice, None, &|_| {})
                .await,
            Err(EngineError::NoOriginal(_))
        ));
        // Again: nothing to delete, still fine.
        engine.forget_original(&z2.id).await.unwrap();
        // Nothing left half-made anywhere, failures included.
        let voices_dir = dir(&z.id).parent().unwrap().to_path_buf();
        for e in std::fs::read_dir(&voices_dir).unwrap() {
            let n = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(!n.starts_with(crate::voices::STAGING_PREFIX), "{n}");
        }

        // Deleting a voice deletes its audio.
        engine.remove_voice(&o.id).await.unwrap();
        assert!(!dir(&o.id).exists());
        engine.shutdown().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_cleaned_reference_keeps_both_versions() {
        use crate::voices::{CLEANED_FILE, ORIGINAL_FILE, OriginalVersion};
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let cleaned = tmp.path().join("cleaned.wav");
        write_wav(&cleaned);
        let raw = tmp.path().join("raw.wav");
        write_wav_16(&raw, &vec![0.2; 24_000 * 2], 24_000).unwrap();
        let record = CleaningRecord { stages: Vec::new() };
        let v = engine
            .clone_voice_with(
                CloneTarget::New {
                    name: "Bob",
                    language: "en",
                    model: ModelId::Zonos3Mini,
                },
                &cleaned,
                RefText::Given(None),
                Provenance {
                    source: None,
                    cleaning: Some(record.clone()),
                    uncleaned: Some(raw.clone()),
                    group: None,
                },
                &|_| {},
            )
            .await
            .unwrap();
        let kept = v.original.clone().unwrap();
        assert_eq!(kept.used, OriginalVersion::Cleaned);
        assert_eq!((kept.text.as_str(), &kept.text_source), ("", &None));
        let dir = tmp.path().join("voices").join(&v.id);
        assert_eq!(
            std::fs::read(dir.join(ORIGINAL_FILE)).unwrap(),
            std::fs::read(&raw).unwrap()
        );
        assert_eq!(
            std::fs::read(dir.join(CLEANED_FILE)).unwrap(),
            std::fs::read(&cleaned).unwrap()
        );
        let audio = engine.voice_original(&v.id).await.unwrap();
        assert_eq!(audio.used(), dir.join(CLEANED_FILE));
        // Made again: from the cleaned version, both kept, the cleaning
        // recorded.
        let n = engine
            .clone_from_original(&v.id, "Bob 2", ModelId::Zonos3Mini, None, &|_| {})
            .await
            .unwrap();
        assert_eq!(n.cleaning, Some(record));
        assert_eq!(n.original.unwrap().used, OriginalVersion::Cleaned);
        let ndir = tmp.path().join("voices").join(&n.id);
        assert_eq!(
            std::fs::read(ndir.join(ORIGINAL_FILE)).unwrap(),
            std::fs::read(&raw).unwrap()
        );
        assert_eq!(
            std::fs::read(ndir.join(CLEANED_FILE)).unwrap(),
            std::fs::read(&cleaned).unwrap()
        );
        engine.shutdown().await;
    }

    fn write_wav(path: &Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..48_000 {
            w.write_sample(((i as f32 * 0.05).sin() * 9000.0) as i16)
                .unwrap();
        }
        w.finalize().unwrap();
    }

    #[tokio::test]
    async fn one_model_in_memory_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Arc::new(fake_engine(tmp.path()));
        let ref_wav = tmp.path().join("ref.wav");
        write_wav(&ref_wav);
        let o = engine
            .clone_voice("O", "fr", ModelId::Omnivoice, &ref_wav, Some("ok"), &|_| {})
            .await
            .unwrap();
        assert_eq!(engine.active_model().await, Some(ModelId::Omnivoice));
        let omni_pid = engine.tts.pid().await.unwrap();
        // Script mode with a model that needs no transcript: no Whisper, no text.
        let z = engine
            .clone_voice_from_recording(
                "Z",
                "fr",
                ModelId::Zonos3Mini,
                &ref_wav,
                vec![0.0; 16000],
                "Script.",
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(
            (z.model, z.ref_text.as_str(), &z.ref_text_source),
            (ModelId::Zonos3Mini, "", &RefTextSource::None)
        );
        assert!(engine.voices_dir().join(&z.id).join("voice.npy").is_file());
        // Cloning with ZONOS3-Mini stopped OmniVoice.
        assert_eq!(engine.tts.pid().await, None);
        assert!(!sidecar_alive(omni_pid));
        assert_eq!(engine.active_model().await, Some(ModelId::Zonos3Mini));
        // A text given to a model that needs none is ignored.
        let z2 = engine
            .clone_voice(
                "Z2",
                "nl",
                ModelId::Zonos3Mini,
                &ref_wav,
                Some("x"),
                &|_| {},
            )
            .await
            .unwrap();
        assert_eq!(z2.ref_text, "");
        assert!(matches!(
            engine
                .clone_voice("J", "sw", ModelId::Zonos3Mini, &ref_wav, None, &|_| {})
                .await,
            Err(EngineError::LanguageUnsupported { .. })
        ));

        let out = tmp.path().join("o.wav");
        let info = engine
            .generate_speech(&z.id, "Bonjour", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        assert_eq!(
            (info.model, info.sample_rate),
            (ModelId::Zonos3Mini, 44_100)
        );
        let zonos_pid = engine.zonos.pid().await.unwrap();
        let info = engine
            .generate_speech(&o.id, "Bonjour", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        assert_eq!((info.model, info.sample_rate), (ModelId::Omnivoice, 24_000));
        assert!(info.total_secs.is_some());
        // Each clone and generation left its timing, never the text.
        let kept = engine.timings().read();
        use crate::stats::TimingKind;
        let gens: Vec<_> = kept
            .iter()
            .filter(|r| r.kind == TimingKind::Generate)
            .collect();
        assert_eq!(gens.len(), 2, "{kept:?}");
        assert_eq!(
            (
                gens[1].model.as_str(),
                gens[1].voice.as_str(),
                gens[1].chars
            ),
            ("omnivoice", o.id.as_str(), Some(7))
        );
        assert!(gens[1].audio_secs.is_some() && gens[1].infer_secs.is_some());
        assert!(
            kept.iter()
                .any(|r| r.kind == TimingKind::Clone && r.voice == z.id)
        );
        let raw = std::fs::read_to_string(tmp.path().join("stats/timings.jsonl")).unwrap();
        assert!(!raw.contains("Bonjour"));
        assert_eq!(engine.zonos.pid().await, None);
        assert!(!sidecar_alive(zonos_pid));
        assert!(engine.tts.pid().await.is_some());

        // A switch waits for the running request of the other model.
        let (e2, zid, out2) = (engine.clone(), z.id.clone(), out.clone());
        let slow = tokio::spawn(async move {
            e2.generate_speech(&zid, "slow", &out2, Default::default(), &|_| {})
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        engine
            .generate_speech(&o.id, "x", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        assert!(slow.await.unwrap().is_ok(), "ZONOS request not cut short");

        assert_eq!(
            engine.preload_voice(&z.id, &|_| {}).await.unwrap(),
            ModelId::Zonos3Mini
        );
        assert!(engine.zonos.pid().await.is_some());
        assert_eq!(engine.tts.pid().await, None);
        engine
            .preload_tts(ModelId::Omnivoice, &|_| {})
            .await
            .unwrap();
        assert_eq!(engine.zonos.pid().await, None);
        assert!(engine.load_info().is_some());

        // Listing, renaming and deleting do not care about the model.
        let models: Vec<_> = engine.list_voices().await.iter().map(|v| v.model).collect();
        assert_eq!(
            models,
            vec![ModelId::Zonos3Mini, ModelId::Zonos3Mini, ModelId::Omnivoice]
        );
        engine.rename_voice(&z.id, "Zed").await.unwrap();
        engine.remove_voice(&z.id).await.unwrap();
        assert!(engine.voice(&z.id).await.is_none());
        engine.shutdown().await;
        assert_eq!(engine.active_model().await, None);
    }

    type Events = Arc<std::sync::Mutex<Vec<ResidencyEvent>>>;

    fn llm_engine(root: &Path) -> (Arc<Engine>, Events) {
        let mut e = fake_engine(root);
        e.use_test_llm_program(crate::testutil::fake_program(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_llama_server.py"),
        ));
        let events: Events = Arc::default();
        let ev = events.clone();
        e.set_residency_listener(Arc::new(move |x| ev.lock().unwrap().push(x)));
        (Arc::new(e), events)
    }

    /// Loading refuses, warns or goes ahead after the memory reading, and a
    /// refused load leaves OmniVoice in memory.
    #[tokio::test]
    async fn the_language_model_loads_only_if_it_fits() {
        let tmp = tempfile::tempdir().unwrap();
        let mut e = fake_engine(tmp.path());
        e.use_test_llm_program(crate::testutil::fake_program(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_llama_server.py"),
        ));
        let reading = Arc::new(std::sync::Mutex::new(Some(1_000_000_000u64)));
        let r2 = reading.clone();
        e.set_memory_probe(Arc::new(move || *r2.lock().unwrap()));
        let events: Events = Arc::default();
        let ev = events.clone();
        e.set_residency_listener(Arc::new(move |x| ev.lock().unwrap().push(x)));
        let engine = Arc::new(e);
        let needed = engine.active_llm_model().approx_memory_bytes;

        // OmniVoice in memory, then a load that cannot fit.
        let ref_wav = tmp.path().join("ref.wav");
        write_wav(&ref_wav);
        let o = engine
            .clone_voice("O", "fr", ModelId::Omnivoice, &ref_wav, Some("ok"), &|_| {})
            .await
            .unwrap();
        engine
            .generate_speech(
                &o.id,
                "x",
                &tmp.path().join("o.wav"),
                Default::default(),
                &|_| {},
            )
            .await
            .unwrap();
        let omni = engine.tts.pid().await.unwrap();
        kinds(&events);
        let err = engine.llm_session().await.err().unwrap();
        let EngineError::LlmInsufficientMemory(s) = &err else {
            panic!("{err:?}");
        };
        assert_eq!(s.needed_bytes, needed);
        // The reading plus OmniVoice's resident memory (the fake sidecar).
        assert!(s.available_bytes >= 1_000_000_000);
        assert!(s.available_bytes < needed * 3 / 4);
        assert!(err.to_string().contains("GB needed"), "{err}");
        assert_eq!(engine.tts.pid().await, Some(omni), "OmniVoice left alone");
        assert!(!engine.llm_loaded().await);
        assert!(kinds(&events).is_empty(), "nothing loaded or unloaded");

        // Tight: loads, with the figures.
        *reading.lock().unwrap() = Some(needed);
        let s = engine.llm_session().await.unwrap();
        let w = s.memory_warning.clone().unwrap();
        assert_eq!(w.model, engine.active_llm_model().id);
        assert!(w.available_bytes >= needed);
        drop(s);
        // Already loaded: no new check, no warning.
        *reading.lock().unwrap() = Some(0);
        assert!(engine.llm_session().await.unwrap().memory_warning.is_none());
        engine.unload_llm(UnloadReason::Requested).await;

        // Plenty, or no reading at all: no warning.
        *reading.lock().unwrap() = Some(needed * 2);
        assert!(engine.llm_session().await.unwrap().memory_warning.is_none());
        engine.unload_llm(UnloadReason::Requested).await;
        *reading.lock().unwrap() = None;
        assert!(engine.llm_session().await.unwrap().memory_warning.is_none());
        engine.shutdown().await;
    }

    fn kinds(events: &Events) -> Vec<String> {
        events
            .lock()
            .unwrap()
            .drain(..)
            .map(|e| {
                let v = serde_json::to_value(&e).unwrap();
                match v.get("reason") {
                    Some(r) => format!("{}:{}", v["kind"].as_str().unwrap(), r.as_str().unwrap()),
                    None => v["kind"].as_str().unwrap().to_string(),
                }
            })
            .collect()
    }

    #[tokio::test]
    async fn the_language_model_and_omnivoice_never_share_memory() {
        let tmp = tempfile::tempdir().unwrap();
        let (engine, events) = llm_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        write_wav(&ref_wav);
        let o = engine
            .clone_voice("O", "fr", ModelId::Omnivoice, &ref_wav, Some("ok"), &|_| {})
            .await
            .unwrap();
        let z = engine
            .clone_voice("Z", "fr", ModelId::Zonos3Mini, &ref_wav, None, &|_| {})
            .await
            .unwrap();
        let out = tmp.path().join("o.wav");

        // OmniVoice in memory: a session stops it first.
        engine
            .generate_speech(&o.id, "x", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        let omni = engine.tts.pid().await.unwrap();
        kinds(&events);
        let s = engine.llm_session().await.unwrap();
        assert!(s.endpoint.load_secs.is_some());
        assert_eq!(s.model.id, crate::llm::DEFAULT_LLM_MODEL);
        assert!(!sidecar_alive_soon(omni).await, "OmniVoice stopped");
        assert_eq!(engine.active_model().await, None);
        assert_eq!(
            kinds(&events),
            ["tts-unloaded:llm", "llm-loading", "llm-ready"]
        );
        drop(s);

        // ZONOS3-Mini coexists with it, both ways.
        engine
            .generate_speech(&z.id, "x", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        assert!(engine.llm_loaded().await, "ZONOS did not stop the LLM");
        let s = engine.llm_session().await.unwrap();
        assert_eq!(s.endpoint.load_secs, None, "reused");
        assert!(
            engine.zonos.pid().await.is_some(),
            "the LLM did not stop ZONOS"
        );
        drop(s);
        assert!(kinds(&events).is_empty());

        // OmniVoice again: the LLM goes first.
        let llm_pid = engine.llm.pid().await.unwrap();
        engine
            .generate_speech(&o.id, "x", &out, Default::default(), &|_| {})
            .await
            .unwrap();
        assert!(!engine.llm_loaded().await);
        assert!(!sidecar_alive_soon(llm_pid).await);
        assert_eq!(kinds(&events), ["llm-unloaded:omnivoice"]);

        // A session waits for an OmniVoice request in flight.
        let (e2, oid, out2) = (engine.clone(), o.id.clone(), out.clone());
        let slow = tokio::spawn(async move {
            e2.generate_speech(&oid, "slow", &out2, Default::default(), &|_| {})
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let s = engine.llm_session().await.unwrap();
        assert!(
            slow.await.unwrap().is_ok(),
            "OmniVoice request not cut short"
        );
        assert_eq!(engine.tts.pid().await, None);
        // And an OmniVoice request waits for the session.
        let (e3, oid, out3) = (engine.clone(), o.id.clone(), out.clone());
        let gen_task = tokio::spawn(async move {
            e3.generate_speech(&oid, "x", &out3, Default::default(), &|_| {})
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(
            !gen_task.is_finished(),
            "OmniVoice waits for the LLM request"
        );
        assert!(engine.llm_loaded().await);
        drop(s);
        gen_task.await.unwrap().unwrap();
        assert!(!engine.llm_loaded().await);
        kinds(&events);

        engine.llm_session().await.unwrap();
        engine.shutdown().await;
        assert!(!engine.llm_loaded().await);
        assert_eq!(engine.tts.pid().await, None);
        assert_eq!(engine.zonos.pid().await, None);
        let k = kinds(&events);
        assert_eq!(
            k.last().map(String::as_str),
            Some("llm-unloaded:shutdown"),
            "{k:?}"
        );
    }

    #[tokio::test]
    async fn idle_language_model_is_unloaded_and_reloads_on_demand() {
        let tmp = tempfile::tempdir().unwrap();
        let (engine, events) = llm_engine(tmp.path());
        engine.set_llm_idle_timeout(std::time::Duration::from_millis(300));
        drop(engine.llm_session().await.unwrap());
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        assert!(!engine.llm_loaded().await);
        assert_eq!(
            kinds(&events),
            ["llm-loading", "llm-ready", "llm-unloaded:idle"]
        );
        let s = engine.llm_session().await.unwrap();
        assert!(s.endpoint.load_secs.is_some(), "reloaded");
        drop(s);
        engine.unload_llm(UnloadReason::Requested).await;
        assert_eq!(
            kinds(&events),
            ["llm-loading", "llm-ready", "llm-unloaded:requested"]
        );
        engine.shutdown().await;
    }

    #[tokio::test]
    async fn language_model_install_select_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        // A fake extracted release and a fake model file of the pinned size
        // (sparse: no 7 GB written).
        let rel = tmp.path().join("llama/x/llama-b7");
        std::fs::create_dir_all(&rel).unwrap();
        std::fs::write(rel.join(crate::llm::runtime::server_bin()), b"srv").unwrap();
        std::fs::write(rel.join("libllama.dylib"), b"lib").unwrap();
        let models_dir = tmp.path().join("gguf/sub");
        std::fs::create_dir_all(&models_dir).unwrap();
        let m = &crate::llm::LLM_MODELS[1];
        let f = std::fs::File::create(models_dir.join(m.file_name())).unwrap();
        f.set_len(m.file.size).unwrap();
        let engine = Engine::new(
            &root,
            EngineOptions {
                llama_dir: Some(tmp.path().join("llama")),
                llm_model_dir: Some(tmp.path().join("gguf")),
                ..EngineOptions::default()
            },
        );
        assert!(matches!(
            engine.llm_session().await.err(),
            Some(EngineError::LlmRuntimeMissing)
        ));
        let st = engine.llm_runtime_status().await;
        assert!(!st.installed && st.supported && !st.running);
        assert!(matches!(
            engine.select_llm_model(m.id).await,
            Err(EngineError::LlmModelNotInstalled(_))
        ));
        let events = std::sync::Mutex::new(Vec::new());
        engine
            .install_llm_model(
                m.id,
                &|p| events.lock().unwrap().push(p),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let last = events.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.downloaded_bytes, last.total_bytes);
        assert_eq!(last.total_bytes, Some(6 + m.file.size));
        let st = engine.llm_runtime_status().await;
        assert_eq!((st.installed, st.build.as_deref()), (true, Some("b7")));
        assert!(m.installed_in(&root.join("models")));
        // Hard-linked, not copied.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                std::fs::metadata(m.path_in(&root.join("models")))
                    .unwrap()
                    .nlink(),
                2
            );
        }
        let list = engine.list_llm_models().await;
        let row = list.iter().find(|r| r.id == m.id).unwrap();
        assert!(row.installed && !row.selected && !row.loaded);
        assert_eq!(engine.select_llm_model(m.id).await.unwrap().id, m.id);
        assert_eq!(engine.active_llm_model().id, m.id);
        // Restore: the saved one when installed, else an installed one.
        assert_eq!(engine.restore_llm_model(Some("nope")).id, m.id);
        assert_eq!(
            engine
                .restore_llm_model(Some(crate::llm::DEFAULT_LLM_MODEL))
                .id,
            m.id,
            "the default is not installed"
        );
        engine.remove_llm_model(m.id).await.unwrap();
        assert!(!m.installed_in(&root.join("models")));
        assert!(
            models_dir.join(m.file_name()).exists(),
            "the source is kept"
        );
        engine.remove_llm_model(m.id).await.unwrap();
        assert_eq!(
            engine.restore_llm_model(None).id,
            crate::llm::DEFAULT_LLM_MODEL
        );
        assert!(matches!(
            engine
                .install_llm_model("nope", &|_| {}, &CancellationToken::new())
                .await,
            Err(EngineError::UnknownLlmModel(_))
        ));
    }

    #[test]
    fn residency_events_serialise_like_api_ts() {
        let j = |e: ResidencyEvent| serde_json::to_string(&e).unwrap();
        assert_eq!(
            j(ResidencyEvent::LlmReady {
                model: "m".into(),
                load_secs: 2.5
            }),
            r#"{"kind":"llm-ready","model":"m","loadSecs":2.5}"#
        );
        assert_eq!(
            j(ResidencyEvent::LlmUnloaded {
                model: "m".into(),
                reason: UnloadReason::ModelChanged
            }),
            r#"{"kind":"llm-unloaded","model":"m","reason":"model-changed"}"#
        );
        assert_eq!(
            j(ResidencyEvent::TtsUnloaded {
                model: ModelId::Omnivoice,
                reason: "llm".into()
            }),
            r#"{"kind":"tts-unloaded","model":"omnivoice","reason":"llm"}"#
        );
        assert_eq!(
            j(ResidencyEvent::LlmLoadFailed {
                model: "m".into(),
                error: "e".into()
            }),
            r#"{"kind":"llm-load-failed","model":"m","error":"e"}"#
        );
        let p = LlmModelProgress {
            model: "m".into(),
            downloaded_bytes: Some(1),
            total_bytes: Some(2),
            message: None,
        };
        assert_eq!(
            serde_json::to_string(&p).unwrap(),
            r#"{"model":"m","downloadedBytes":1,"totalBytes":2,"message":null}"#
        );
    }

    async fn sidecar_alive_soon(pid: u32) -> bool {
        for _ in 0..100 {
            if !sidecar_alive(pid) {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        true
    }

    fn sidecar_alive(pid: u32) -> bool {
        crate::testutil::alive(pid)
    }

    #[tokio::test]
    async fn installs_zonos_from_files_already_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let build = crate::zonos::runtime::tests::fake_build(tmp.path());
        let root = tmp.path().join("root");
        let engine = Engine::new(
            &root,
            EngineOptions {
                zonos3_build_dir: Some(build),
                ..Default::default()
            },
        );
        // The weights as a user (or the e2e test) would pre-place them:
        // right sizes, sparse, no manifest. Pinned files need no listing,
        // so nothing touches the network.
        let gguf = root.join("models/zonos3-mini");
        for f in ZONOS3_MINI.pinned {
            let p = gguf.join(f.path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p).unwrap().set_len(f.size).unwrap();
        }
        assert!(!engine.model_installed(ModelId::Zonos3Mini).await);
        let events = std::sync::Mutex::new(Vec::<ModelProgress>::new());
        let cb = |p: ModelProgress| events.lock().unwrap().push(p);
        engine
            .install_model(ModelId::Zonos3Mini, &cb, &CancellationToken::new())
            .await
            .unwrap();
        let weights: u64 = ZONOS3_MINI.pinned.iter().map(|f| f.size).sum();
        let ev = events.lock().unwrap().clone();
        assert!(ev.iter().all(|e| e.model == ModelId::Zonos3Mini));
        assert_eq!(ev[0].downloaded_bytes, Some(0));
        assert_eq!(ev[0].total_bytes, Some(1420 + weights));
        let last = ev.last().unwrap();
        assert_eq!(last.downloaded_bytes, Some(1420 + weights));
        assert_eq!(last.total_bytes, Some(1420 + weights));
        assert!(
            ev.windows(2)
                .all(|w| w[0].downloaded_bytes <= w[1].downloaded_bytes)
        );
        let server = format!("zonos3-server{}", std::env::consts::EXE_SUFFIX);
        assert!(
            ev.iter()
                .any(|e| e.message.as_deref() == Some(server.as_str()))
        );
        assert!(engine.model_installed(ModelId::Zonos3Mini).await);
        let listed = engine.list_models().await;
        assert_eq!(
            listed
                .iter()
                .take(2)
                .map(|m| (m.id, m.installed))
                .collect::<Vec<_>>(),
            vec![(ModelId::Omnivoice, false), (ModelId::Zonos3Mini, true)]
        );
        // Again: nothing to do, one event at 100 %.
        events.lock().unwrap().clear();
        engine
            .install_model(ModelId::Zonos3Mini, &cb, &CancellationToken::new())
            .await
            .unwrap();
        let ev = events.lock().unwrap().clone();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].downloaded_bytes, ev[0].total_bytes);

        let stt = engine.stt.active();
        let path = stt.path_in(engine.stt.models_root());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path)
            .unwrap()
            .set_len(stt.bytes)
            .unwrap();
        place_speaker_model(&engine);
        place_sortformer(&engine);
        let steps = std::sync::Mutex::new(Vec::new());
        engine
            .run_setup(
                &|p| steps.lock().unwrap().push((p.step, p.status)),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            *steps.lock().unwrap(),
            [
                (SetupStep::VoiceModel, StepStatus::Done),
                (SetupStep::WhisperModel, StepStatus::Done),
                (SetupStep::SpeakerModel, StepStatus::Done),
                (SetupStep::DiarizerModel, StepStatus::Done)
            ]
        );
        let status = engine.setup_status().await;
        assert!(status.setup_complete());
        assert!(status.speaker_model_ready);
        // Installed where voice isolation looks for it.
        assert!(status.diarizer_model_ready);
        assert!(engine.sortformer_installed().await);
        assert!(!status.python_env_ready && !status.omnivoice_model_ready);
    }

    /// The speaker model's files as a finished download would leave them
    /// (right sizes, sparse): `installed()` checks sizes only.
    fn place_speaker_model(engine: &Engine) {
        let sp = engine.speaker();
        let spec = sp.spec().unwrap();
        let dir = sp.models_dir().join(spec.id);
        std::fs::create_dir_all(&dir).unwrap();
        for f in spec.files {
            std::fs::File::create(dir.join(f.file.path))
                .unwrap()
                .set_len(f.file.size)
                .unwrap();
        }
    }

    /// Sortformer's file as a finished download leaves it (right size,
    /// sparse): `installed()` checks the size only.
    fn place_sortformer(engine: &Engine) {
        let p = crate::isolate::sortformer::path(&engine.models_root());
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::File::create(p)
            .unwrap()
            .set_len(crate::isolate::sortformer::FILE.size)
            .unwrap();
    }

    /// The diarizer (Sortformer) is optional too: its failure shows on its
    /// step, after the speaker model's success, and setup succeeds; once
    /// it is there it is "already installed".
    #[tokio::test]
    async fn a_failed_diarizer_does_not_fail_setup() {
        let tmp = tempfile::tempdir().unwrap();
        let build = crate::zonos::runtime::tests::fake_build(tmp.path());
        let root = tmp.path().join("root");
        let engine = Engine::new(
            &root,
            EngineOptions {
                zonos3_build_dir: Some(build),
                ..Default::default()
            },
        );
        let gguf = root.join("models/zonos3-mini");
        for f in ZONOS3_MINI.pinned {
            let p = gguf.join(f.path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p).unwrap().set_len(f.size).unwrap();
        }
        let stt = engine.stt.active();
        let path = stt.path_in(engine.stt.models_root());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path)
            .unwrap()
            .set_len(stt.bytes)
            .unwrap();
        place_speaker_model(&engine);
        // The diarizer's folder cannot be created (a file is in the way):
        // the download fails at once, without the network.
        let dir = engine.models_root().join(crate::isolate::sortformer::DIR);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        std::fs::write(&dir, b"in the way").unwrap();
        let before = engine.setup_status().await;
        assert!(before.speaker_model_ready && !before.diarizer_model_ready);
        let steps = std::sync::Mutex::new(Vec::new());
        engine
            .run_setup_with(
                ModelId::Zonos3Mini,
                &|p| steps.lock().unwrap().push((p.step, p.status)),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let steps = steps.lock().unwrap().clone();
        assert!(steps.contains(&(SetupStep::SpeakerModel, StepStatus::Done)));
        assert_eq!(
            steps.last(),
            Some(&(SetupStep::DiarizerModel, StepStatus::Error))
        );
        let status = engine.setup_status().await;
        assert!(status.setup_complete());
        assert!(!status.diarizer_model_ready);
        std::fs::remove_file(&dir).unwrap();
        place_sortformer(&engine);
        let after = engine.setup_status().await;
        assert!(after.diarizer_model_ready);
        assert!(after.plan(ModelId::Zonos3Mini).is_empty());
    }

    /// The wizard's speech-to-text pick: installed in place of the default
    /// on a machine with none (seen by the size its download starts with;
    /// cancelled there, so nothing reaches the network); refused when the
    /// registry lacks it; ignored once a model is installed.
    #[tokio::test]
    async fn setup_installs_the_chosen_speech_to_text_model_on_a_fresh_machine() {
        let tmp = tempfile::tempdir().unwrap();
        let build = crate::zonos::runtime::tests::fake_build(tmp.path());
        let root = tmp.path().join("root");
        let engine = Engine::new(
            &root,
            EngineOptions {
                zonos3_build_dir: Some(build),
                ..Default::default()
            },
        );
        let gguf = root.join("models/zonos3-mini");
        for f in ZONOS3_MINI.pinned {
            let p = gguf.join(f.path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p).unwrap().set_len(f.size).unwrap();
        }
        place_speaker_model(&engine);
        place_sortformer(&engine);

        // Unknown: refused before any step.
        let events = std::sync::Mutex::new(Vec::new());
        let r = engine
            .run_setup_choosing(
                ModelId::Zonos3Mini,
                Some("whisper-nope"),
                &|p| events.lock().unwrap().push(p.step),
                &CancellationToken::new(),
            )
            .await;
        assert!(matches!(r, Err(EngineError::UnknownSttModel(_))), "{r:?}");
        assert!(events.lock().unwrap().is_empty());

        let chosen = crate::stt::stt_model("whisper-base").unwrap();
        let token = CancellationToken::new();
        let seen = std::sync::Mutex::new(None);
        let r = engine
            .run_setup_choosing(
                ModelId::Zonos3Mini,
                Some(chosen.id),
                &|p| {
                    if p.step == SetupStep::WhisperModel
                        && p.status == StepStatus::Running
                        && let Some(t) = p.total_bytes
                    {
                        seen.lock().unwrap().get_or_insert(t);
                        token.cancel();
                    }
                },
                &token,
            )
            .await;
        assert!(r.is_err());
        assert_eq!(*seen.lock().unwrap(), Some(chosen.file.size));

        // A model installed (the default): the pick changes nothing.
        let active = engine.stt.active();
        let path = active.path_in(engine.stt.models_root());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path)
            .unwrap()
            .set_len(active.bytes)
            .unwrap();
        engine
            .run_setup_choosing(
                ModelId::Zonos3Mini,
                Some(chosen.id),
                &|_| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(engine.active_stt_model().id, active.id);
        assert!(!chosen.installed_in(engine.stt.models_root()));
        assert_eq!(
            SetupStatus::stt_choice(Some(chosen.id), true).unwrap(),
            None
        );
        assert_eq!(
            SetupStatus::stt_choice(Some(chosen.id), false).unwrap(),
            Some(chosen)
        );
        assert_eq!(SetupStatus::stt_choice(None, false).unwrap(), None);
    }

    /// The speaker model is optional: when it cannot be installed, its step
    /// shows the error and setup still succeeds (the two essential models
    /// are there); the next run tries it again, and once it is there it is
    /// "already installed".
    #[tokio::test]
    async fn a_failed_speaker_model_does_not_fail_setup() {
        let tmp = tempfile::tempdir().unwrap();
        let build = crate::zonos::runtime::tests::fake_build(tmp.path());
        let root = tmp.path().join("root");
        let engine = Engine::new(
            &root,
            EngineOptions {
                zonos3_build_dir: Some(build),
                ..Default::default()
            },
        );
        let gguf = root.join("models/zonos3-mini");
        for f in ZONOS3_MINI.pinned {
            let p = gguf.join(f.path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::File::create(&p).unwrap().set_len(f.size).unwrap();
        }
        let stt = engine.stt.active();
        let path = stt.path_in(engine.stt.models_root());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(path)
            .unwrap()
            .set_len(stt.bytes)
            .unwrap();
        // The speaker models' folder cannot be created (a file is in the
        // way): the download fails at once, without the network.
        let speaker_dir = engine.speaker().models_dir();
        std::fs::create_dir_all(speaker_dir.parent().unwrap()).unwrap();
        std::fs::write(&speaker_dir, b"in the way").unwrap();
        // The diarizer is there: this test is about the speaker model.
        place_sortformer(&engine);
        let before = engine.setup_status().await;
        assert!(!before.speaker_model_ready);
        assert_eq!(
            before.plan(ModelId::Zonos3Mini),
            [
                (SetupStep::VoiceModel, Some(ModelId::Zonos3Mini)),
                (SetupStep::SpeakerModel, None)
            ]
        );
        let steps = std::sync::Mutex::new(Vec::new());
        engine
            .run_setup_with(
                ModelId::Zonos3Mini,
                &|p| steps.lock().unwrap().push((p.step, p.status)),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let steps = steps.lock().unwrap().clone();
        assert!(steps.contains(&(SetupStep::VoiceModel, StepStatus::Done)));
        assert_eq!(
            steps.last(),
            Some(&(SetupStep::SpeakerModel, StepStatus::Error))
        );
        let status = engine.setup_status().await;
        assert!(status.setup_complete());
        assert!(!status.speaker_model_ready);
        // Retry once the way is clear: already installed.
        std::fs::remove_file(&speaker_dir).unwrap();
        place_speaker_model(&engine);
        let after = engine.setup_status().await;
        assert!(after.speaker_model_ready);
        assert!(after.plan(ModelId::Zonos3Mini).is_empty());
    }

    /// An essential step's failure still stops setup with its error.
    #[tokio::test]
    async fn a_failed_voice_model_fails_setup() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        // No ZONOS3-Mini build directory: its runtime cannot be installed.
        let engine = Engine::new(
            &root,
            EngineOptions {
                zonos3_build_dir: Some(tmp.path().join("missing-build")),
                ..Default::default()
            },
        );
        let steps = std::sync::Mutex::new(Vec::new());
        let r = engine
            .run_setup_with(
                ModelId::Zonos3Mini,
                &|p| steps.lock().unwrap().push((p.step, p.status)),
                &CancellationToken::new(),
            )
            .await;
        assert!(r.is_err());
        let steps = steps.lock().unwrap().clone();
        assert!(steps.contains(&(SetupStep::VoiceModel, StepStatus::Error)));
        // Nothing after it ran.
        assert!(!steps.contains(&(SetupStep::WhisperModel, StepStatus::Running)));
        assert!(!steps.contains(&(SetupStep::SpeakerModel, StepStatus::Running)));
        assert!(!steps.contains(&(SetupStep::DiarizerModel, StepStatus::Running)));
    }

    /// A fresh machine gets the first voice model (ZONOS3-Mini), the
    /// speech-to-text default and the speaker model; an existing one,
    /// nothing it has not.
    #[test]
    fn the_setup_plan_changes_only_fresh_machines() {
        let zonos = crate::first_voice::default_voices().model();
        assert_eq!(zonos, ModelId::Zonos3Mini);
        let fresh = SetupStatus {
            zonos_model_ready: false,
            python_env_ready: false,
            omnivoice_model_ready: false,
            whisper_model_ready: false,
            voice_ready: false,
            voice_count: 0,
            voice_model_ready: false,
            speaker_model_ready: false,
            diarizer_model_ready: false,
        };
        // Four steps on a fresh machine, in the install page's order.
        assert_eq!(
            fresh.plan(zonos),
            [
                (SetupStep::VoiceModel, Some(zonos)),
                (SetupStep::WhisperModel, None),
                (SetupStep::SpeakerModel, None),
                (SetupStep::DiarizerModel, None)
            ]
        );
        // The fallback the install page offers.
        let kokoro = crate::first_voice::fallback().model();
        assert_eq!(fresh.plan(kokoro)[0], (SetupStep::VoiceModel, Some(kokoro)));
        // The sizes the install page adds up: ZONOS3-Mini (runtime and
        // weights), Qwen3-ASR, CAM++ (29.6 MB).
        let speaker = crate::speaker::models::ALL[0].download_bytes();
        assert_eq!(speaker, 29_596_979);
        let stt = crate::stt::default_stt_model().file.size;
        // Sortformer Q8_0 (139.3 MB), the pinned file.
        let diarizer = crate::isolate::sortformer::FILE.size;
        assert_eq!(diarizer, 139_310_336);
        let total = zonos.install_bytes() + stt + speaker + diarizer;
        assert!(
            zonos.install_bytes() > 1_000_000_000,
            "{}",
            zonos.install_bytes()
        );
        assert!(total > zonos.install_bytes() + speaker + diarizer);
        let existing = SetupStatus {
            zonos_model_ready: true,
            voice_model_ready: true,
            whisper_model_ready: true,
            speaker_model_ready: true,
            diarizer_model_ready: true,
            voice_count: 3,
            ..fresh
        };
        assert!(existing.plan(zonos).is_empty());
        assert!(existing.setup_complete());
        // An older installation without the speaker model: only it.
        let older = SetupStatus {
            speaker_model_ready: false,
            ..existing
        };
        assert_eq!(older.plan(zonos), [(SetupStep::SpeakerModel, None)]);
        assert!(older.setup_complete());
        // One without Sortformer: only it, and it is still complete.
        let no_diarizer = SetupStatus {
            diarizer_model_ready: false,
            ..existing
        };
        assert_eq!(no_diarizer.plan(zonos), [(SetupStep::DiarizerModel, None)]);
        assert!(no_diarizer.setup_complete());
        // OmniVoice alone is a voice model too: no voice model installed.
        let omni = SetupStatus {
            python_env_ready: true,
            omnivoice_model_ready: true,
            voice_model_ready: true,
            speaker_model_ready: true,
            diarizer_model_ready: true,
            ..fresh
        };
        assert_eq!(omni.plan(zonos), [(SetupStep::WhisperModel, None)]);
    }

    #[tokio::test]
    async fn legacy_language_keyed_api_still_works() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let ref_wav = tmp.path().join("ref.wav");
        assert!(!engine.status(Some("fr")).await.voice_ready);
        let info = engine
            .create_voice_from_recording("fr", &ref_wav, vec![], "Bonjour.", &|_| {})
            .await
            .unwrap();
        assert_eq!(info.ref_text, "Bonjour.");
        let s = engine.status(Some("fr")).await;
        assert!(s.voice_ready);
        assert!(!engine.status(Some("en")).await.voice_ready);
        assert_eq!(engine.voice_meta("fr").await.unwrap().language, "fr");
        // Re-creating replaces it.
        engine
            .create_voice("fr", &ref_wav, "Salut.", &|_| {})
            .await
            .unwrap();
        assert_eq!(engine.voice_meta("fr").await.unwrap().ref_text, "Salut.");
        engine
            .generate(
                "fr",
                "x",
                &tmp.path().join("o.wav"),
                Default::default(),
                &|_| {},
            )
            .await
            .unwrap();
        assert!(matches!(
            engine
                .generate(
                    "en",
                    "x",
                    &tmp.path().join("o.wav"),
                    Default::default(),
                    &|_| {}
                )
                .await,
            Err(EngineError::VoiceMissing(_))
        ));
        engine.delete_voice("fr").await.unwrap();
        assert!(!engine.status(Some("fr")).await.voice_ready);
        assert!(engine.voice_profile_path("../x").is_err());
    }

    #[tokio::test]
    async fn manifest_model_preset_voice_generate_and_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let mut engine = Engine::new(tmp.path(), EngineOptions::default());
        let host = tmp.path().join("host.py");
        std::fs::write(&host, crate::tts_models::HOST_PY).unwrap();
        let adapter = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_tts_adapter.py");
        let kokoro = ModelId::from_static("kokoro");
        engine.use_test_tts_program(
            kokoro,
            crate::testutil::PYTHON.into(),
            vec!["-I".into(), "-B".into(), host.into(), adapter.into()],
        );
        let py = engine.python_tts(kokoro).unwrap();
        std::fs::create_dir_all(py.model_dir()).unwrap();
        std::fs::create_dir_all(py.env_dir()).unwrap();
        // Kokoro does not clone; its presets become voices without consent.
        let ref_wav = tmp.path().join("r.wav");
        let err = engine
            .clone_voice("X", "fr", kokoro, &ref_wav, None, &|_| {})
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::CloningUnsupported(_)), "{err:?}");
        assert!(matches!(
            engine.add_preset_voice(kokoro, "nope", None, None).await,
            Err(EngineError::UnknownPreset(..))
        ));
        let v = engine
            .add_preset_voice(kokoro, "ff_siwis", None, None)
            .await
            .unwrap();
        assert_eq!((v.name.as_str(), v.language.as_str()), ("Siwis", "fr"));
        assert!(matches!(v.source, Some(ReferenceSource::Preset(ref p)) if p.preset == "ff_siwis"));
        let json =
            std::fs::read_to_string(tmp.path().join("voices").join(&v.id).join("voice.json"))
                .unwrap();
        assert!(
            json.contains("\"model\": \"kokoro\"") && json.contains("\"kind\": \"preset\""),
            "{json}"
        );
        let out = tmp.path().join("o.wav");
        let info = engine
            .generate_speech(&v.id, "Bonjour", &out, GenerateOptions::default(), &|_| {})
            .await
            .unwrap();
        assert_eq!(info.model, kokoro);
        assert_eq!(engine.active_model().await, Some(kokoro));
        let preview = engine
            .preview_preset(kokoro, "ff_siwis", None, &|_| {})
            .await
            .unwrap();
        assert!(preview.starts_with(tmp.path().join("cache").join("presets")) && preview.is_file());
        // Removal: process gone, files and environment deleted, the voice kept.
        assert!(py.pid().await.is_some());
        engine.remove_model(kokoro).await.unwrap();
        assert_eq!(py.pid().await, None);
        assert!(!py.model_dir().exists() && !py.env_dir().exists());
        assert!(engine.voice(&v.id).await.is_some());
        assert!(matches!(
            engine.remove_model(ModelId::Omnivoice).await,
            Err(EngineError::NotRemovable(_))
        ));
    }

    /// A runtime of audio.cpp recorded as installed (a local build's
    /// record), so that an install is about the model files alone.
    fn recorded_audiocpp_runtime(root: &Path) {
        let rt = root.join("runtimes").join("audiocpp");
        std::fs::create_dir_all(&rt).unwrap();
        std::fs::write(rt.join(crate::audiocpp::server_bin()), b"").unwrap();
        std::fs::write(
            rt.join(".runtime.json"),
            br#"{"version":"local","backend":"vulkan","source":"test","bytes":0}"#,
        )
        .unwrap();
    }

    /// Without a local folder, or with one that does not hold the file, the
    /// audio.cpp install places nothing (the download is left to the store).
    #[tokio::test]
    async fn an_audiocpp_entry_takes_no_local_file_it_cannot_find() {
        let tmp = tempfile::tempdir().unwrap();
        let empty = tmp.path().join("local");
        std::fs::create_dir_all(&empty).unwrap();
        let model = ModelId::from_static("voxcpm2");
        let spec = crate::models::audiocpp_spec(model).unwrap();
        for dir in [None, Some(empty)] {
            let engine = Engine::new(
                tmp.path().join("root"),
                EngineOptions {
                    tts_model_dir: dir,
                    ..EngineOptions::default()
                },
            );
            engine
                .place_local_audiocpp_files(
                    model,
                    spec,
                    0,
                    &|_, _, _| {},
                    &CancellationToken::new(),
                )
                .await
                .unwrap();
            assert!(!engine.models.dir(spec).exists());
        }
    }

    /// VoxCPM2 installed through the engine from a local copy of its file,
    /// hash checked, nothing downloaded. Set `CLONE_STUDIO_TTS_MODEL_DIR` to
    /// a folder holding `voxcpm2-q8_0.gguf`; the file is copied (or linked)
    /// into a temporary root (`TMP` names where: 3 GB).
    #[tokio::test]
    #[ignore]
    async fn voxcpm2_installs_from_a_local_file() {
        let dir = std::env::var_os("CLONE_STUDIO_TTS_MODEL_DIR")
            .expect("CLONE_STUDIO_TTS_MODEL_DIR names the folder of the file");
        let tmp = tempfile::tempdir().unwrap();
        recorded_audiocpp_runtime(tmp.path());
        let engine = Engine::new(
            tmp.path(),
            EngineOptions {
                tts_model_dir: Some(dir.into()),
                ..EngineOptions::default()
            },
        );
        let model = ModelId::from_static("voxcpm2");
        assert!(!engine.model_installed(model).await);
        let messages = std::sync::Mutex::new(Vec::new());
        let progress = |p: ModelProgress| {
            if let Some(m) = p.message {
                messages.lock().unwrap().push(m);
            }
        };
        let started = std::time::Instant::now();
        engine
            .install_model(model, &progress, &CancellationToken::new())
            .await
            .unwrap();
        assert!(engine.model_installed(model).await);
        let spec = crate::models::audiocpp_spec(model).unwrap();
        let file = engine.models.dir(spec).join("voxcpm2-q8_0.gguf");
        assert_eq!(std::fs::metadata(&file).unwrap().len(), 2_955_007_488);
        assert!(
            messages
                .lock()
                .unwrap()
                .iter()
                .any(|m| m == "copying voxcpm2-q8_0.gguf")
        );
        eprintln!(
            "voxcpm2 placed from the local folder in {:.1} s",
            started.elapsed().as_secs_f64()
        );
    }

    /// Qwen3-TTS (audio.cpp) installed through the engine from local files,
    /// its two voices of a language made as an install makes them, then one
    /// sentence spoken with each by the real server. Set
    /// `CLONE_STUDIO_TTS_MODEL_DIR` (a folder holding the GGUF) and
    /// `CLONE_STUDIO_AUDIOCPP_BUILD` (a runtime laid out as a release);
    /// `CLONE_STUDIO_SMOKE_LANG` picks the language (default `de`); `TMP`
    /// names where the temporary root goes (2 GB, linked when it can).
    /// Nobody listens: lengths only.
    #[tokio::test]
    #[ignore]
    async fn qwen3_tts_install_makes_and_speaks_its_reference_voices() {
        let dir = std::env::var_os("CLONE_STUDIO_TTS_MODEL_DIR")
            .expect("CLONE_STUDIO_TTS_MODEL_DIR names the folder of the file");
        let lang = std::env::var("CLONE_STUDIO_SMOKE_LANG").unwrap_or_else(|_| "de".into());
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(
            tmp.path(),
            EngineOptions {
                tts_model_dir: Some(dir.into()),
                ..EngineOptions::default()
            },
        );
        let model: ModelId = "qwen3-tts-audiocpp".parse().unwrap();
        engine
            .install_model(model, &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        let started = std::time::Instant::now();
        let r = engine.add_reference_voices(model, &lang, &|_| {}).await;
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        assert_eq!(r.created.len(), 2);
        eprintln!(
            "two voices made in {:.2} s",
            started.elapsed().as_secs_f64()
        );
        for v in &r.created {
            let out = tmp.path().join(format!("{}.wav", v.id));
            let info = engine
                .generate_speech(
                    &v.id,
                    crate::tts_models::sample_text(&lang),
                    &out,
                    GenerateOptions::default(),
                    &|_| {},
                )
                .await
                .unwrap();
            eprintln!(
                "{} {}: {:.1} s of speech in {:.1} s",
                v.language, v.name, info.duration_secs, info.elapsed_secs
            );
            assert!(info.duration_secs > 1.0);
        }
        engine.shutdown().await;
    }

    /// An install's own voices: the woman's and the man's of the language,
    /// cloned from the shipped recordings by the model's engine (audio.cpp
    /// keeps the reference and its transcript: no server is started), once,
    /// never over a voice of the user's nor a name in use.
    #[tokio::test]
    async fn an_install_makes_the_reference_voices_of_the_language() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = fake_engine(tmp.path());
        let qwen: ModelId = "qwen3-tts-audiocpp".parse().unwrap();
        let names: std::sync::Mutex<Vec<String>> = Default::default();
        let progress = |n: &str| names.lock().unwrap().push(n.to_string());
        let r = engine.add_reference_voices(qwen, "fr-FR", &progress).await;
        assert!(r.failed.is_empty(), "{:?}", r.failed);
        let made: Vec<(&str, &str)> = r
            .created
            .iter()
            .map(|v| (v.name.as_str(), v.language.as_str()))
            .collect();
        assert_eq!(
            made,
            [
                ("Voix féminine (français)", "fr"),
                ("Voix masculine (français)", "fr")
            ]
        );
        assert_eq!(names.lock().unwrap().len(), 2);
        let f = &r.created[0];
        assert!(matches!(&f.source, Some(ReferenceSource::Preset(p)) if p.preset == "fr_female"));
        assert_eq!(
            f.ref_text,
            crate::reference_voices::get("fr_f").unwrap().text
        );
        assert_eq!(f.ref_text_source, RefTextSource::Confirmed);
        let dir = tmp.path().join("voices").join(&f.id);
        assert!(dir.join("voice.wav").is_file());
        // Once: a second install creates nothing.
        let again = engine.add_reference_voices(qwen, "fr", &|_| {}).await;
        assert!(again.created.is_empty() && again.failed.is_empty());
        // No recording for the language, or a model whose voices are its
        // own: nothing.
        assert!(
            engine
                .add_reference_voices(qwen, "ru", &|_| {})
                .await
                .created
                .is_empty()
        );
        let kokoro: ModelId = "kokoro".parse().unwrap();
        assert!(
            engine
                .add_reference_voices(kokoro, "fr", &|_| {})
                .await
                .created
                .is_empty()
        );

        // A preset already adopted is not made again; the other is.
        engine
            .add_preset_voice(qwen, "es_male", Some("Bob"), None)
            .await
            .unwrap();
        let es = engine.add_reference_voices(qwen, "es", &|_| {}).await;
        assert_eq!(es.created.len(), 1);
        assert!(
            matches!(&es.created[0].source, Some(ReferenceSource::Preset(p)) if p.preset == "es_female")
        );

        // A name the model's voices already use is never overwritten.
        engine
            .add_preset_voice(qwen, "de_female", Some("Female voice (English)"), None)
            .await
            .unwrap();
        let en = engine.add_reference_voices(qwen, "en", &|_| {}).await;
        assert_eq!(en.created.len(), 1);
        assert_eq!(en.created[0].name, "Male voice (English)");

        // A voice of the user's in the language: nothing is added.
        let staging = engine.voices.stage(None).await.unwrap();
        std::fs::write(staging.profile_path(qwen), b"RIFF").unwrap();
        let own = VoiceMeta {
            id: staging.id.clone(),
            name: "Alice".into(),
            language: "it".into(),
            model: qwen,
            ref_text: "Ciao.".into(),
            ref_text_source: RefTextSource::Confirmed,
            created_unix: 1,
            engine: qwen.engine_tag().to_string(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        };
        engine.voices.commit(staging, &own).await.unwrap();
        assert!(
            engine
                .add_reference_voices(qwen, "it", &|_| {})
                .await
                .created
                .is_empty()
        );
    }
}

/// See [`Engine::set_install_preferences`].
#[derive(Debug, Clone, Default)]
struct InstallPrefs {
    languages: Vec<String>,
    hf_token: Option<String>,
}

/// [`Engine::planned_selection`], pure. A model not split by language
/// keeps every language; one that is gets at least one (English when it
/// has it, else its first).
pub fn plan_selection(
    m: &crate::tts_models::Manifest,
    installed: Option<&crate::tts_models::Selection>,
    preferred: &[String],
    extra: &[String],
    token: bool,
) -> crate::tts_models::Selection {
    let have = m.component_languages();
    let base = |l: &str| l.split(['-', '_']).next().unwrap_or("").to_string();
    let mut langs: Vec<String> = if have.is_empty() {
        m.capabilities.languages.clone()
    } else {
        installed
            .map(|s| s.languages.clone())
            .unwrap_or_default()
            .into_iter()
            .chain(preferred.iter().map(|l| base(l)))
            .chain(extra.iter().map(|l| base(l)))
            .filter(|l| have.contains(l))
            .collect()
    };
    if langs.is_empty() {
        langs.push(
            have.iter()
                .find(|l| *l == "en")
                .or(have.first())
                .cloned()
                .unwrap_or_default(),
        );
    }
    let cloning = m.capabilities.clones
        && (installed.is_some_and(|s| s.cloning) || !m.cloning_gated() || token);
    crate::tts_models::Selection::new(langs, cloning)
}

/// [`Engine::install_plan`].
#[derive(Debug, Clone, PartialEq)]
pub struct InstallPlan {
    pub installed: Option<crate::tts_models::Selection>,
    pub next: crate::tts_models::Selection,
    /// What the next install downloads (0: nothing new).
    pub bytes: u64,
    /// What it would download with the cloning parts (a token set).
    pub cloning_bytes: u64,
}

/// A short, stable name for a cached line: the first bytes of its SHA-256.
fn line_tag(line: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(line.as_bytes())[..6]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
