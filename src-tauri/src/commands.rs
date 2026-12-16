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

//! The commands of `src/lib/api.ts`, one handler each, in the same order.
//! Every cs-audio call and every file write runs on a blocking thread.

use cs_audio::{AudioEngine, AudioError, Clip, DeviceInfo, Level};
use cs_engine::{AudioFileInfo, CleanerInfo, FileSource, FileStatus, Provenance, ReferenceSource};
use cs_engine::{
    CancellationToken, CloneTarget, EngineError, GenerateOptions, ImportProgress, ModelId,
    ModelInfo, ModelProgress, RefText, SetupProgress, SttModelInfo, SttModelProgress,
    Transcription, VideoSource, VoiceMeta, VoiceProgress, VoiceStage, WHISPER_SAMPLE_RATE,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::artifacts::{self, AppPaths, Artifacts};
use crate::clips::{
    self, AUTO_STOP_WAIT, CleanedReference, ClipInfo, ClipStore, EndKind, ImportedReference,
    ReferenceVersion, Slot, Source,
};
use crate::error::{Error, Result};
use crate::generated::{self, GeneratedClip};
use crate::settings::{self, Settings, SettingsView};
use crate::state::AppState;
use crate::voices::{self, ReferenceText, Voice};

pub const EV_SETUP_PROGRESS: &str = "setup://progress";
pub const EV_LEVEL: &str = "audio://level";
pub const EV_RECORDING_ENDED: &str = "audio://recording-ended";
pub const EV_PLAYBACK_ENDED: &str = "audio://playback-ended";
pub const EV_VOICE_PROGRESS: &str = "voice://progress";
pub const EV_IMPORT_PROGRESS: &str = "import://progress";
pub const EV_VOICE_MODELS_CHANGED: &str = "voice-models://changed";
pub const EV_MODEL_PROGRESS: &str = "model://progress";
pub const EV_STT_MODEL_PROGRESS: &str = "stt-model://progress";
pub const EV_CLEAN_PROGRESS: &str = "clean://progress";
pub const EV_CLEANER_PROGRESS: &str = "cleaner://progress";
/// `RuntimeProgress` in api.ts: a shared runtime downloading outside a
/// model's install (audio.cpp at launch, or another build chosen).
pub const EV_RUNTIME_PROGRESS: &str = "runtime://progress";
/// `RuntimeInfo[]` in api.ts, when such an install starts, ends or fails.
pub const EV_RUNTIMES_CHANGED: &str = "runtimes://changed";

/// Generation options: nothing set, so the engine applies the model's own
/// parameters (`cs_engine::model_params`: OmniVoice's profile, fast by
/// default), the same for every use.
pub(crate) fn speech_options() -> GenerateOptions {
    GenerateOptions::default()
}

// ---------------------------------------------------------------- helpers

pub(crate) fn emit<S: Serialize + Clone>(app: &AppHandle, event: &str, payload: S) {
    if let Err(e) = app.emit(event, payload) {
        log::warn!("could not emit {event}: {e}");
    }
}

pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| Error::Internal(format!("background task failed: {e}")))
}

fn check_language(language: &str) -> Result<()> {
    if voices::valid_language(language) {
        Ok(())
    } else {
        Err(Error::InvalidLanguage(language.to_string()))
    }
}

/// Applies `change` and saves; memory is updated only if the save worked.
pub(crate) async fn update_settings(
    state: &AppState,
    change: impl FnOnce(&mut Settings),
) -> Result<()> {
    let mut current = state.settings.lock().await;
    let mut next = current.clone();
    change(&mut next);
    if next == *current {
        return Ok(());
    }
    let path = state.settings_path.clone();
    let copy = next.clone();
    blocking(move || settings::save(&path, &copy).map_err(|e| Error::io(path, e))).await??;
    *current = next;
    state.settings_revision.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

/// The voice the studio will most likely speak with next: the last one used
/// if it still exists, else the newest (`voices` is newest first), which is
/// also the voice the UI selects then. `None` without any voice.
fn voice_to_preload<'a>(last_voice_id: Option<&str>, voices: &'a [VoiceMeta]) -> Option<&'a str> {
    last_voice_id
        .and_then(|last| voices.iter().find(|v| v.id == last))
        .or_else(|| voices.first())
        .map(|v| v.id.as_str())
}

/// Loads the model of one voice in the background, so the first generation
/// does not pay for it: `voice_id`, or else the voice of `voice_to_preload`.
/// Only that voice's model is loaded (the engine keeps one in memory), so a
/// user of ZONOS3-Mini voices never loads OmniVoice. A failure here is only
/// logged: the next real request reports it.
pub fn preload_in_background(app: &AppHandle, voice_id: Option<String>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let id = match voice_id {
            Some(id) => id,
            None => {
                let last = state.settings.lock().await.last_voice_id.clone();
                let voices = state.engine.list_voices().await;
                match voice_to_preload(last.as_deref(), &voices) {
                    Some(id) => id.to_string(),
                    None => return,
                }
            }
        };
        // Setup not finished, or ZONOS3-Mini removed: nothing to load, and
        // no reason to unload the model in memory.
        if let Some(voice) = state.engine.voice(&id).await
            && !state.engine.model_installed(voice.model).await
        {
            log::info!(
                "not preloading voice {id}: {} is not installed",
                voice.model
            );
            return;
        }
        match state.engine.preload_voice(&id, &|_| {}).await {
            Ok(model) if model.kind() == cs_engine::tts_models::EngineKind::OmnivoiceSidecar => {
                if let Some(info) = state.engine.load_info() {
                    log::info!(
                        "OmniVoice ready for voice {id} on {} ({}), loaded in {:.1} s",
                        info.device,
                        info.dtype,
                        info.load_secs
                    )
                }
            }
            Ok(model) => log::info!("{} ready for voice {id}", model.display_name()),
            Err(cs_engine::EngineError::StoppedWhileStarting) => {
                log::info!(
                    "preloading the model of voice {id} stopped: the engine is shutting down"
                )
            }
            Err(e) => log::warn!("preloading the model of voice {id} failed: {e}"),
        }
    });
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Direction {
    Input,
    Output,
}

/// Runs `op` on the saved device and, if that device is gone, on the system
/// default. The flag says the saved id was stale.
fn with_fallback<T>(
    saved: Option<&str>,
    op: impl Fn(Option<&str>) -> cs_audio::Result<T>,
) -> (cs_audio::Result<T>, bool) {
    match op(saved) {
        Err(AudioError::DeviceNotFound(id)) if saved.is_some() => {
            log::info!("audio device {id} is gone, using the system default");
            (op(None), true)
        }
        r => (r, false),
    }
}

/// Runs an audio operation on the selected device of `dir` off the async
/// threads: the user's choice, unless the session fell back from it
/// (`device_fallback`), else the system default. A chosen device that is
/// not listed any more is not forgotten: the session falls back to the
/// default and comes back to it once it works again.
pub(crate) async fn on_device<T: Send + 'static>(
    state: &AppState,
    dir: Direction,
    op: impl Fn(&AudioEngine, Option<&str>) -> cs_audio::Result<T> + Send + 'static,
) -> Result<T> {
    let saved = {
        let s = state.settings.lock().await;
        match dir {
            Direction::Input => s.input_device_id.clone(),
            Direction::Output => s.output_device_id.clone(),
        }
    };
    let audio = state.audio.clone();
    let lookup = state.device_fallback.effective(dir, saved);
    let tried = lookup.clone();
    let (result, stale) =
        blocking(move || with_fallback(lookup.as_deref(), |id| op(&audio, id))).await?;
    if stale && let Some(id) = tried {
        state.device_fallback.missing(dir, &id);
    }
    Ok(result?)
}

pub(crate) fn level_emitter(app: &AppHandle) -> impl Fn(Level) + Send + 'static {
    let app = app.clone();
    move |level| emit(&app, EV_LEVEL, level)
}

/// Resolves once playback has started, with the playback's id;
/// `audio://playback-ended` follows. `source` is tracked so that deleting a
/// generated audio can stop it.
pub(crate) async fn play(
    state: &AppState,
    app: &AppHandle,
    clip: Clip,
    source: Source,
) -> Result<u64> {
    play_with_track(state, app, clip, source, None).await
}

tokio::task_local! {
    /// Where the next clip played from this task starts, in seconds: a
    /// stage player sought while idle starts there. Scoped to the task
    /// that asks ([`play_from`]), so another caller's playback never
    /// inherits it, whatever path its clip takes to [`play_with_track`].
    static START_AT: f64;
}

/// Runs `f`, the clip it plays starting `secs` into it.
pub(crate) async fn play_from<F: std::future::Future>(secs: f64, f: F) -> F::Output {
    START_AT.scope(secs, f).await
}

/// [`play`], also sending the assistant's speech track (`track`) when the
/// sound starts and its end when it ends.
pub(crate) async fn play_with_track(
    state: &AppState,
    app: &AppHandle,
    clip: Clip,
    source: Source,
    track: Option<crate::presence::PreparedTrack>,
) -> Result<u64> {
    let timing_path = match &source {
        Source::Generated(id) => state.generated.wav_path(id),
        Source::VoicePreview(path) => Some(path.clone()),
        _ => None,
    };
    let timings = state.speech_timings.clone();
    let requested = std::time::Instant::now();
    let (kind, is_clip) = (source.kind(), source.is_clip());
    let secs = clip.duration_secs();
    // Only a clip the user asked to hear starts further in.
    let start_at = START_AT
        .try_with(|s| *s)
        .ok()
        .filter(|s| is_clip && s.is_finite() && *s > 0.0)
        .map_or(0.0, |s| s.min(f64::from(secs)));
    // A clip the user asked for: its voice is scored against the owner's
    // print in the background (the clip guard's owner-voice conflict).
    let sample = is_clip.then(|| {
        let n = (clip.sample_rate as usize * 10).min(clip.samples.len());
        Clip::new(clip.samples[..n].to_vec(), clip.sample_rate)
    });
    let id = state.clips.begin_playback(source);
    state.clips.note_secs(id, f64::from(secs));
    if is_clip {
        if start_at > 0.0 {
            log::info!("playback {id}: {kind} started ({secs:.1} s, from {start_at:.2} s)");
        } else {
            log::info!("playback {id}: {kind} started ({secs:.1} s)");
        }
    }
    if let Some(c) = sample {
        crate::owner::score_clip(app, id, c);
    }
    let app = app.clone();
    let store = state.clips.clone();
    // `on_device` may try twice (the saved device vanished): the track goes
    // with the first attempt, so in that rare case it is not shown.
    let track = Arc::new(Mutex::new(track.map(|t| t.callbacks(&app))));
    let result = on_device(state, Direction::Output, move |audio, dev| {
        let app = app.clone();
        let store = store.clone();
        let timings = timings.clone();
        let timing_path = timing_path.clone();
        let (on_start, on_track_end) = match track.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            Some((s, e)) => (
                Some(Box::new(s) as Box<dyn FnOnce(std::time::Instant) + Send>),
                Some(Box::new(e) as Box<dyn FnOnce(cs_audio::PlaybackEnd) + Send>),
            ),
            None => (None, None),
        };
        audio.play_tracked_from(
            dev,
            clip.clone(),
            start_at,
            move |at| {
                if let Some(path) = timing_path {
                    timings.playing(&path, requested, at);
                }
                if let Some(f) = on_start {
                    f(at)
                }
            },
            move |end| {
                let ended = match (end, store.playing_id()) {
                    (cs_audio::PlaybackEnd::Finished, _) => EndKind::Finished,
                    (cs_audio::PlaybackEnd::Failed, _) => EndKind::Failed,
                    (cs_audio::PlaybackEnd::Stopped, Some(next)) if next != id => EndKind::Cut,
                    (cs_audio::PlaybackEnd::Stopped, _) => EndKind::Stopped,
                };
                if is_clip {
                    let how = match (end, store.playing_id()) {
                        (cs_audio::PlaybackEnd::Finished, _) => "ended naturally".to_string(),
                        (cs_audio::PlaybackEnd::Failed, _) => "failed (output device)".to_string(),
                        (cs_audio::PlaybackEnd::Stopped, Some(next)) if next != id => format!(
                            "cut: replaced by playback {next} ({})",
                            store.playing().map_or("?", |s| s.kind())
                        ),
                        (cs_audio::PlaybackEnd::Stopped, _) => {
                            "stopped (a Stop click or the app)".to_string()
                        }
                    };
                    log::info!("playback {id}: {kind} {how}");
                }
                store.end_playback(id);
                store.announce_end(id, ended);
                emit(&app, EV_PLAYBACK_ENDED, PlaybackEnded { id, end: ended });
                if let Some(f) = on_track_end {
                    f(end)
                }
            },
        )
    })
    .await;
    if result.is_err() {
        state.clips.end_playback(id);
        state.clips.announce_end(id, EndKind::Failed);
    }
    result.map(|()| id)
}

/// `audio://playback-ended`'s payload (`PlaybackEnded` in api.ts): which
/// playback ended and how, so a screen only reacts to its own.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PlaybackEnded {
    pub id: u64,
    pub end: EndKind,
}

/// Unix time in ms.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The WAV of a generated audio, checked to exist.
async fn generated_wav(state: &AppState, id: &str) -> Result<PathBuf> {
    let wav = state
        .generated
        .wav_path(id)
        .ok_or(Error::GeneratedNotFound)?;
    let check = wav.clone();
    if !blocking(move || check.is_file()).await? {
        return Err(Error::GeneratedNotFound);
    }
    Ok(wav)
}

fn clip(state: &AppState, slot: Slot) -> Result<Clip> {
    state.clips.get(slot).ok_or(Error::NoClip(slot))
}

// ---------------------------------------------------------------- state

/// `SetupStatus` in api.ts: what `run_setup` installs, nothing about voices
/// (the engine's status also counts them; the UI asks `list_voices`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatusDto {
    pub zonos_model_ready: bool,
    pub python_env_ready: bool,
    pub omnivoice_model_ready: bool,
    pub whisper_model_ready: bool,
    /// Some voice model is installed (any).
    pub voice_model_ready: bool,
    /// The model setup installs on a machine with none (`first_voice`).
    pub voice_model_name: String,
    /// Its download: the files' pinned sizes (ZONOS3-Mini: weights plus
    /// the runtime's estimate).
    pub voice_model_bytes: u64,
    /// The same model, with its licence line.
    pub voice_model: SetupModelDto,
    /// The default per interface language, when it differs from
    /// `voice_model` (`first_voice::policy_for`, the rules of
    /// `tts-models/first-voice.json`): the wizard preselects the one of its
    /// language, and `run_setup` without a model installs the same.
    pub voice_model_by_language: std::collections::BTreeMap<String, String>,
    /// What the install page offers instead when the voice model cannot be
    /// installed (Kokoro; `run_setup` with `voiceModel`).
    pub fallback_voice_model: SetupModelDto,
    /// Every model the wizard may install first (`first_voice::candidates`:
    /// the policy's, then the entry with the default voices, then the
    /// catalogue's `first_run` entries), the policy's first; `run_setup`
    /// with `voiceModel` installs another.
    pub voice_model_candidates: Vec<SetupModelDto>,
    /// The first-run candidate that is installed (`first_voice::active`),
    /// which may not be the one a new installation gets: the install page
    /// names it and offers its voices. `None`: no candidate is installed.
    pub installed_voice_model: Option<SetupModelDto>,
    /// The speaker model (CAM++) is installed, or the build has none.
    pub speaker_model_ready: bool,
    /// The speaker model setup installs; `None` when the build has none.
    pub speaker_model: Option<SetupModelDto>,
    /// NVIDIA Sortformer (voice isolation's diarizer) is installed.
    pub diarizer_model_ready: bool,
    /// Sortformer, as the install page's "Audio tools" section lists it.
    pub diarizer_model: SetupModelDto,
}

/// A model the install page lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupModelDto {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    /// A voice model: the program that runs it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<cs_engine::runtimes::RuntimeId>,
    /// The part of `bytes` that is that runtime (an estimate, counted
    /// whether or not it is in place: the window takes its row's instead).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_bytes: Option<u64>,
    /// SPDX id of the weights' licence.
    pub licence: String,
    /// The code's, when it differs.
    pub code_licence: Option<String>,
    /// Where the licence is stated (model card or repository).
    pub licence_url: Option<String>,
    /// A model with one component per language: what one language takes
    /// with its ready-made voices (and the environment), instead of
    /// `bytes` (every language).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_per_language: Option<u64>,
    /// It clones only once its gated files are installed, with a Hugging
    /// Face token; its ready-made voices need none.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cloning_needs_token: bool,
    /// It clones at all.
    pub clones: bool,
    /// It does not fit this computer's memory: a warning, never a refusal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub too_large: Option<cs_engine::hardware::TooLarge>,
    /// Offered in the wizard's list of other models, where it speaks the
    /// wizard's language (`first_voice::among_others`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub others: bool,
    /// The languages it speaks (ISO 639-1); absent: any language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub languages: Option<Vec<String>>,
    /// The memory it needs once loaded, when its entry says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    /// How it would run on this computer (`hardware::support`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub support: Option<cs_engine::hardware::Support>,
}

impl SetupModelDto {
    fn voice(model: cs_engine::ModelId) -> Self {
        let m = model.entry();
        Self {
            id: model.as_str().to_string(),
            name: model.display_name().to_string(),
            bytes: model.install_bytes(),
            runtime: Some(cs_engine::runtimes::RuntimeId::of_kind(model.kind())),
            runtime_bytes: Some(model.kind().runtime_bytes()),
            licence: model.license().to_string(),
            code_licence: m
                .map(|m| m.license.code.clone())
                .filter(|c| c != model.license()),
            licence_url: m.map(|m| m.license.weights_url.clone()),
            bytes_per_language: m.filter(|m| !m.component_languages().is_empty()).map(|m| {
                m.component_languages()
                    .into_iter()
                    .map(|l| m.bytes_for(&cs_engine::tts_models::Selection::new([l], false)))
                    .max()
                    .unwrap_or(0)
                    + m.environment_bytes()
            }),
            cloning_needs_token: m.is_some_and(|m| m.cloning_gated()),
            clones: model.clones(),
            too_large: cs_engine::hardware::too_large_here(model.memory().planning_bytes()),
            others: cs_engine::first_voice::among_others(model),
            languages: m
                .filter(|m| !m.capabilities.all_languages)
                .map(|m| m.capabilities.languages.clone()),
            memory_bytes: model.memory().planning_bytes(),
            support: m.map(cs_engine::hardware::support),
        }
    }

    fn speaker(spec: &cs_engine::speaker::SpeakerModelSpec) -> Self {
        // "Apache-2.0 (3D-Speaker code and the ModelScope weights)": the id.
        let licence = spec
            .licence
            .split(" (")
            .next()
            .unwrap_or(spec.licence)
            .to_string();
        Self {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            bytes: spec.download_bytes(),
            runtime: None,
            runtime_bytes: None,
            licence,
            code_licence: None,
            licence_url: Some("https://github.com/modelscope/3D-Speaker".into()),
            bytes_per_language: None,
            cloning_needs_token: false,
            clones: false,
            too_large: None,
            others: false,
            languages: None,
            memory_bytes: None,
            support: None,
        }
    }

    fn diarizer() -> Self {
        use cs_engine::isolate::sortformer as sf;
        Self {
            id: sf::ID.to_string(),
            name: "Sortformer (NVIDIA)".to_string(),
            bytes: sf::FILE.size,
            runtime: None,
            runtime_bytes: None,
            licence: sf::LICENCE.to_string(),
            code_licence: None,
            licence_url: Some(sf::LICENCE_URL.to_string()),
            bytes_per_language: None,
            cloning_needs_token: false,
            clones: false,
            too_large: None,
            others: false,
            languages: None,
            memory_bytes: None,
            support: None,
        }
    }
}

impl From<cs_engine::SetupStatus> for SetupStatusDto {
    fn from(s: cs_engine::SetupStatus) -> Self {
        let first = cs_engine::first_voice::policy().model();
        Self {
            zonos_model_ready: s.zonos_model_ready,
            python_env_ready: s.python_env_ready,
            omnivoice_model_ready: s.omnivoice_model_ready,
            whisper_model_ready: s.whisper_model_ready,
            voice_model_ready: s.voice_model_ready,
            voice_model_name: first.display_name().to_string(),
            voice_model_bytes: first.install_bytes(),
            voice_model: SetupModelDto::voice(first),
            voice_model_by_language: crate::ui_language::UI_LOCALES
                .iter()
                .filter_map(|l| {
                    let m = cs_engine::first_voice::policy_for(l).model();
                    (m != first).then(|| (l.to_string(), m.as_str().to_string()))
                })
                .collect(),
            fallback_voice_model: SetupModelDto::voice(cs_engine::first_voice::fallback().model()),
            voice_model_candidates: {
                // Those this machine's memory cannot hold go last (stable).
                let hw = cs_engine::hardware::Hardware::probe();
                let mut c: Vec<_> = cs_engine::first_voice::candidates()
                    .into_iter()
                    .map(|p| p.model())
                    .collect();
                c.sort_by_key(|m| !m.memory().planning_bytes().is_none_or(|b| hw.holds(b)));
                c.into_iter().map(SetupModelDto::voice).collect()
            },
            // Needs the engine: filled by `get_app_state`.
            installed_voice_model: None,
            speaker_model_ready: s.speaker_model_ready,
            speaker_model: cs_engine::speaker::models::ALL
                .first()
                .map(|s| SetupModelDto::speaker(s)),
            diarizer_model_ready: s.diarizer_model_ready,
            diarizer_model: SetupModelDto::diarizer(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateDto {
    pub settings: SettingsView,
    pub setup: SetupStatusDto,
}

#[tauri::command]
pub async fn get_app_state(state: State<'_, AppState>) -> Result<AppStateDto> {
    let settings = SettingsView::from(&*state.settings.lock().await);
    let mut setup: SetupStatusDto = state.engine.setup_status().await.into();
    if setup.voice_model_ready {
        // `active` falls back to the policy's model when no candidate is
        // installed (a voice model outside the first-run list): checked.
        let model = cs_engine::first_voice::active(&state.engine).await.model();
        if state.engine.model_installed(model).await {
            setup.installed_voice_model = Some(SetupModelDto::voice(model));
        }
    }
    Ok(AppStateDto { settings, setup })
}

// ---------------------------------------------------------------- setup

/// The token of a cancellable task (setup, video import), cleared however
/// the task ends.
pub(crate) struct TaskGuard<'a>(&'a Mutex<Option<CancellationToken>>);

impl<'a> TaskGuard<'a> {
    /// A fresh token, or `None` if a task already runs.
    pub(crate) fn start(
        slot: &'a Mutex<Option<CancellationToken>>,
    ) -> Option<(Self, CancellationToken)> {
        let mut running = slot.lock().unwrap_or_else(|e| e.into_inner());
        if running.is_some() {
            return None;
        }
        let token = CancellationToken::new();
        *running = Some(token.clone());
        Some((Self(slot), token))
    }

    fn cancel(slot: &Mutex<Option<CancellationToken>>) {
        if let Some(token) = &*slot.lock().unwrap_or_else(|e| e.into_inner()) {
            token.cancel();
        }
    }
}

/// Whether a task holds `slot` now.
pub(crate) fn is_running(slot: &Mutex<Option<CancellationToken>>) -> bool {
    slot.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The engine's result for a cancellable task, with any failure after a
/// cancel reported as `Cancelled`: a cancel can surface as another error (a
/// killed uv or yt-dlp, a reset download), and the token says what really
/// happened. The UI matches that exact string.
pub(crate) fn unless_cancelled<T>(
    result: cs_engine::Result<T>,
    token: &CancellationToken,
) -> Result<T> {
    match result {
        Ok(v) => Ok(v),
        Err(_) if token.is_cancelled() => Err(Error::Cancelled),
        Err(EngineError::Cancelled) => Err(Error::Cancelled),
        Err(e) => Err(e.into()),
    }
}

impl Drop for TaskGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// `language`: the interface language the wizard is shown in (the OS's when
/// the user chose none), which picks the first voice; absent, the
/// assistant's language. `voice_model`: one of the first-run candidates
/// (`first_voice::for_model`); absent, the default for this machine and
/// that language (`first_voice::policy_for`); nothing else.
///
/// `stt_model`: the wizard's speech-to-text pick (`listSetupSttChoices`),
/// installed in place of the default and made the active model, saved as
/// `sttModelId`, only on a machine with no speech-to-text model; an id the
/// registry lacks is refused.
///
/// The speaker model (CAM++) is optional: when it fails, its step reports
/// the error and this still resolves (see `Engine::run_setup_with`).
#[tauri::command]
pub async fn run_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    language: Option<String>,
    voice_model: Option<ModelId>,
    stt_model: Option<String>,
    force_download: Option<bool>,
) -> Result<()> {
    state
        .engine
        .set_reuse_local_models(!force_download.unwrap_or(false));
    let first = match voice_model {
        None => match language.as_deref().filter(|l| !l.trim().is_empty()) {
            Some(l) => cs_engine::first_voice::policy_for(l).model(),
            None => cs_engine::first_voice::policy().model(),
        },
        Some(m) => cs_engine::first_voice::for_model(m)
            .map(|p| p.model())
            .ok_or_else(|| Error::InvalidArgument(format!("setup does not install {m}")))?,
    };
    // The engine runs setup and model installs one after the other; refusing
    // here keeps a second one from waiting silently, without progress.
    if is_running(&state.model_install) {
        return Err(Error::ModelInstallRunning);
    }
    let (_guard, token) = TaskGuard::start(&state.setup).ok_or(Error::SetupRunning)?;
    // A model split by language installs the wizard's language too.
    if let Some(l) = language.as_deref().filter(|l| !l.trim().is_empty()) {
        state.engine.add_install_language(l);
    }
    let progress_app = app.clone();
    let progress = move |p: SetupProgress| emit(&progress_app, EV_SETUP_PROGRESS, p);
    let speaker_before = state.engine.speaker().installed();
    let stt_before = state.engine.active_stt_model().id;
    unless_cancelled(
        state
            .engine
            .run_setup_choosing(first, stt_model.as_deref(), &progress, &token)
            .await,
        &token,
    )?;
    let stt_after = state.engine.active_stt_model().id;
    if stt_after != stt_before {
        crate::settings_api::patch_user(
            &app,
            crate::settings_api::one("speechToText.model", stt_after.clone()),
        )
        .await?;
        log::info!("setup: speech-to-text model {stt_after} chosen in the wizard");
        let list = state.engine.list_stt_models().await;
        emit(&app, "stt-models://changed", &list);
    }
    if !speaker_before && state.engine.speaker().installed() {
        // A print enrolled before (a replay): computed now; the assistant's
        // own print no longer waits.
        crate::owner::speaker_model_installed(&app).await;
    }
    first_voice(&app, language.as_deref()).await;
    // The installed model's own voices in the wizard's language, beside the
    // one `first_voice` may have adopted.
    let voices_lang = match language.as_deref() {
        Some(l) if !l.trim().is_empty() => l.to_string(),
        _ => crate::assistant::language_of(&*state.settings.lock().await),
    };
    if state.engine.model_installed(first).await {
        add_reference_voices(&app, &state, first, &voices_lang, &|_| {}).await;
    }
    preload_in_background(&app, None);
    Ok(())
}

/// `listSetupSttChoices`: the speech-to-text models the wizard offers for
/// `language` (the interface language it is shown in), from the catalogue's
/// recommendations; `offered` false once a speech-to-text model is
/// installed (setup then installs none).
#[tauri::command]
pub async fn list_setup_stt_choices(
    state: State<'_, AppState>,
    language: String,
) -> Result<cs_server::setup_stt::SetupSttChoices> {
    let report = state.engine.models_report(None).await;
    Ok(cs_server::setup_stt::setup_stt_choices(&report, &language))
}

/// One model of a family, as the window's Models screen lists it
/// (`getFamilyModels`): the facts every view reads (`cs_engine::facts`).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyModelDto {
    pub id: String,
    pub name: String,
    pub licence: String,
    pub installed: bool,
    pub disk_bytes: u64,
    /// In memory now (`None`: unknown).
    pub loaded: Option<bool>,
}

/// `getFamilyModels`: the models of the family `family` names
/// (`cs_server::model_families`), from the same facts the stage's models
/// list shows, in their order.
#[tauri::command]
pub async fn get_family_models(
    state: State<'_, AppState>,
    family: String,
) -> Result<Vec<FamilyModelDto>> {
    let Some(f) = cs_server::model_families::named(&family) else {
        return Err(crate::error::Error::InvalidArgument(format!(
            "unknown model family {family:?}"
        )));
    };
    let report = state.engine.models_report(None).await;
    Ok(report
        .models
        .into_iter()
        .filter(|m| m.family == f)
        .map(|m| FamilyModelDto {
            id: m.id,
            name: m.name,
            licence: m.licence,
            installed: m.installed,
            disk_bytes: m.disk_bytes,
            loaded: m.loaded,
        })
        .collect())
}

/// A machine with no voice at all gets one right away: the first-voice
/// policy's ready-made voice for the interface language the wizard was
/// shown in (the OS language unless the user chose another; else English)
/// becomes the assistant's. An installation with voices is not touched. The
/// first-run voice step then lets the user choose another.
///
/// The language was the assistant's until 2026-11-25; on a first run that
/// is unset (it is set when the Assistant tab first opens), so a French
/// machine got an English voice.
async fn first_voice(app: &AppHandle, language: Option<&str>) {
    let state = app.state::<AppState>();
    if !state.engine.list_voices().await.is_empty() {
        return;
    }
    let policy = cs_engine::first_voice::active(&state.engine).await;
    if !state.engine.model_installed(policy.model()).await {
        return;
    }
    let language = match language {
        Some(l) if !l.trim().is_empty() => l.to_string(),
        _ => crate::assistant::language_of(&*state.settings.lock().await),
    };
    let Some(key) = policy.default_for(&language) else {
        return;
    };
    match crate::owner::adopt_ready_voice(app, &key).await {
        Ok(name) => log::info!("setup: the assistant speaks with {name} ({language})"),
        Err(e) => log::warn!("setup: no first voice: {e}"),
    }
}

#[tauri::command]
pub fn cancel_setup(state: State<'_, AppState>) {
    TaskGuard::cancel(&state.setup);
}

// ---------------------------------------------------------------- models

#[tauri::command]
pub async fn list_models(state: State<'_, AppState>) -> Result<Vec<ModelInfo>> {
    Ok(state.engine.list_models().await)
}

/// `listUserCatalogue`: the user catalogue's entries as read at start.
#[tauri::command]
pub async fn list_user_catalogue(
    state: State<'_, AppState>,
) -> Result<Vec<cs_engine::catalogue::UserEntry>> {
    Ok(state.engine.user_catalogue())
}

/// Installs `id` (an installed model returns at once) and resolves with the
/// updated list. One install at a time, and none while setup runs: both are
/// refused at once rather than queued behind the engine's lock.
#[tauri::command]
pub async fn install_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ModelId,
    languages: Option<Vec<String>>,
) -> Result<Vec<ModelInfo>> {
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    let (_guard, token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    let tracking =
        crate::installation::Tracking::start(&app, &state, id.as_str(), id.display_name());
    let progress_app = app.clone();
    let progress = |p: ModelProgress| {
        tracking.progress(p.downloaded_bytes, p.total_bytes, p.message.as_deref());
        emit(&progress_app, EV_MODEL_PROGRESS, p);
    };
    let extra = languages.unwrap_or_default();
    let installed = unless_cancelled(
        state
            .engine
            .install_model_languages(id, &extra, &progress, &token)
            .await,
        &token,
    );
    if installed.is_ok() {
        // Still under the install slot and its progress: the voices are
        // part of what the install gives.
        let language = voices_language(&*state.settings.lock().await, extra.first());
        add_reference_voices(&app, &state, id, &language, &|name| {
            tracking.progress(None, None, Some(name))
        })
        .await;
    }
    tracking.finish(installed)?;
    log::info!("model {id} installed");
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::model_installed(id.as_str(), id.display_name()),
    );
    Ok(publish_voice_models(&app, &state).await)
}

/// The language an install makes its own voices in: the assistant's once
/// chosen (the language it speaks, which voices follow and speech-to-text
/// hears); before that, the interface language chosen (setting or
/// `--lang`), else the one the window shows (`window`: the first language
/// the Models screen's install passes, its locale); else English, as
/// `language_of`.
fn voices_language(s: &Settings, window: Option<&String>) -> String {
    if s.assistant_language.is_some() {
        return crate::assistant::language_of(s);
    }
    crate::ui_language::explicit(s)
        .or_else(|| window.cloned())
        .unwrap_or_else(|| crate::assistant::language_of(s))
}

/// After an install: the model's woman's and man's voices for `language`
/// cloned from the recordings shipped with the app, when its ready-made
/// voices for that language are made that way
/// (`Engine::add_reference_voices`; models with their own voices get
/// none). A failure leaves the install installed: it is logged, and the
/// ready-made voices stay offered (Voices screen, the stage's offer after
/// an install).
pub(crate) async fn add_reference_voices(
    app: &AppHandle,
    state: &AppState,
    model: ModelId,
    language: &str,
    progress: &(dyn Fn(&str) + Send + Sync),
) {
    let r = state
        .engine
        .add_reference_voices(model, language, progress)
        .await;
    for (preset, e) in &r.failed {
        log::warn!("install: {model}'s ready-made voice {preset} ({language}) not made: {e}");
    }
    if !r.created.is_empty() {
        log::info!(
            "install: {} ready-made voice(s) of {model} made for {language}",
            r.created.len()
        );
        emit(app, crate::voice_deletion::EV_VOICES_CHANGED, ());
    }
}

// Stage approvals call these same commands directly, outside the React form.
async fn publish_voice_models(app: &AppHandle, state: &AppState) -> Vec<ModelInfo> {
    let models = state.engine.list_models().await;
    emit(app, EV_VOICE_MODELS_CHANGED, &models);
    models
}

/// Cancels the running model install, TTS or speech-to-text.
#[tauri::command]
pub fn cancel_model_install(state: State<'_, AppState>) {
    TaskGuard::cancel(&state.model_install);
}

/// Records the TTS model the next "New voice" preselects. Any model is
/// accepted, installed or not: the New voice flow checks that.
#[tauri::command]
pub async fn set_default_tts_model(app: AppHandle, id: ModelId) -> Result<()> {
    crate::settings_api::patch_user(
        &app,
        crate::settings_api::one("voices.defaultModel", id.as_str()),
    )
    .await
}

/// `removeModel` in api.ts: removes a manifest voice model (its files, its
/// Python environment, its process). Refused for the built-in models and
/// for the model of the assistant's own voice. The voices made with it are
/// kept: they cannot speak until it is installed again. Shares the install
/// slot (not during an install). Resolves with the updated list.
#[tauri::command]
pub async fn remove_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: ModelId,
) -> Result<Vec<ModelInfo>> {
    if let Some(own) = crate::voice_deletion::assistant_voice(&app).await
        && state
            .engine
            .voice(&own)
            .await
            .is_some_and(|v| v.model == id)
    {
        return Err(Error::InvalidArgument(format!(
            "{} speaks the assistant's voice: choose another assistant voice first",
            id.display_name()
        )));
    }
    let (_guard, _token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    state.engine.remove_model(id).await?;
    emit(&app, crate::voice_deletion::EV_VOICES_CHANGED, ());
    Ok(publish_voice_models(&app, &state).await)
}

/// `ModelDetails` in api.ts: what the Models screen shows of a voice model
/// beyond `ModelInfo`: capabilities, licences, preset voices, and where it
/// is installed (the user's own machine).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDetails {
    pub id: ModelId,
    pub facts: cs_engine::facts::VoiceFacts,
    pub paths: Option<cs_engine::ModelPaths>,
}

#[tauri::command]
pub async fn get_model_details(state: State<'_, AppState>, id: ModelId) -> Result<ModelDetails> {
    Ok(ModelDetails {
        id,
        facts: cs_engine::facts::VoiceFacts::of(id),
        paths: state.engine.model_paths(id).await,
    })
}

/// `addPresetVoice` in api.ts: a model's preset voice becomes one of the
/// user's voices (no consent: nobody is cloned).
#[tauri::command]
pub async fn add_preset_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    model: ModelId,
    preset: String,
    name: Option<String>,
) -> Result<VoiceMeta> {
    let v = state
        .engine
        .add_preset_voice(model, &preset, name.as_deref(), None)
        .await?;
    emit(&app, crate::voice_deletion::EV_VOICES_CHANGED, ());
    Ok(v)
}

/// `previewPresetVoice` in api.ts: plays a preset's sample (generated once,
/// then cached under `cache/presets/`).
#[tauri::command]
pub async fn preview_preset_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    model: ModelId,
    preset: String,
) -> Result<()> {
    let wav = state
        .engine
        .preview_preset(model, &preset, None, &|_| {})
        .await?;
    let clip = blocking(move || Clip::load_wav(&wav)).await??;
    play(&state, &app, clip, Source::PresetPreview(preset))
        .await
        .map(|_| ())
}

// ---------------------------------------------------------------- speech-to-text models

#[tauri::command]
pub async fn list_stt_models(state: State<'_, AppState>) -> Result<Vec<SttModelInfo>> {
    Ok(state.engine.list_stt_models().await)
}

/// Downloads one speech-to-text model. Shares the install slot with
/// `install_model` (one install of any kind at a time, cancelled by
/// `cancel_model_install`), and is refused while setup runs.
#[tauri::command]
pub async fn install_stt_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<SttModelInfo>> {
    install_stt_source(app, state, id, None).await
}

pub(crate) async fn install_stt_source(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    online: Option<&SttModelInfo>,
) -> Result<Vec<SttModelInfo>> {
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    let (_guard, token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    if let Some(source) = online {
        cs_engine::stt::online::remember(state.engine.transcriber().models_root(), source).await?;
    }
    let tracking = crate::installation::Tracking::start(
        &app,
        &state,
        &id,
        state
            .engine
            .transcriber()
            .lookup(&id)
            .as_ref()
            .map_or(id.as_str(), |m| m.name.as_str()),
    );
    let progress_app = app.clone();
    let progress = |p: SttModelProgress| {
        tracking.progress(p.downloaded_bytes, p.total_bytes, p.message.as_deref());
        emit(&progress_app, EV_STT_MODEL_PROGRESS, p);
    };
    tracking.finish(unless_cancelled(
        state.engine.install_stt_model(&id, &progress, &token).await,
        &token,
    ))?;
    log::info!("speech-to-text model {id} installed");
    let list = state.engine.list_stt_models().await;
    let display_name = list
        .iter()
        .find(|m| m.id == id)
        .map_or(id.as_str(), |m| m.name.as_str());
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::model_installed(&id, display_name),
    );
    emit(&app, "stt-models://changed", &list);
    Ok(list)
}

/// Deletes a speech-to-text model's file. Refused at once while setup or
/// an install runs (the engine would wait for it), and by the engine for the
/// active model and the last installed one.
#[tauri::command]
pub async fn remove_stt_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<SttModelInfo>> {
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    if is_running(&state.model_install) {
        return Err(Error::ModelInstallRunning);
    }
    state.engine.remove_stt_model(&id).await?;
    log::info!("speech-to-text model {id} removed");
    let list = state.engine.list_stt_models().await;
    emit(&app, "stt-models://changed", &list);
    Ok(list)
}

/// Makes `id` the model every transcription uses and saves the choice
/// (`settings.sttModelId`). The engine frees the previous model at once.
#[tauri::command]
pub async fn select_stt_model(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<SttModelInfo>> {
    // The engine's own check first: its error says why (not installed...).
    let model = state.engine.select_stt_model(&id).await?;
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::stt_activated(&model.id, &model.name),
    );
    crate::settings_api::patch_user(
        &app,
        crate::settings_api::one("speechToText.model", model.id),
    )
    .await?;
    let list = state.engine.list_stt_models().await;
    emit(&app, "stt-models://changed", &list);
    Ok(list)
}

/// What a transcription of `slot` hears: the reference exactly as
/// `create_voice` would send it (see `transcribe_reference`), the dictation
/// as recorded; 16 kHz mono. Blocking.
pub(crate) fn stt_input(slot: Slot, take: Clip) -> Result<Vec<f32>> {
    let clip = match slot {
        Slot::Reference => clips::prepare_reference(take)?,
        Slot::Dictation | Slot::Message => take,
    };
    Ok(clip.resample(WHISPER_SAMPLE_RATE)?.samples)
}

// ---------------------------------------------------------------- audio

#[derive(Serialize)]
pub struct AudioDevices {
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
}

#[tauri::command]
pub async fn list_audio_devices() -> Result<AudioDevices> {
    blocking(|| {
        Ok(AudioDevices {
            inputs: cs_audio::list_input_devices()?,
            outputs: cs_audio::list_output_devices()?,
        })
    })
    .await?
}

#[tauri::command]
pub async fn set_audio_devices(
    app: AppHandle,
    input_device_id: Option<String>,
    output_device_id: Option<String>,
) -> Result<()> {
    let mut p = serde_json::Map::new();
    p.insert("audio.inputDevice".into(), input_device_id.into());
    p.insert("audio.outputDevice".into(), output_device_id.into());
    crate::settings_api::patch_user(&app, p).await
}

#[tauri::command]
pub async fn start_monitor(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    on_device(&state, Direction::Input, move |audio, id| {
        audio.start_monitor(id, level_emitter(&app))
    })
    .await?;
    state.monitor_on.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn stop_monitor(state: State<'_, AppState>) -> Result<()> {
    state.monitor_on.store(false, Ordering::SeqCst);
    let audio = state.audio.clone();
    blocking(move || audio.stop_monitor()).await??;
    Ok(())
}

#[tauri::command]
pub async fn play_test_sound(app: AppHandle, state: State<'_, AppState>) -> Result<u64> {
    play(&state, &app, cs_audio::test_tone(), Source::TestSound).await
}

/// cs-audio reuses a monitor running on the same device and resumes it when
/// the recording ends.
#[tauri::command]
pub async fn start_recording(
    app: AppHandle,
    state: State<'_, AppState>,
    slot: Slot,
    max_secs: f32,
) -> Result<()> {
    start_recording_with(app, &state, slot, max_secs, None).await
}

/// Microphone spectrum frames of a recording (the stage's recorder).
pub(crate) type SpectrumTap = Box<dyn FnMut(cs_audio::SpectrumFrame) + Send>;

/// `start_recording`, with the microphone's spectrum frames to `spectrum`
/// when given (the stage's recorder shows them).
pub(crate) async fn start_recording_with(
    app: AppHandle,
    state: &AppState,
    slot: Slot,
    max_secs: f32,
    spectrum: Option<SpectrumTap>,
) -> Result<()> {
    if !(max_secs.is_finite() && max_secs > 0.0) {
        return Err(Error::InvalidArgument(format!("maxSecs = {max_secs}")));
    }
    let store = state.clips.clone();
    let id = store.begin(slot)?;
    let spectrum = std::sync::Mutex::new(spectrum);
    let result = on_device(state, Direction::Input, move |audio, dev| {
        let app = app.clone();
        let store = store.clone();
        // Runs on cs-audio's notify thread, not on the async runtime: the
        // trimming happens there, before the clip is stored and announced.
        let level = level_emitter(&app);
        let on_end = move |clip| {
            let (clip, info) = clips::finalize(slot, clip);
            if let Some(info) = store.auto_stopped(id, clip, info) {
                emit(&app, EV_RECORDING_ENDED, info);
            }
        };
        let tap = spectrum.lock().unwrap_or_else(|e| e.into_inner()).take();
        match tap {
            Some(tap) => audio.start_recording_with_spectrum(dev, max_secs, level, on_end, tap),
            None => audio.start_recording(dev, max_secs, level, on_end),
        }
    })
    .await;
    if result.is_err() {
        state.clips.abort(id);
    }
    result
}

/// The clip of the current recording, whichever way it ended. Blocking: it
/// stops the stream and trims the reference take.
fn stop_recording_blocking(audio: &AudioEngine, store: &ClipStore) -> Result<ClipInfo> {
    let (id, slot, ended) = store.current().ok_or(Error::NotRecording)?;
    if ended.is_some() {
        return store
            .take_auto_stopped(id, AUTO_STOP_WAIT)
            .ok_or(Error::NotRecording);
    }
    match audio.stop_recording() {
        Ok(clip) => {
            let (clip, info) = clips::finalize(slot, clip);
            Ok(store.finish(id, clip, info))
        }
        // The auto stop won the race: its callback is queued with the clip.
        Err(AudioError::NotRecording) => store
            .take_auto_stopped(id, AUTO_STOP_WAIT)
            .ok_or(Error::NotRecording),
        Err(e) => Err(e.into()),
    }
}

#[tauri::command]
pub async fn stop_recording(state: State<'_, AppState>) -> Result<ClipInfo> {
    let audio = state.audio.clone();
    let store = state.clips.clone();
    blocking(move || stop_recording_blocking(&audio, &store)).await?
}

#[tauri::command]
pub async fn play_clip(app: AppHandle, state: State<'_, AppState>, slot: Slot) -> Result<u64> {
    let clip = clip(&state, slot)?;
    play(&state, &app, clip, Source::Slot(slot)).await
}

#[tauri::command]
pub async fn stop_playback(state: State<'_, AppState>) -> Result<()> {
    let audio = state.audio.clone();
    blocking(move || audio.stop_playback()).await??;
    Ok(())
}

/// Pauses the clip in progress (never the assistant's speech), its place
/// kept; false when nothing pauses. The clip guard stops guarding it (no
/// sound) and its listeners hear the pause (`ClipStore::subscribe_pauses`).
pub fn pause_playback(state: &AppState) -> bool {
    let Some(id) = state.clips.playing_id() else {
        return false;
    };
    if !state.clips.pause_playback(id) {
        return false;
    }
    state.audio.pause_output(true);
    // Another playback started meanwhile: it starts unpaused.
    if state.clips.playing_id() != Some(id) {
        state.audio.pause_output(false);
        return false;
    }
    log::info!("playback {id}: paused");
    true
}

/// Moves the clip playing or paused now to `secs` into it (clamped to its
/// length), never the assistant's speech; where it is now, or `None` when
/// no clip is in progress. The clip guard's spans need nothing: a span is
/// the time the clip sounds, ended by its real end or pause, and a seek
/// changes neither (a clip moved while playing goes on sounding; one
/// moved while paused stays silent).
pub async fn seek_playback(state: &AppState, secs: f64) -> Option<f64> {
    if !secs.is_finite() {
        return None;
    }
    let id = state.clips.playing_id()?;
    if !state.clips.seek_playback(id) {
        return None;
    }
    let at = state
        .clips
        .playback_secs(id)
        .map_or(secs.max(0.0), |d| secs.clamp(0.0, d));
    let audio = state.audio.clone();
    match blocking(move || audio.seek_playback(at)).await {
        Ok(Ok(true)) => {}
        _ => return None,
    }
    // Another playback started meanwhile: the engine clears a pending
    // seek on every new playback, and this one is gone.
    if state.clips.playing_id() != Some(id) {
        return None;
    }
    log::info!("playback {id}: moved to {at:.2} s");
    Some(at)
}

/// Resumes the paused clip where it was; false when none is paused.
pub fn resume_playback(state: &AppState) -> bool {
    let Some(id) = state.clips.paused_id() else {
        return false;
    };
    if !state.clips.resume_playback(id) {
        return false;
    }
    state.audio.pause_output(false);
    log::info!("playback {id}: resumed");
    true
}

// ---------------------------------------------------------------- reference from a video

/// Refuses while a recording captures or another import runs; otherwise
/// drops the current reference, as re-recording does in the UI, so a failed
/// or cancelled import leaves no reference.
fn begin_import<'a>(
    clips: &ClipStore,
    running: &'a Mutex<Option<CancellationToken>>,
) -> Result<(TaskGuard<'a>, CancellationToken)> {
    if clips.is_capturing() {
        return Err(Error::AlreadyRecording);
    }
    let started = TaskGuard::start(running).ok_or(Error::ImportRunning)?;
    clips.clear(Slot::Reference);
    Ok(started)
}

/// The imported range becomes the reference with the ends the user chose
/// (no silence trimming, no cut),
/// unless the import was cancelled meanwhile (the UI was told so). Blocking.
fn store_imported(clips: &ClipStore, token: &CancellationToken, clip: Clip) -> Result<ClipInfo> {
    let (clip, info) = clips::finalize_imported(clip);
    if token.is_cancelled() {
        return Err(Error::Cancelled);
    }
    clips.set(Slot::Reference, clip);
    Ok(info)
}

/// Downloads the audio of a YouTube video (cs-engine, yt-dlp) and stores the
/// range in the `reference` slot: mono, at the file's rate, ends kept as
/// chosen, never cut (`clips::finalize_imported`). The slot is
/// emptied when the import starts and filled only if it succeeds. Returns
/// the source too, for the voice to remember.
#[tauri::command]
pub async fn import_reference_from_video(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    start_secs: f64,
    end_secs: f64,
) -> Result<ImportedReference> {
    import_video_reference(&app, &state, url, start_secs, end_secs, false).await
}

/// [`import_reference_from_video`]; `fresh`: the audio downloaded again
/// (the stage's "Télécharger de nouveau").
pub(crate) async fn import_video_reference(
    app: &AppHandle,
    state: &AppState,
    url: String,
    start_secs: f64,
    end_secs: f64,
    fresh: bool,
) -> Result<ImportedReference> {
    let (_guard, token) = begin_import(&state.clips, &state.import)?;
    let progress_app = app.clone();
    let progress = move |p: ImportProgress| emit(&progress_app, EV_IMPORT_PROGRESS, p);
    let audio = unless_cancelled(
        state
            .engine
            .import_video_audio_with(&url, start_secs, end_secs, fresh, &progress, &token)
            .await,
        &token,
    )?;
    log::info!(
        "reference imported from {} ({:?}), {:.1} s at {} Hz, {}",
        audio.key,
        audio.title,
        audio.duration_secs(),
        audio.sample_rate,
        if audio.downloaded {
            "downloaded"
        } else {
            "from the cache"
        }
    );
    // The import accepted this link and range: they make a valid source.
    let source =
        VideoSource::for_item(&audio.link, &audio.key, start_secs, end_secs, audio.title)?.into();
    let clip = Clip::new(audio.samples, audio.sample_rate);
    let store = state.clips.clone();
    let clip = blocking(move || store_imported(&store, &token, clip)).await??;
    Ok(ImportedReference { clip, source })
}

#[tauri::command]
pub fn cancel_import(state: State<'_, AppState>) {
    TaskGuard::cancel(&state.import);
}

// ---------------------------------------------------------------- reference from a file

/// What the file step shows about a file the user picked or dropped:
/// duration, rate, channels, codec. Reads headers only.
#[tauri::command]
pub async fn probe_audio_file(state: State<'_, AppState>, path: String) -> Result<AudioFileInfo> {
    Ok(state.engine.probe_audio_file(Path::new(&path)).await?)
}

/// Decodes the range `[start_secs, end_secs]` of the user's file into the
/// `reference` slot, kept whole like a video range (`finalize_imported`).
/// The slot is emptied when the import starts and filled only on success;
/// `cancel_import` cancels it. The file is only read.
#[tauri::command]
pub async fn import_reference_from_file(
    state: State<'_, AppState>,
    path: String,
    start_secs: f64,
    end_secs: f64,
) -> Result<ImportedReference> {
    let (_guard, token) = begin_import(&state.clips, &state.import)?;
    let file = PathBuf::from(&path);
    let imported = unless_cancelled(
        state
            .engine
            .import_file_audio(&file, start_secs, end_secs, &token)
            .await,
        &token,
    )?;
    log::info!(
        "reference imported from a file ({}, {} {} Hz {} ch), {:.1} s",
        imported.info.file_name,
        imported.info.codec,
        imported.audio.sample_rate,
        imported.audio.channels,
        imported.audio.duration_secs()
    );
    let stamp = cs_engine::media::FileStamp {
        size_bytes: imported.info.size_bytes,
        modified_ms: imported.info.modified_ms,
    };
    let source = file_source(&file, stamp, start_secs, end_secs)?;
    let clip = Clip::new(imported.audio.samples, imported.audio.sample_rate);
    let store = state.clips.clone();
    let clip = blocking(move || store_imported(&store, &token, clip)).await??;
    Ok(ImportedReference { clip, source })
}

/// The source a file import gives the voice: the stamp read at import, so
/// that a file changed between the probe and the import is the new one.
fn file_source(
    path: &Path,
    stamp: cs_engine::media::FileStamp,
    start_secs: f64,
    end_secs: f64,
) -> Result<ReferenceSource> {
    Ok(FileSource {
        path: path.to_string_lossy().into_owned(),
        file_name: String::new(),
        size_bytes: stamp.size_bytes,
        modified_ms: stamp.modified_ms,
        start_secs,
        end_secs,
    }
    .checked()?
    .into())
}

/// Plays up to 20 s of a file, to listen to a selection before importing
/// it. Resolves when playback starts; `audio://playback-ended` follows.
#[tauri::command]
pub async fn play_audio_file_range(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    start_secs: f64,
    end_secs: f64,
) -> Result<u64> {
    let audio = state
        .engine
        .preview_file_audio(
            Path::new(&path),
            start_secs,
            end_secs,
            &CancellationToken::new(),
        )
        .await?;
    let clip = Clip::new(audio.samples, audio.sample_rate);
    play(&state, &app, clip, Source::FilePreview).await
}

/// Plays a whole file from its start (two minutes at most): a voice note
/// being chosen on the stage, whatever its length (the 20 s cap of
/// [`play_audio_file_range`] is for a selection).
pub async fn play_audio_file_whole(
    app: AppHandle,
    state: State<'_, AppState>,
    path: std::path::PathBuf,
) -> Result<u64> {
    let audio = state
        .engine
        .listen_file_audio(&path, &CancellationToken::new())
        .await?;
    let clip = Clip::new(audio.samples, audio.sample_rate);
    play(&state, &app, clip, Source::FilePreview).await
}

/// Whether a voice's file source is still the file it was cloned from.
#[tauri::command]
pub async fn get_file_source_status(source: FileSource) -> Result<FileStatus> {
    let source = source.checked()?;
    blocking(move || source.status()).await
}

// ---------------------------------------------------------------- cleaning

/// `CleaningCapability` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleaningCapability {
    /// At least one cleaner is installed: `clean_reference` can run.
    pub available: bool,
    /// Why not, when not: `no-cleaner` (none in this build), `not-installed`
    /// (known but not downloaded).
    pub reason: Option<&'static str>,
    pub cleaners: Vec<CleanerInfo>,
}

pub(crate) fn capability(cleaners: Vec<CleanerInfo>) -> CleaningCapability {
    let available = cleaners.iter().any(|c| c.installed);
    let reason = if available {
        None
    } else if cleaners.is_empty() {
        Some("no-cleaner")
    } else {
        Some("not-installed")
    };
    CleaningCapability {
        available,
        reason,
        cleaners,
    }
}

#[tauri::command]
pub async fn get_cleaning_capability(state: State<'_, AppState>) -> Result<CleaningCapability> {
    Ok(capability(state.engine.list_cleaners().await))
}

/// `CleanerProgress` in api.ts: bytes while `install_cleaner` downloads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanerProgress {
    pub cleaner: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

/// Downloads a cleaner's files, in the install slot every model shares.
#[tauri::command]
pub async fn install_cleaner(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<CleaningCapability> {
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    let (_guard, token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    let tracking = crate::installation::Tracking::start(
        &app,
        &state,
        &id,
        state
            .engine
            .list_cleaners()
            .await
            .iter()
            .find(|c| c.id == id)
            .map_or(id.as_str(), |c| c.name.as_str()),
    );
    let (progress_app, cleaner) = (app.clone(), id.clone());
    let progress = |p: cs_engine::models::DownloadProgress| {
        tracking.progress(Some(p.downloaded_bytes), Some(p.total_bytes), Some(&p.file));
        emit(
            &progress_app,
            EV_CLEANER_PROGRESS,
            CleanerProgress {
                cleaner: cleaner.clone(),
                downloaded_bytes: p.downloaded_bytes,
                total_bytes: p.total_bytes,
            },
        )
    };
    tracking.finish(unless_cancelled(
        state.engine.install_cleaner(&id, &progress, &token).await,
        &token,
    ))?;
    Ok(capability(state.engine.list_cleaners().await))
}

/// Deletes a cleaner's files. Refused at once while setup or an install
/// runs, and while a cleaning runs (it reads the model).
#[tauri::command]
pub async fn remove_cleaner(state: State<'_, AppState>, id: String) -> Result<CleaningCapability> {
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    if is_running(&state.model_install) {
        return Err(Error::ModelInstallRunning);
    }
    if is_running(&state.clean) {
        return Err(Error::CleanRunning);
    }
    state.engine.remove_cleaner(&id).await?;
    log::info!("cleaner {id} removed");
    Ok(capability(state.engine.list_cleaners().await))
}

/// `CleanProgress` in api.ts: while `clean_reference` runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanProgress {
    /// 0 to 1, over every stage.
    pub fraction: f32,
    /// The cleaner running (`CleanerInfo.id`) and its name.
    pub cleaner: String,
    pub cleaner_name: String,
}

/// Cleans the reference with every installed cleaner, keeps the original
/// next to the result and makes the cleaned version the reference. The
/// work of the command once the clip is read; split out for tests.
pub(crate) async fn clean_reference_in(
    engine: &cs_engine::Engine,
    clips: &ClipStore,
    progress: cs_engine::clean::ChainProgress,
    token: &CancellationToken,
) -> Result<CleanedReference> {
    let (take, generation) = clips
        .reference_for_cleaning()
        .ok_or(Error::NoClip(Slot::Reference))?;
    let rate = take.sample_rate;
    let (samples, cleaning) = unless_cancelled(
        engine
            .clean_audio(take.samples, rate, progress, token)
            .await,
        token,
    )?;
    if token.is_cancelled() {
        return Err(Error::Cancelled);
    }
    log::info!(
        "reference cleaned in {:.2} s: {}",
        cleaning.total_secs(),
        cleaning
            .stages
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let clip = clips
        .set_cleaned(generation, Clip::new(samples, rate), cleaning.clone())
        // A new take or import replaced the reference while it was cleaned.
        .ok_or(Error::Cancelled)?;
    Ok(CleanedReference { clip, cleaning })
}

/// `cleanReference` in api.ts.
#[tauri::command]
pub async fn clean_reference(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CleanedReference> {
    let (_guard, token) = TaskGuard::start(&state.clean).ok_or(Error::CleanRunning)?;
    let progress_app = app.clone();
    let progress: cs_engine::clean::ChainProgress =
        Arc::new(move |fraction, spec: &cs_engine::CleanerSpec| {
            emit(
                &progress_app,
                EV_CLEAN_PROGRESS,
                CleanProgress {
                    fraction,
                    cleaner: spec.id.into(),
                    cleaner_name: spec.name.into(),
                },
            )
        });
    clean_reference_in(&state.engine, &state.clips, progress, &token).await
}

#[tauri::command]
pub fn cancel_clean(state: State<'_, AppState>) {
    TaskGuard::cancel(&state.clean);
}

/// Makes one version of the cleaned reference the reference.
#[tauri::command]
pub fn choose_reference_version(
    state: State<'_, AppState>,
    version: ReferenceVersion,
) -> Result<ClipInfo> {
    state
        .clips
        .choose_version(version)
        .ok_or(Error::NoCleanedReference)
}

#[tauri::command]
pub async fn play_reference_version(
    app: AppHandle,
    state: State<'_, AppState>,
    version: ReferenceVersion,
) -> Result<u64> {
    let clip = state
        .clips
        .version(version)
        .ok_or(Error::NoCleanedReference)?;
    play(&state, &app, clip, Source::ReferenceVersion(version)).await
}

// ---------------------------------------------------------------- voice

pub(crate) fn voice_progress(app: &AppHandle) -> impl Fn(VoiceProgress) + Send + Sync + 'static {
    let app = app.clone();
    move |p| emit(&app, EV_VOICE_PROGRESS, p)
}

fn create_parent(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    }
    Ok(())
}

fn remove_reference_wav(path: PathBuf) {
    if let Err(e) = generated::remove_file(&path) {
        log::warn!("could not remove {}: {e}", path.display());
    }
}

#[tauri::command]
pub async fn list_voices(state: State<'_, AppState>) -> Result<Vec<Voice>> {
    let list = state.engine.list_voices().await;
    Ok(list.into_iter().map(Voice::from).collect())
}

/// Transcribes exactly what `create_voice` would send to OmniVoice (the
/// trimmed take, cut to at most 10 s by `clips::finalize`, or a video range kept whole). Nothing usable comes back as `""`.
#[tauri::command]
pub async fn transcribe_reference(
    app: AppHandle,
    state: State<'_, AppState>,
    language: String,
) -> Result<Transcription> {
    check_language(&language)?;
    let take = clip(&state, Slot::Reference)?;
    emit(
        &app,
        EV_VOICE_PROGRESS,
        VoiceProgress {
            stage: VoiceStage::Transcribing,
            message: None,
        },
    );
    let samples = blocking(move || stt_input(Slot::Reference, take)).await??;
    let mut t = state.engine.transcribe(samples, Some(language)).await?;
    t.text = voices::usable_transcript(&t.text);
    Ok(t)
}

/// What `create_voice` does with the text of the take: `None` when `model`
/// clones from the audio alone (whatever the UI sent is ignored), the
/// reference otherwise, which must then be present and, for a transcript,
/// not blank.
pub(crate) fn reference_for(
    model: ModelId,
    reference: Option<ReferenceText>,
) -> Result<Option<ReferenceText>> {
    if !model.needs_transcript() {
        return Ok(None);
    }
    match reference {
        None => Err(EngineError::TranscriptRequired(model).into()),
        Some(ReferenceText::Transcript { text }) if text.trim().is_empty() => {
            Err(Error::EmptyTranscript)
        }
        Some(r) => Ok(Some(r)),
    }
}

/// Writes the reference WAV, clones from it with `model`, and removes it
/// whatever the outcome (each model keeps what it needs in the voice
/// profile). Records the model as `settings.lastModelId`. `source`: the
/// video range the take came from, kept with the voice. `replace`: the
/// voice of the same name and model the new one takes the place of, when
/// the user chose to overwrite it (its id and references stay); without
/// it, a name and model already there is refused (`VoiceNameTaken`).
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn create_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    language: String,
    reference: Option<ReferenceText>,
    model: ModelId,
    source: Option<ReferenceSource>,
    replace: Option<String>,
) -> Result<Voice> {
    // Everything that can be refused is checked before any work; the engine
    // checks the model (installed, speaks the language) before Whisper runs.
    cs_engine::voices::normalize_voice_name(&name)?;
    check_language(&language)?;
    if !model.speaks(&language) {
        return Err(EngineError::LanguageUnsupported { model, language }.into());
    }
    let reference = reference_for(model, reference)?;
    let provenance = provenance(&state.clips, source)?;
    let take = clip(&state, Slot::Reference)?;
    let target = match replace.as_deref() {
        Some(id) => CloneTarget::Overwrite {
            id,
            name: &name,
            language: &language,
            model,
        },
        None => CloneTarget::New {
            name: &name,
            language: &language,
            model,
        },
    };
    let meta = clone_from_take(&app, &state, take, target, reference.as_ref(), provenance).await?;
    state.clips.drop_unchosen();
    log::info!(
        "voice {} ({}, {}) created, transcript {}: {:?}",
        meta.id,
        meta.language,
        meta.model,
        meta.ref_text_source.describe(),
        meta.ref_text
    );
    // The voice exists now: failing to remember the model must not hide it.
    if let Err(e) = update_settings(&state, |s| s.last_model_id = Some(model)).await {
        log::warn!("could not record the last model: {e}");
    }
    preload_in_background(&app, Some(meta.id.clone()));
    Ok(meta.into())
}

/// Re-clones voice `id` in place from the `reference` clip, with the voice's
/// own model and language: same id, name and creation time, new profile and
/// `source`. The old profile is kept until the new one is complete, so a
/// failure leaves the voice as it was. `lastModelId` is not touched: no
/// model was chosen.
#[tauri::command]
pub async fn reclone_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    reference: Option<ReferenceText>,
    source: Option<ReferenceSource>,
) -> Result<Voice> {
    let voice = state
        .engine
        .voice(&id)
        .await
        .ok_or_else(|| EngineError::VoiceNotFound(id.clone()))?;
    // The engine refuses a model that is not installed before any work.
    let reference = reference_for(voice.model, reference)?;
    let provenance = provenance(&state.clips, source)?;
    let take = clip(&state, Slot::Reference)?;
    let meta = clone_from_take(
        &app,
        &state,
        take,
        CloneTarget::Existing(&id),
        reference.as_ref(),
        provenance,
    )
    .await?;
    state.clips.drop_unchosen();
    log::info!(
        "voice {} ({}, {}) re-cloned, transcript {}: {:?}",
        meta.id,
        meta.language,
        meta.model,
        meta.ref_text_source.describe(),
        meta.ref_text
    );
    preload_in_background(&app, Some(meta.id.clone()));
    Ok(meta.into())
}

/// `cloneVoiceFromOriginal` in api.ts: a **new** voice named `name`, made
/// with `model` from the recording kept with voice `id`, in its language;
/// that voice stays as it is. `consent` is the New voice flow's checkbox,
/// asked again: refused without it, before any work. `transcript`: the
/// text the user checked, for a model that needs one (else the one kept,
/// else the speech-to-text model's).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn clone_voice_from_original(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    name: String,
    model: ModelId,
    transcript: Option<String>,
    consent: bool,
    replace: Option<String>,
) -> Result<Voice> {
    if !consent {
        return Err(cs_server::QueueError::ConsentRequired.into());
    }
    let progress = voice_progress(&app);
    let meta = state
        .engine
        .clone_from_original_over(
            &id,
            &name,
            model,
            transcript.as_deref(),
            replace.as_deref(),
            &progress,
        )
        .await?;
    log::info!(
        "voice {} ({}, {}) made from the recording kept with voice {id}",
        meta.id,
        meta.language,
        meta.model
    );
    if let Err(e) = update_settings(&state, |s| s.last_model_id = Some(model)).await {
        log::warn!("could not record the last model: {e}");
    }
    preload_in_background(&app, Some(meta.id.clone()));
    Ok(meta.into())
}

/// `transcribeVoiceOriginal` in api.ts: what the recording kept with voice
/// `id` says (the version that was cloned), by the active speech-to-text
/// model, for the user to check before `cloneVoiceFromOriginal`.
#[tauri::command]
pub async fn transcribe_voice_original(
    state: State<'_, AppState>,
    id: String,
) -> Result<Transcription> {
    let voice = state
        .engine
        .voice(&id)
        .await
        .ok_or_else(|| EngineError::VoiceNotFound(id.clone()))?;
    let kept = state
        .engine
        .voice_original(&id)
        .await
        .ok_or_else(|| EngineError::NoOriginal(id.clone()))?;
    let path = kept.used().to_path_buf();
    let samples = blocking(move || -> Result<Vec<f32>> {
        Ok(Clip::load_wav(&path)?
            .resample(WHISPER_SAMPLE_RATE)?
            .samples)
    })
    .await??;
    let mut t = state
        .engine
        .transcribe(samples, Some(voice.language))
        .await?;
    t.text = voices::usable_transcript(&t.text);
    Ok(t)
}

/// What the voice keeps about its reference: the source the UI sends back
/// (checked), and how the reference was cleaned, which only the clip store
/// knows (the version the user chose).
pub(crate) fn provenance(clips: &ClipStore, source: Option<ReferenceSource>) -> Result<Provenance> {
    Ok(Provenance {
        source: source.map(ReferenceSource::checked).transpose()?,
        cleaning: clips.chosen_cleaning(),
        uncleaned: None,
        group: None,
    })
}

/// Writes the take as the reference WAV, clones `target` from it, and
/// removes the WAV whatever the outcome. `reference`: `None` exactly when
/// the model needs no transcript. With a cleaning recorded, the reference
/// before it (the clip store's) is written beside it, for the voice to keep
/// as its original, and removed the same way.
pub(crate) async fn clone_from_take(
    app: &AppHandle,
    state: &AppState,
    take: Clip,
    target: CloneTarget<'_>,
    reference: Option<&ReferenceText>,
    mut provenance: Provenance,
) -> Result<VoiceMeta> {
    let wav = state.new_reference_wav();
    let uncleaned = match (&provenance.cleaning, &provenance.uncleaned) {
        (Some(_), None) => state
            .clips
            .uncleaned()
            .map(|clip| (clip, state.new_reference_wav())),
        _ => None,
    };
    if let Some((clip, path)) = uncleaned {
        let p = path.clone();
        let written = blocking(move || -> Result<()> {
            create_parent(&p)?;
            Ok(clip.save_wav(&p)?)
        })
        .await?;
        match written {
            Ok(()) => provenance.uncleaned = Some(path),
            Err(e) => log::warn!("the reference before cleaning could not be written: {e}"),
        }
    }
    let extra = provenance.uncleaned.clone();
    let result = clone_from_wav(app, state, take, &wav, target, reference, provenance).await;
    blocking(move || {
        remove_reference_wav(wav);
        if let Some(p) = extra {
            remove_reference_wav(p);
        }
    })
    .await?;
    result
}

async fn clone_from_wav(
    app: &AppHandle,
    state: &AppState,
    take: Clip,
    wav: &Path,
    target: CloneTarget<'_>,
    reference: Option<&ReferenceText>,
    provenance: Provenance,
) -> Result<VoiceMeta> {
    let path = wav.to_path_buf();
    // Whisper runs only in script mode; a transcript is used as typed, and a
    // model without transcript gets none.
    let for_whisper = matches!(reference, Some(ReferenceText::Script { .. }));
    let samples_16k = blocking(move || -> Result<Option<Vec<f32>>> {
        let reference = clips::prepare_reference(take)?;
        create_parent(&path)?;
        reference.save_wav(&path)?;
        Ok(if for_whisper {
            Some(reference.resample(WHISPER_SAMPLE_RATE)?.samples)
        } else {
            None
        })
    })
    .await??;
    let text = match (reference, samples_16k) {
        (Some(ReferenceText::Script { text }), Some(samples_16k)) => RefText::Recording {
            samples_16k,
            script: text,
        },
        (Some(ReferenceText::Transcript { text }), _) => RefText::Given(Some(text.trim())),
        (None, _) => RefText::Given(None),
        (Some(ReferenceText::Script { .. }), None) => {
            return Err(Error::Internal("reference samples missing".into()));
        }
    };
    let progress = voice_progress(app);
    Ok(state
        .engine
        .clone_voice_with(target, wav, text, provenance, &progress)
        .await?)
}

/// `updateVoiceTuning` in api.ts: `{"speed": 1.1}` (`null` resets), all or
/// nothing; the next sentence said with the voice uses it.
#[tauri::command]
pub async fn update_voice_tuning(
    state: State<'_, AppState>,
    id: String,
    tuning: serde_json::Map<String, serde_json::Value>,
) -> Result<Voice> {
    Ok(state.engine.set_voice_tuning(&id, &tuning).await?.into())
}

/// `deleteVoiceOriginal`: the user deletes the recording kept with a voice
/// (the voice and its profile stay). The window's command only: no tool
/// of the assistant or of agents reaches it.
#[tauri::command]
pub async fn delete_voice_original(state: State<'_, AppState>, id: String) -> Result<Voice> {
    Ok(state.engine.forget_original(&id).await?.into())
}

#[tauri::command]
pub async fn rename_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<Voice> {
    let voice = state.engine.rename_voice(&id, &name).await?;
    crate::active_voice::on_voice_renamed(&app, &voice.id, &voice.name);
    Ok(voice.into())
}

/// `renameVoices`: a whole name section renamed at once (every voice of
/// the name, one per model), all or nothing; refused with
/// `VoiceNameTaken` when the new name already exists with one of their
/// models (a rename never overwrites).
#[tauri::command]
pub async fn rename_voices(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
    name: String,
) -> Result<Vec<Voice>> {
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let voices = state.engine.rename_voices(&ids, &name).await?;
    for v in &voices {
        crate::active_voice::on_voice_renamed(&app, &v.id, &v.name);
    }
    Ok(voices.into_iter().map(Voice::from).collect())
}

/// `voiceNameConflicts`: the user's voices a new voice named `name` made
/// with each of `models` would collide with (same name, same model), for
/// the window to ask whether to overwrite them. Empty: the name is free
/// for those models (it may exist with others: the new voices join it).
#[tauri::command]
pub async fn voice_name_conflicts(
    state: State<'_, AppState>,
    name: String,
    models: Vec<ModelId>,
) -> Result<Vec<Voice>> {
    Ok(state
        .engine
        .name_conflicts(&name, &models)
        .await?
        .into_iter()
        .map(Voice::from)
        .collect())
}

/// Its generated audios stay; a voice already gone is not an error.
#[tauri::command]
pub async fn delete_voice(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<()> {
    // The assistant's own voice is never deleted, from the window either:
    // it would be left without a voice to answer with.
    if crate::voice_deletion::assistant_voice(&app)
        .await
        .as_deref()
        == Some(id.as_str())
    {
        return Err(Error::InvalidArgument(cs_lang::mt!(
            voice_model::ASSISTANT_VOICE_KEPT
        )));
    }
    already_gone_is_ok(state.engine.remove_voice(&id).await)?;
    forget_voice(&state, &id).await;
    crate::active_voice::on_voice_deleted(&app, &id);
    Ok(())
}

/// A deleted voice is no model's last voice any more.
pub(crate) async fn forget_voice(state: &AppState, id: &str) {
    if let Err(e) = update_settings(state, |s| forget_voice_in(s, id)).await {
        log::warn!("could not forget a deleted voice in the settings: {e}");
    }
}

pub(crate) fn forget_voice_in(s: &mut crate::settings::Settings, id: &str) {
    s.last_voice_by_model.retain(|_, v| v != id);
}

/// The engine succeeds for a missing voice but answers `VoiceNotFound` for
/// a malformed id; such an id cannot name a voice, so it is gone too.
fn already_gone_is_ok(result: cs_engine::Result<()>) -> Result<()> {
    match result {
        Err(EngineError::VoiceNotFound(_)) => Ok(()),
        r => Ok(r?),
    }
}

#[tauri::command]
pub async fn transcribe_dictation(
    state: State<'_, AppState>,
    language: String,
) -> Result<Transcription> {
    check_language(&language)?;
    let take = clip(&state, Slot::Dictation)?;
    let samples = blocking(move || stt_input(Slot::Dictation, take)).await??;
    let mut t = state.engine.transcribe(samples, Some(language)).await?;
    t.text = voices::usable_transcript(&t.text);
    Ok(t)
}

/// Adds a generated audio to the list; nothing is overwritten, not even an
/// entry with the same text (generation is not deterministic, so it is a new
/// take). Records the voice as `settings.lastVoiceId`. Speaks with the
/// voice's model; the engine refuses one that is no longer installed.
#[tauri::command]
pub async fn generate_speech(
    app: AppHandle,
    state: State<'_, AppState>,
    voice_id: String,
    text: String,
) -> Result<GeneratedClip> {
    let progress = voice_progress(&app);
    Ok(
        generate_into_list(&state, &voice_id, &text, speech_options(), &progress)
            .await?
            .clip,
    )
}

/// A generated audio just added to the list, with what the local API also
/// reports.
pub(crate) struct NewGenerated {
    pub clip: GeneratedClip,
    pub wav: PathBuf,
    pub generate_secs: f64,
}

/// `generate_speech` without the command: the Generate screen and the local
/// API (`speak`) both go through here, so an agent's audio lands in the
/// list exactly as the user's does.
pub(crate) async fn generate_into_list(
    state: &AppState,
    voice_id: &str,
    text: &str,
    options: GenerateOptions,
    progress: cs_engine::ProgressFn<'_>,
) -> Result<NewGenerated> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err(Error::EmptyText);
    }
    // Snapshot of the voice as it is now: the entry keeps its name even if
    // the voice is renamed or deleted later.
    let voice = state
        .engine
        .voice(voice_id)
        .await
        .ok_or_else(|| EngineError::VoiceNotFound(voice_id.to_string()))?;
    let created_at = now_ms();
    let store = state.generated.clone();
    let (id, wav) = blocking(move || store.reserve(created_at))
        .await?
        .map_err(|e| Error::io("generated audios", e))?;
    let result = state
        .engine
        .generate_speech(&voice.id, &text, &wav, options, progress)
        .await;
    let info = match result {
        Ok(info) => info,
        Err(e) => {
            // Without metadata the WAV is ignored anyway; do not leave it.
            let partial = wav.clone();
            let _ = blocking(move || generated::remove_file(&partial)).await;
            return Err(e.into());
        }
    };
    log::info!(
        "generated {:.1} s ({} Hz) with voice {} ({}) in {:.1} s",
        info.duration_secs,
        info.sample_rate,
        voice.id,
        info.model,
        info.elapsed_secs
    );
    state
        .speech_timings
        .generated(&wav, &info, "generated_clip");
    let clip = GeneratedClip {
        id,
        text,
        duration_secs: info.duration_secs as f32,
        created_at,
        voice_id: voice.id,
        voice_name: voice.name,
        language: voice.language,
        model: info.model,
        generation_secs: info.total_secs,
    };
    let store = state.generated.clone();
    let entry = clip.clone();
    let wav_for_err = wav.clone();
    blocking(move || store.commit(&entry))
        .await?
        .map_err(|e| Error::io(wav_for_err, e))?;
    // The audio exists now: failing to remember the voice must not hide it.
    let last = clip.voice_id.clone();
    if let Err(e) = update_settings(state, |s| s.last_voice_id = Some(last)).await {
        log::warn!("could not record the last voice: {e}");
    }
    Ok(NewGenerated {
        clip,
        wav,
        generate_secs: info.elapsed_secs,
    })
}

// ---------------------------------------------------------------- generated

#[tauri::command]
pub async fn list_generated(state: State<'_, AppState>) -> Result<Vec<GeneratedClip>> {
    let store = state.generated.clone();
    blocking(move || store.list())
        .await?
        .map_err(|e| Error::io("generated audios", e))
}

#[tauri::command]
pub async fn play_generated(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<u64> {
    let wav = generated_wav(&state, &id).await?;
    let clip = blocking(move || Clip::load_wav(&wav)).await??;
    play(&state, &app, clip, Source::Generated(id)).await
}

/// Generates and plays a short test sentence with a voice into a temporary
/// cache file (deleted once loaded) without adding it to the Generated list.
#[tauri::command]
pub async fn preview_cloned_voice(
    app: AppHandle,
    state: State<'_, AppState>,
    voice_id: String,
    text: String,
) -> Result<u64> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::InvalidArgument("test sentence is empty".into()));
    }
    let dir = state.engine.root().join("cache");
    let wav = dir.join(format!("voice-test-{}.wav", std::process::id()));
    let d = dir.clone();
    blocking(move || std::fs::create_dir_all(&d))
        .await?
        .map_err(|e| Error::io(dir, e))?;
    let info = state
        .engine
        .generate_speech(&voice_id, text, &wav, speech_options(), &|_| {})
        .await?;
    state.speech_timings.generated(&wav, &info, "voice_preview");
    let w = wav.clone();
    let clip = blocking(move || {
        let c = Clip::load_wav(&w);
        let _ = std::fs::remove_file(&w);
        c
    })
    .await??;
    play(&state, &app, clip, Source::VoicePreview(wav)).await
}

/// Copies the WAV as generated (mono 16-bit, at the rate of the model that
/// made it) to a path the user chose.
#[tauri::command]
pub async fn export_generated(state: State<'_, AppState>, id: String, path: String) -> Result<()> {
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err(Error::InvalidArgument(format!(
            "export path must be absolute: {}",
            path.display()
        )));
    }
    let wav = generated_wav(&state, &id).await?;
    blocking(move || {
        std::fs::copy(&wav, &path)
            .map(|_| ())
            .map_err(|e| Error::io(path, e))
    })
    .await??;
    Ok(())
}

/// Stops the audio if it is playing (`audio://playback-ended` still fires)
/// and removes its files. An audio already gone is not an error.
#[tauri::command]
pub async fn delete_generated(state: State<'_, AppState>, id: String) -> Result<()> {
    if state.clips.playing() == Some(Source::Generated(id.clone())) {
        let audio = state.audio.clone();
        blocking(move || audio.stop_playback()).await??;
    }
    let store = state.generated.clone();
    blocking(move || store.delete(&id))
        .await?
        .map_err(|e| Error::io("generated audio", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// The two OmniVoice profiles send exactly the two requests the old
    /// flag did: fast 10 steps with guidance 2.5, normal 16 steps.
    #[test]
    fn omnivoice_profiles_match_the_old_requests() {
        use cs_engine::model_params::{declared, omnivoice_request, resolve};
        let p = declared(cs_engine::ModelId::Omnivoice);
        assert_eq!(omnivoice_request(&resolve(&p, None)), (10, Some(2.5)));
        let normal = serde_json::json!({"profile": "normal"});
        assert_eq!(
            omnivoice_request(&resolve(&p, normal.as_object())),
            (16, None)
        );
        assert_eq!(speech_options(), GenerateOptions::default());
    }

    #[test]
    fn missing_device_falls_back_to_default() {
        let calls = RefCell::new(Vec::new());
        let op = |id: Option<&str>| {
            calls.borrow_mut().push(id.map(str::to_string));
            match id {
                Some("gone") => Err(AudioError::DeviceNotFound("gone".into())),
                Some("busy") => Err(AudioError::Busy("recording")),
                _ => Ok(7),
            }
        };
        let (r, stale) = with_fallback(Some("gone"), op);
        assert_eq!((r.unwrap(), stale), (7, true));
        assert_eq!(*calls.borrow(), [Some("gone".into()), None]);

        calls.borrow_mut().clear();
        let (r, stale) = with_fallback(Some("ok"), op);
        assert_eq!((r.unwrap(), stale), (7, false));
        assert_eq!(calls.borrow().len(), 1);

        // Other errors are not retried.
        let (r, stale) = with_fallback(Some("busy"), op);
        assert!(matches!(r, Err(AudioError::Busy(_))));
        assert!(!stale);
    }

    #[test]
    fn errors_are_plain_strings() {
        assert_eq!(
            serde_json::to_string(&Error::Cancelled).unwrap(),
            r#""cancelled""#
        );
        assert_eq!(
            Error::from(AudioError::NotRecording).to_string(),
            "Not recording."
        );
        assert_eq!(
            Error::from(EngineError::VoiceNotFound("x".into())).to_string(),
            "This voice does not exist any more."
        );
        assert_eq!(
            serde_json::to_string(&Error::EmptyTranscript).unwrap(),
            r#""The transcript is empty. Type what is said in the recording.""#
        );
        assert!(check_language("fr").is_ok());
        assert_eq!(
            check_language("../x").unwrap_err().to_string(),
            r#"Unknown language: "../x"."#
        );
    }

    #[test]
    fn one_task_at_a_time() {
        let slot = Mutex::new(None);
        TaskGuard::cancel(&slot); // nothing running: no-op
        let (guard, token) = TaskGuard::start(&slot).unwrap();
        assert!(TaskGuard::start(&slot).is_none());
        TaskGuard::cancel(&slot);
        assert!(token.is_cancelled());
        drop(guard);
        let (_guard, token) = TaskGuard::start(&slot).unwrap();
        assert!(!token.is_cancelled(), "a new run gets a new token");
    }

    #[test]
    fn import_empties_the_reference_and_fills_it_only_on_success() {
        let take = || Clip::new(vec![0.1; 16_000 * 5], 16_000);
        let store = ClipStore::default();
        let running = Mutex::new(None);

        // Refused while capturing: the reference stays.
        store.set(Slot::Reference, take());
        let rec = store.begin(Slot::Dictation).unwrap();
        assert!(matches!(
            begin_import(&store, &running),
            Err(Error::AlreadyRecording)
        ));
        assert!(store.get(Slot::Reference).is_some());
        store.abort(rec);

        // Starting empties it; a second import is refused and changes nothing.
        let (guard, _token) = begin_import(&store, &running).unwrap();
        assert!(store.get(Slot::Reference).is_none());
        assert!(matches!(
            begin_import(&store, &running),
            Err(Error::ImportRunning)
        ));
        // Failure (the command returns early): still empty.
        drop(guard);
        assert!(store.get(Slot::Reference).is_none());

        // Cancelled during the trim: empty, and the error is "cancelled".
        let (guard, token) = begin_import(&store, &running).unwrap();
        token.cancel();
        assert!(matches!(
            store_imported(&store, &token, take()),
            Err(Error::Cancelled)
        ));
        assert!(store.get(Slot::Reference).is_none());
        drop(guard);

        // Success: the trimmed clip is the reference.
        let (_guard, token) = begin_import(&store, &running).unwrap();
        let info = store_imported(&store, &token, take()).unwrap();
        let kept = store.get(Slot::Reference).unwrap();
        assert_eq!(kept.duration_secs(), info.duration_secs);
        assert!((info.duration_secs + info.trimmed_secs - 5.0).abs() < 1e-3);
        assert_eq!(info.cut_secs, 0.0);
        // Dictation is never touched.
        assert!(store.get(Slot::Dictation).is_none());
    }

    #[test]
    fn imported_reference_serialises_like_api_ts() {
        let r = ImportedReference {
            clip: ClipInfo {
                duration_secs: 9.5,
                trimmed_secs: 0.0,
                cut_secs: 2.5,
                noisy: false,
                snr_db: None,
            },
            source: VideoSource::new("youtu.be/dQw4w9WgXcQ", 60.0, 72.0, None)
                .unwrap()
                .into(),
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({"durationSecs":9.5,"trimmedSecs":0.0,"cutSecs":2.5,
                "source":{"kind":"video","url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                "videoId":"dQw4w9WgXcQ","title":null,"startSecs":60.0,"endSecs":72.0}})
        );
    }

    fn test_engine(root: &Path, with_cleaner: bool) -> cs_engine::Engine {
        let mut e = cs_engine::Engine::new(root, cs_engine::EngineOptions::default());
        if with_cleaner {
            e.register_cleaner(Arc::new(
                cs_engine::clean::test_double::TestCleaner::default(),
            ));
        }
        e
    }

    #[tokio::test]
    async fn without_an_installed_cleaner_the_option_is_unavailable() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = test_engine(tmp.path(), false);
        let cap = capability(engine.list_cleaners().await);
        // DeepFilterNet 3 is offered and not downloaded.
        assert!(!cap.available);
        assert_eq!(cap.reason, Some("not-installed"));
        assert_eq!(cap.cleaners.len(), 1);
        assert_eq!(cap.cleaners[0].id, "deepfilternet3");
        assert!(!cap.cleaners[0].installed);
        assert_eq!(
            serde_json::to_value(capability(Vec::new())).unwrap(),
            serde_json::json!({"available":false,"reason":"no-cleaner","cleaners":[]})
        );
        let clips = ClipStore::default();
        let token = CancellationToken::new();
        // Nothing to clean yet.
        assert!(matches!(
            clean_reference_in(&engine, &clips, Arc::new(|_, _| {}), &token).await,
            Err(Error::NoClip(Slot::Reference))
        ));
        clips.set(Slot::Reference, Clip::new(vec![0.1; 48_000], 16_000));
        let e = clean_reference_in(&engine, &clips, Arc::new(|_, _| {}), &token)
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "No cleaning model is installed yet.");
        // The reference is untouched and nothing is recorded.
        assert_eq!(clips.get(Slot::Reference).unwrap().samples.len(), 48_000);
        assert_eq!(provenance(&clips, None).unwrap(), Provenance::default());
        assert!(clips.choose_version(ReferenceVersion::Original).is_none());
        assert_eq!(
            Error::NoCleanedReference.to_string(),
            "The reference has not been cleaned, so there is no other version to choose."
        );
    }

    #[tokio::test]
    async fn the_clean_path_with_the_test_double() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = test_engine(tmp.path(), true);
        let cap = capability(engine.list_cleaners().await);
        assert!(cap.available && cap.reason.is_none());
        assert_eq!(cap.cleaners[1].id, "test-double");

        // A file import, then cleaning.
        let clips = ClipStore::default();
        let running = Mutex::new(None);
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/engine/testdata/audio/tone.mp3")
            .canonicalize()
            .unwrap();
        let imported = engine
            .import_file_audio(&fixture, 0.5, 3.5, &CancellationToken::new())
            .await
            .unwrap();
        let (_guard, token) = begin_import(&clips, &running).unwrap();
        let original = Clip::new(imported.audio.samples, imported.audio.sample_rate);
        store_imported(&clips, &token, original.clone()).unwrap();
        let stamp = cs_engine::media::FileStamp {
            size_bytes: imported.info.size_bytes,
            modified_ms: imported.info.modified_ms,
        };
        let source = file_source(&fixture, stamp, 0.5, 3.5).unwrap();
        let ReferenceSource::File(f) = &source else {
            panic!()
        };
        assert_eq!(f.file_name, "tone.mp3");
        assert_eq!(f.status(), FileStatus::Unchanged);

        let fractions = Arc::new(Mutex::new(Vec::new()));
        let seen = fractions.clone();
        let cleaned = clean_reference_in(
            &engine,
            &clips,
            Arc::new(move |f, _| seen.lock().unwrap().push(f)),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(fractions.lock().unwrap().last(), Some(&1.0));
        assert_eq!(cleaned.cleaning.stages[0].cleaner, "test-double");
        let json = serde_json::to_value(&cleaned).unwrap();
        assert_eq!(json["durationSecs"], serde_json::json!(3.0));
        assert_eq!(
            json["cleaning"]["stages"][0]["removes"],
            serde_json::json!(["noise"])
        );
        // Both versions are kept; the cleaned one is the reference.
        let now = clips.get(Slot::Reference).unwrap();
        assert_ne!(now, original);
        assert_eq!(now.samples.len(), original.samples.len());
        assert_eq!(clips.version(ReferenceVersion::Original).unwrap(), original);
        // Cloning would record the cleaning with the source...
        let p = provenance(&clips, Some(source.clone())).unwrap();
        assert_eq!(p.cleaning.as_ref(), Some(&cleaned.cleaning));
        assert_eq!(p.source.as_ref(), Some(&source));
        // ...or none once the original is chosen, and use the original.
        clips.choose_version(ReferenceVersion::Original).unwrap();
        assert_eq!(clips.get(Slot::Reference).unwrap(), original);
        assert_eq!(
            provenance(&clips, Some(source.clone())).unwrap().cleaning,
            None
        );
        clips.choose_version(ReferenceVersion::Cleaned).unwrap();
        // After the clone the unchosen version is dropped.
        clips.drop_unchosen();
        assert_eq!(clips.get(Slot::Reference).unwrap(), now);
        assert!(clips.version(ReferenceVersion::Original).is_none());

        // A cancelled cleaning leaves the reference as it was.
        clips.set(Slot::Reference, original.clone());
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert!(matches!(
            clean_reference_in(&engine, &clips, Arc::new(|_, _| {}), &cancelled).await,
            Err(Error::Cancelled)
        ));
        assert_eq!(clips.get(Slot::Reference).unwrap(), original);
        assert!(clips.version(ReferenceVersion::Cleaned).is_none());
    }

    #[test]
    fn import_errors_read_well() {
        assert_eq!(
            Error::ImportRunning.to_string(),
            "An import is already running."
        );
        let e = Error::from(EngineError::InvalidVideoUrl).to_string();
        assert!(e.starts_with("This is not a video or audio link"), "{e}");
        let e = Error::from(EngineError::VideoUnavailable("Private video".into())).to_string();
        assert_eq!(e, "This video cannot be downloaded: Private video");
    }

    #[test]
    fn deleting_a_missing_or_malformed_voice_succeeds() {
        assert!(already_gone_is_ok(Ok(())).is_ok());
        assert!(already_gone_is_ok(Err(EngineError::VoiceNotFound("../x".into()))).is_ok());
        let other = EngineError::Internal("disk full".into());
        assert!(already_gone_is_ok(Err(other)).is_err());
    }

    fn voice(id: &str) -> VoiceMeta {
        VoiceMeta {
            id: id.into(),
            name: id.into(),
            language: "fr".into(),
            model: ModelId::Zonos3Mini,
            ref_text: String::new(),
            ref_text_source: cs_engine::RefTextSource::None,
            created_unix: 0,
            engine: String::new(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        }
    }

    #[test]
    fn preloads_the_last_voice_else_the_newest() {
        let voices = [voice("new"), voice("old")];
        assert_eq!(voice_to_preload(Some("old"), &voices), Some("old"));
        // Deleted since, or never set: the newest, as the UI selects it.
        assert_eq!(voice_to_preload(Some("gone"), &voices), Some("new"));
        assert_eq!(voice_to_preload(None, &voices), Some("new"));
        assert_eq!(voice_to_preload(Some("old"), &[]), None);
    }

    #[test]
    fn reference_depends_on_the_model() {
        let script = || Some(ReferenceText::Script { text: "70".into() });
        let blank = || Some(ReferenceText::Transcript { text: " ".into() });
        // ZONOS3-Mini clones from the audio: whatever came is ignored.
        for r in [None, script(), blank()] {
            assert_eq!(reference_for(ModelId::Zonos3Mini, r).unwrap(), None);
        }
        // OmniVoice needs the text, and a transcript that says something.
        assert_eq!(
            reference_for(ModelId::Omnivoice, script()).unwrap(),
            script()
        );
        assert_eq!(
            reference_for(ModelId::Omnivoice, None)
                .unwrap_err()
                .to_string(),
            "The OmniVoice model needs the text of the reference recording."
        );
        assert!(matches!(
            reference_for(ModelId::Omnivoice, blank()),
            Err(Error::EmptyTranscript)
        ));
    }

    #[test]
    fn a_cancelled_task_rejects_with_cancelled() {
        let token = CancellationToken::new();
        assert_eq!(unless_cancelled(Ok(3), &token).unwrap(), 3);
        let failed = unless_cancelled::<()>(Err(EngineError::Internal("x".into())), &token);
        assert_eq!(failed.unwrap_err().to_string(), "Internal error: x");
        let cancelled = unless_cancelled::<()>(Err(EngineError::Cancelled), &token);
        assert!(matches!(cancelled, Err(Error::Cancelled)));
        // After a cancel, any failure is the cancel.
        token.cancel();
        let killed = unless_cancelled::<()>(
            Err(EngineError::Download {
                file: "a.gguf".into(),
                reason: "connection reset".into(),
            }),
            &token,
        );
        assert_eq!(
            serde_json::to_string(&killed.unwrap_err()).unwrap(),
            r#""cancelled""#
        );
    }

    #[test]
    fn setup_and_model_installs_see_each_other() {
        let setup = Mutex::new(None);
        let install = Mutex::new(None);
        assert!(!is_running(&setup) && !is_running(&install));
        let (guard, _token) = TaskGuard::start(&install).unwrap();
        assert!(is_running(&install));
        // A second install is refused at once, and setup checks the slot.
        assert!(TaskGuard::start(&install).is_none());
        assert!(!is_running(&setup));
        // Cancelling the install leaves setup alone, and the reverse.
        let (_setup_guard, setup_token) = TaskGuard::start(&setup).unwrap();
        TaskGuard::cancel(&install);
        assert!(!setup_token.is_cancelled());
        drop(guard);
        assert!(!is_running(&install));
        assert_eq!(
            Error::ModelInstallRunning.to_string(),
            "A model is already being installed."
        );
    }

    #[test]
    fn model_errors_read_well() {
        let cases = [
            (
                EngineError::ModelNotInstalled(ModelId::Zonos3Mini),
                "The ZONOS3-Mini model is not installed. Install it from the model list first.",
            ),
            (
                EngineError::LanguageUnsupported {
                    model: ModelId::Zonos3Mini,
                    language: "ja".into(),
                },
                r#"ZONOS3-Mini cannot speak this language ("ja")."#,
            ),
            (
                EngineError::TranscriptRequired(ModelId::Omnivoice),
                "The OmniVoice model needs the text of the reference recording.",
            ),
            (
                EngineError::InvalidReference("it is silent".into()),
                "The reference recording cannot be used: it is silent",
            ),
        ];
        for (e, text) in cases {
            assert_eq!(
                serde_json::to_value(Error::from(e)).unwrap(),
                serde_json::Value::String(text.into())
            );
        }
        let e = Error::from(EngineError::RuntimeInstall {
            model: "ZONOS3-Mini",
            reason: "CLONE_STUDIO_ZONOS3_BUILD is not set".into(),
        });
        assert!(
            e.to_string()
                .starts_with("Installing the ZONOS3-Mini runtime failed: ")
        );
    }

    #[test]
    fn model_progress_serialises_like_api_ts() {
        let p = ModelProgress {
            model: ModelId::Zonos3Mini,
            downloaded_bytes: Some(10),
            total_bytes: None,
            message: Some("model.gguf".into()),
        };
        assert_eq!(
            serde_json::to_string(&p).unwrap(),
            r#"{"model":"zonos3-mini","downloadedBytes":10,"totalBytes":null,"message":"model.gguf"}"#
        );
        assert_eq!(EV_MODEL_PROGRESS, "model://progress");
    }

    #[test]
    fn stt_events_match_api_ts() {
        assert_eq!(EV_STT_MODEL_PROGRESS, "stt-model://progress");
        let e = Error::from(EngineError::SttModelActive("Whisper base".into())).to_string();
        assert_eq!(
            e,
            "Whisper base is the speech-to-text model in use. Select another one before removing it."
        );
    }

    #[test]
    fn stt_input_matches_what_each_slot_sends() {
        // Dictation: resampled as recorded.
        let d = stt_input(Slot::Dictation, Clip::new(vec![0.1; 48_000], 48_000)).unwrap();
        assert_eq!(d.len(), 16_000);
        // Reference: the same rule as create_voice (too short is refused).
        assert!(matches!(
            stt_input(Slot::Reference, Clip::new(vec![0.1; 16_000], 16_000)),
            Err(Error::ReferenceTooShort(..))
        ));
        let r = stt_input(Slot::Reference, Clip::new(vec![0.1; 16_000 * 5], 16_000)).unwrap();
        assert_eq!(r.len(), 16_000 * 5);
    }

    #[test]
    fn setup_status_has_no_voice_fields() {
        let s = cs_engine::SetupStatus {
            zonos_model_ready: true,
            python_env_ready: true,
            omnivoice_model_ready: false,
            whisper_model_ready: true,
            voice_ready: true,
            voice_count: 2,
            voice_model_ready: true,
            speaker_model_ready: false,
            diarizer_model_ready: true,
        };
        let v = serde_json::to_value(SetupStatusDto::from(s)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"zonosModelReady":true,"pythonEnvReady":true,"omnivoiceModelReady":false,
                "whisperModelReady":true,"voiceModelReady":true,"voiceModelName": v["voiceModelName"],
                "voiceModelBytes": v["voiceModelBytes"], "voiceModel": v["voiceModel"],
                "voiceModelByLanguage": v["voiceModelByLanguage"],
                "fallbackVoiceModel": v["fallbackVoiceModel"],
                "voiceModelCandidates": v["voiceModelCandidates"],
                "installedVoiceModel": null, "speakerModelReady": false,
                "speakerModel": v["speakerModel"], "diarizerModelReady": true,
                "diarizerModel": v["diarizerModel"]})
        );
        assert_eq!(v["diarizerModel"]["bytes"], 139_310_336);
        assert_eq!(v["diarizerModel"]["licence"], "NVIDIA Open Model License");
        assert!(v["voiceModelBytes"].as_u64().unwrap() > 1_000_000_000);
        // The default depends on this machine (`first-voice.json`): the
        // policy's, named, with its licence; per language where it differs.
        let first = cs_engine::first_voice::policy().model();
        assert_eq!(v["voiceModel"]["id"], first.as_str());
        eprintln!(
            "default here: {first}, by language: {}",
            v["voiceModelByLanguage"]
        );
        assert_eq!(v["voiceModelName"], v["voiceModel"]["name"]);
        assert_eq!(v["voiceModel"]["licence"], "Apache-2.0");
        for (lang, id) in v["voiceModelByLanguage"].as_object().unwrap() {
            assert_ne!(id, first.as_str(), "{lang}");
            assert_eq!(
                id,
                cs_engine::first_voice::policy_for(lang).model().as_str()
            );
        }
        assert_eq!(v["fallbackVoiceModel"]["name"], "Kokoro");
        // The wizard's candidates: the policy's first, ZONOS3-Mini among
        // them, then the catalogue's.
        let c = v["voiceModelCandidates"].as_array().unwrap();
        assert_eq!(c[0]["id"], first.as_str());
        assert!(
            c.iter()
                .any(|m| m["id"] == "zonos3-mini" && m["codeLicence"] == "MIT")
        );
        assert!(c.iter().any(|m| m["id"] == "qwen3-tts-audiocpp"));
        let pocket = c.iter().find(|m| m["id"] == "pocket-tts").unwrap();
        assert_eq!(pocket["cloningNeedsToken"], true);
        assert!(pocket["bytesPerLanguage"].as_u64().unwrap() < 1_500_000_000);
        assert_eq!(v["speakerModel"]["bytes"], 29_596_979);
        assert_eq!(v["speakerModel"]["licence"], "Apache-2.0");
    }
}

// ---------------------------------------------------------------- artifacts

/// `listRuntimes` in api.ts: the runtimes the models share.
#[tauri::command]
pub async fn list_runtimes(
    state: State<'_, AppState>,
) -> Result<Vec<cs_engine::runtimes::RuntimeInfo>> {
    Ok(state.engine.runtimes().await)
}

/// The engine's rows, then the app's, with a total. Walks the whole data
/// directory (the venv alone is tens of thousands of files): a second or so.
#[tauri::command]
pub async fn list_artifacts(state: State<'_, AppState>) -> Result<Artifacts> {
    let mut items = state.engine.artifacts().await?;
    let data_dir = state.engine.root().to_path_buf();
    let generated = state.generated.dir().to_path_buf();
    let recordings = state.recordings_dir().to_path_buf();
    let settings = state.settings_path.clone();
    blocking(move || {
        let owner = data_dir.join(cs_engine::speaker::OWNER_DIR);
        items.extend(artifacts::app_rows(&AppPaths {
            generated: &generated,
            recordings: &recordings,
            settings: &settings,
            owner: &owner,
        }));
        // The user's task guides (`guides/`), once the folder exists.
        let guides = data_dir.join(cs_agent::guides::USER_FOLDER);
        if guides.exists() {
            let mut g = cs_engine::Artifact::measure(
                "guides",
                cs_engine::ArtifactKind::UserData,
                &guides,
                None,
            );
            g.installed = true;
            items.push(g);
        }
        // The user's language files (`lang/`), once the folder exists.
        let lang = data_dir.join(crate::languages::USER_FOLDER);
        if lang.exists() {
            let mut l = cs_engine::Artifact::measure(
                "languages",
                cs_engine::ArtifactKind::UserData,
                &lang,
                None,
            );
            l.installed = true;
            items.push(l);
        }
        // The user's messaging-site descriptors, once the folder exists.
        let sites = data_dir.join(cs_server::messaging_sites::USER_FOLDER);
        if sites.exists() {
            let mut m = cs_engine::Artifact::measure(
                "messaging-sites",
                cs_engine::ArtifactKind::UserData,
                &sites,
                None,
            );
            m.installed = true;
            items.push(m);
        }
        artifacts::summarise(&data_dir, items)
    })
    .await
}

/// Opens the file manager on `path` with it selected. Only paths under the
/// data directory are accepted.
#[tauri::command]
pub async fn reveal_path(state: State<'_, AppState>, path: String) -> Result<()> {
    let path = artifacts::checked_reveal_path(state.engine.root(), &path)?;
    blocking(move || {
        tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|e| Error::Reveal {
            message: e.to_string(),
            path,
        })
    })
    .await?
}
