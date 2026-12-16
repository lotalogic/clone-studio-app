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

//! The local API (cs-server's MCP server) wired into the app: its
//! [`Studio`] and [`HostAudio`] over the app's one `Engine`, devices and
//! lists; its life cycle (off by default, started from the settings); and
//! the UI commands of api.ts's "Local API" section, including the approval
//! of clone requests, which exists only here, as a Tauri command: the HTTP
//! side can queue a request, never answer it.

use async_trait::async_trait;
use cs_audio::Clip;
use cs_engine::ModelId;
use cs_engine::{CloneTarget, EngineError, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use cs_server::{
    AgentCloneQueue, ApiError, ApiResult, CloneEvent, CloneQueue, CloneRequest, Generated,
    HostAudio, LocalServer, Notify, Recorded, Studio, TokenCell, Tools,
};
use serde::Serialize;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::clips::{self, Slot, Source};
use crate::commands::{
    self, Direction, blocking, clone_from_take, emit, generate_into_list, on_device, reference_for,
    stt_input,
};
use crate::error::{Error, Result};
use crate::settings::{self, Settings};
use crate::settings_api::{one, patch_user};
use crate::state::AppState;
use crate::voices::{self, ReferenceText, Voice};

pub const EV_STATUS: &str = "local-api://status";
pub const EV_CLONE_REQUEST_ADDED: &str = "clone-request://added";
pub const EV_CLONE_REQUEST_RESOLVED: &str = "clone-request://resolved";
/// A generated audio was added by something other than the UI's own
/// `generate_speech` (an agent's `speak`).
pub const EV_GENERATED_ADDED: &str = "generated://added";
/// A voice was created by something other than the UI's own `create_voice`
/// (an approved clone request).
pub const EV_VOICE_ADDED: &str = "voice://added";

// ---------------------------------------------------------------- errors

/// The app's errors as agents see them: a code and the same English text
/// the UI shows.
pub(crate) fn api_error(e: Error) -> ApiError {
    let work = match &e {
        Error::Engine(en) => en.work_problem(),
        _ => None,
    };
    let a = api_error_untyped(e);
    match work {
        Some(w) if a.typed.is_none() => a.with_work(w),
        _ => a,
    }
}

fn api_error_untyped(e: Error) -> ApiError {
    let message = e.to_string();
    if let Error::Engine(en) = &e
        && let Some(m) = en.media_problem()
    {
        let code = match en {
            EngineError::InvalidVideoUrl
            | EngineError::LinkNotPublic
            | EngineError::PlaylistLink => cs_server::ErrorCode::InvalidArgument,
            EngineError::MediaNetwork(_)
            | EngineError::YtDlp(_)
            | EngineError::YtDlpUnavailable(_) => cs_server::ErrorCode::Failed,
            _ => cs_server::ErrorCode::Unavailable,
        };
        return ApiError::new(code, message).with_media(m);
    }
    match e {
        Error::Engine(EngineError::Range(r)) => ApiError::invalid(message).with_range(r),
        Error::EmptyText
        | Error::InvalidArgument(_)
        | Error::InvalidLanguage(_)
        | Error::Engine(EngineError::InvalidTuning(_)) => ApiError::invalid(message),
        Error::GeneratedNotFound | Error::Engine(EngineError::VoiceNotFound(_)) => {
            ApiError::not_found(message)
        }
        Error::AlreadyRecording
        | Error::SetupRunning
        | Error::ModelInstallRunning
        | Error::Audio(cs_audio::AudioError::Busy(_)) => ApiError::busy(message),
        Error::Engine(
            EngineError::ModelNotInstalled(_)
            | EngineError::ModelMissing(_)
            | EngineError::PythonEnvMissing,
        )
        | Error::Audio(
            cs_audio::AudioError::PermissionDenied(_)
            | cs_audio::AudioError::NoDefaultDevice(_)
            | cs_audio::AudioError::DeviceNotFound(_),
        ) => ApiError::unavailable(message),
        _ => ApiError::failed(message),
    }
}

// ---------------------------------------------------------------- studio

/// [`Studio`] over the app: the same engine, list and settings as the UI.
struct AppStudio {
    app: AppHandle,
    assistant: bool,
}

#[async_trait]
impl Studio for AppStudio {
    async fn set_model_params(
        &self,
        model: &str,
        patch: serde_json::Map<String, serde_json::Value>,
    ) -> ApiResult<serde_json::Map<String, serde_json::Value>> {
        // The in-app assistant only (outside agents read them): through the
        // settings' one apply path, as the user's change it asked for.
        if !self.assistant {
            return Err(ApiError::forbidden(
                "Model parameters are changed in the app, not by outside agents.",
            ));
        }
        let mut p = serde_json::Map::new();
        for (k, v) in patch {
            p.insert(format!("models.params.{model}.{k}"), v);
        }
        crate::settings_api::patch_user(&self.app, p)
            .await
            .map_err(|e| ApiError::invalid(e.to_string()))?;
        let id = cs_engine::ModelId::named(model)
            .ok_or_else(|| ApiError::invalid(format!("unknown model {model:?}")))?;
        Ok(self.app.state::<AppState>().engine.model_params(id))
    }

    async fn voices(&self) -> Vec<VoiceMeta> {
        self.app.state::<AppState>().engine.list_voices().await
    }

    async fn models(&self) -> Vec<ModelInfo> {
        self.app.state::<AppState>().engine.list_models().await
    }

    async fn model_install_plan(
        &self,
        model: cs_engine::ModelId,
        extra: &[String],
    ) -> Option<cs_engine::InstallPlan> {
        self.app
            .state::<AppState>()
            .engine
            .install_plan(model, extra)
            .await
    }

    async fn stt_models(&self) -> Vec<SttModelInfo> {
        self.app.state::<AppState>().engine.list_stt_models().await
    }

    async fn last_voice_id(&self) -> Option<String> {
        let state = self.app.state::<AppState>();
        let settings = state.settings.lock().await;
        settings.last_voice_id.clone()
    }

    async fn assistant_voice_id(&self) -> Option<String> {
        crate::voice_deletion::assistant_voice(&self.app).await
    }

    async fn default_voice_model(&self) -> Option<cs_engine::ModelId> {
        self.app
            .state::<AppState>()
            .settings
            .lock()
            .await
            .last_model_id
    }

    async fn timing_records(&self) -> Vec<cs_engine::stats::TimingRecord> {
        let store = self.app.state::<AppState>().engine.timings();
        tokio::task::spawn_blocking(move || store.read())
            .await
            .unwrap_or_default()
    }

    async fn user_lang(&self) -> cs_lang::Lang {
        let state = self.app.state::<AppState>();
        let s = state.settings.lock().await;
        cs_lang::Lang::from_code(&crate::assistant::language_of(&s))
    }

    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<Generated> {
        let state = self.app.state::<AppState>();
        // No `voice://progress`: the Generate screen would show an agent's
        // progress as its own.
        let g = generate_into_list(&state, voice_id, text, commands::speech_options(), &|_| {})
            .await
            .map_err(api_error)?;
        emit(&self.app, EV_GENERATED_ADDED, g.clip.clone());
        Ok(Generated {
            clip_id: g.clip.id,
            wav_path: g.wav,
            duration_secs: f64::from(g.clip.duration_secs),
            voice_id: g.clip.voice_id,
            voice_name: g.clip.voice_name,
            language: g.clip.language,
            model: g.clip.model,
            generate_secs: g.generate_secs,
        })
    }

    async fn transcribe(
        &self,
        samples_16k: Vec<f32>,
        language: Option<String>,
    ) -> ApiResult<Transcription> {
        let state = self.app.state::<AppState>();
        let mut t = state
            .engine
            .transcribe(samples_16k, language)
            .await
            .map_err(|e| api_error(e.into()))?;
        t.text = voices::usable_transcript(&t.text);
        Ok(t)
    }

    async fn set_voice_tuning(
        &self,
        voice_id: &str,
        patch: serde_json::Map<String, serde_json::Value>,
    ) -> ApiResult<VoiceMeta> {
        let state = self.app.state::<AppState>();
        let v = state
            .engine
            .set_voice_tuning(voice_id, &patch)
            .await
            .map_err(|e| api_error(e.into()))?;
        // The Voices screen reloads (the same event as deletions).
        crate::commands::emit(&self.app, crate::voice_deletion::EV_VOICES_CHANGED, ());
        Ok(v)
    }

    async fn add_preset_voice(
        &self,
        model: ModelId,
        preset: &str,
        name: Option<String>,
        language: Option<String>,
    ) -> ApiResult<VoiceMeta> {
        let state = self.app.state::<AppState>();
        let v = state
            .engine
            .add_preset_voice(model, preset, name.as_deref(), language.as_deref())
            .await
            .map_err(|e| api_error(e.into()))?;
        crate::commands::emit(&self.app, crate::voice_deletion::EV_VOICES_CHANGED, ());
        Ok(v)
    }

    async fn preview_preset(
        &self,
        model: ModelId,
        preset: &str,
        language: Option<String>,
    ) -> ApiResult<Generated> {
        let state = self.app.state::<AppState>();
        let wav = state
            .engine
            .preview_preset(model, preset, language.as_deref(), &|_| {})
            .await
            .map_err(|e| api_error(e.into()))?;
        let w = wav.clone();
        let secs = blocking(move || Clip::load_wav(&w).map(|c| c.duration_secs()))
            .await
            .map_err(api_error)?
            .map_err(|e| api_error(e.into()))?;
        let p = model.manifest().and_then(|m| m.preset(preset));
        Ok(Generated {
            // Not in the list of generated audios: a preview.
            clip_id: String::new(),
            wav_path: wav,
            duration_secs: f64::from(secs),
            voice_id: String::new(),
            voice_name: p.map(|p| p.name.clone()).unwrap_or_default(),
            language: language
                .or_else(|| p.map(|p| p.language.clone()))
                .unwrap_or_default(),
            model,
            generate_secs: 0.0,
        })
    }

    async fn load_tts_model(&self, model: ModelId) -> ApiResult<cs_server::LoadOutcome> {
        let state = self.app.state::<AppState>();
        let engine = &state.engine;
        let already = engine.tts_running(model).await && engine.active_model().await == Some(model);
        let before = engine.active_model().await;
        let mut was_running = None;
        if let Some(b) = before.filter(|b| *b != model)
            && engine.tts_running(b).await
        {
            was_running = Some(b);
        }
        let llm_before = engine.llm_loaded().await;
        let t = std::time::Instant::now();
        engine
            .preload_tts(model, &|_| {})
            .await
            .map_err(|e| api_error(e.into()))?;
        let mut unloaded = Vec::new();
        if let Some(b) = was_running {
            unloaded.push(b.display_name().to_string());
        }
        if llm_before && !engine.llm_loaded().await {
            unloaded.push("the local language model".to_string());
        }
        Ok(cs_server::LoadOutcome {
            already_loaded: already,
            unloaded,
            load_secs: t.elapsed().as_secs_f64(),
            device: engine.tts_device(model),
        })
    }

    async fn model_facts(&self) -> ApiResult<cs_server::ModelFacts> {
        let state = self.app.state::<AppState>();
        // The listener holds the voice detector while the microphone is open.
        let vad = self
            .app
            .try_state::<crate::handsfree::HandsFree>()
            .map(|h| h.status().mic_open);
        let report = state.engine.models_report(vad).await;
        let settings = state.settings.lock().await.clone();
        let local = state.engine.active_llm_model().id;
        Ok(cs_server::ModelFacts {
            report,
            brain: Some(crate::assistant::brain_info(&self.app, &settings, local)),
        })
    }

    async fn runtime_report(&self) -> ApiResult<cs_server::RuntimeReport> {
        let state = self.app.state::<AppState>();
        let vad = self
            .app
            .try_state::<crate::handsfree::HandsFree>()
            .map(|h| h.status().mic_open);
        let snapshot = state.engine.runtime_snapshot(vad).await;
        let turns = state.turn_history.recent();
        Ok(cs_server::RuntimeReport::from_engine(snapshot, turns))
    }
}

// ---------------------------------------------------------------- audio

/// [`HostAudio`] over cs-audio, with the devices chosen in the app.
struct AppAudio {
    app: AppHandle,
    /// The playback the API started, so `stop_speaking` leaves the user's
    /// own sounds alone.
    playback: Mutex<Option<u64>>,
    /// This instance serves the in-app assistant: what `speak` plays is its
    /// voice, so the presence gets a speech track for it.
    assistant: bool,
}

/// How long past its length a recording may take to come back before it is
/// stopped by hand (the device stalled).
const RECORD_GRACE: Duration = Duration::from_secs(5);

#[async_trait]
impl HostAudio for AppAudio {
    async fn play(&self, clip: &Generated) -> ApiResult<()> {
        let state = self.app.state::<AppState>();
        let wav = clip.wav_path.clone();
        let turn_id = if self.assistant {
            self.app
                .try_state::<crate::assistant::Assistant>()
                .and_then(|a| a.current_turn_id())
        } else {
            None
        };
        let (audio, track) = blocking(move || {
            Clip::load_wav(&wav).map(|c| {
                let track = turn_id.and_then(|t| crate::presence::prepare(&c, t));
                (c, track)
            })
        })
        .await
        .map_err(api_error)?
        .map_err(|e| api_error(e.into()))?;
        let id = commands::play_with_track(
            &state,
            &self.app,
            audio,
            Source::Generated(clip.clip_id.clone()),
            track,
        )
        .await
        .map_err(api_error)?;
        *self.playback.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        Ok(())
    }

    async fn stop(&self) -> ApiResult<bool> {
        let state = self.app.state::<AppState>();
        let ours = self
            .playback
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if ours.is_none() || state.clips.playing_id() != ours {
            return Ok(false);
        }
        let audio = state.audio.clone();
        blocking(move || audio.stop_playback())
            .await
            .map_err(api_error)?
            .map_err(|e| api_error(e.into()))?;
        Ok(true)
    }

    /// Records straight from cs-audio, without touching the app's clip
    /// slots: the user's reference and dictation stay as they are.
    async fn record(&self, secs: f32) -> ApiResult<Recorded> {
        let state = self.app.state::<AppState>();
        if state.clips.is_capturing() {
            return Err(ApiError::busy("Clone Studio is already recording."));
        }
        let (tx, rx) = tokio::sync::oneshot::channel::<Clip>();
        let tx = Arc::new(Mutex::new(Some(tx)));
        on_device(&state, Direction::Input, move |audio, dev| {
            let tx = tx.clone();
            audio.start_recording(
                dev,
                secs,
                |_| {},
                move |clip| {
                    if let Some(tx) = tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        let _ = tx.send(clip);
                    }
                },
            )
        })
        .await
        .map_err(api_error)?;
        log::info!("local API: recording {secs:.0} s from the microphone");
        let wait = Duration::from_secs_f32(secs) + RECORD_GRACE;
        let clip = match tokio::time::timeout(wait, rx).await {
            Ok(Ok(clip)) => clip,
            _ => {
                let audio = state.audio.clone();
                blocking(move || audio.stop_recording())
                    .await
                    .map_err(api_error)?
                    .map_err(|e| api_error(e.into()))?
            }
        };
        Ok(Recorded {
            samples: clip.samples,
            sample_rate: clip.sample_rate,
        })
    }
}

// ---------------------------------------------------------------- state

/// `LocalApiStatus` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalApiStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: u16,
    pub url: String,
    pub token: Option<String>,
    pub error: Option<String>,
    pub mcp_config: Option<String>,
}

/// The configuration an MCP client needs, as JSON: the `mcpServers` shape
/// that Claude Code (`.mcp.json`) and other clients read, with the token in
/// the Authorization header.
pub fn mcp_config(url: &str, token: &str) -> String {
    let v = serde_json::json!({
        "mcpServers": {
            "clone-studio": {
                "type": "http",
                "url": url,
                "headers": {"Authorization": format!("Bearer {token}")},
            }
        }
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn status_of(settings: &Settings, running: bool, error: Option<String>) -> LocalApiStatus {
    let url = cs_server::mcp_url(settings.local_api_port);
    LocalApiStatus {
        enabled: settings.local_api_enabled,
        running,
        port: settings.local_api_port,
        mcp_config: settings
            .local_api_token
            .as_deref()
            .map(|t| mcp_config(&url, t)),
        token: settings.local_api_token.clone(),
        url,
        error,
    }
}

#[derive(Default)]
struct ServerSlot {
    server: Option<LocalServer>,
    /// Why the enabled server is not running.
    error: Option<String>,
}

/// Managed by Tauri next to [`AppState`].
pub struct LocalApi {
    pub queue: Arc<CloneQueue>,
    token: TokenCell,
    tools: Tools,
    slot: tokio::sync::Mutex<ServerSlot>,
    stop_expiry: CancellationToken,
}

impl LocalApi {
    /// Clears the clone requests a previous run left (blocking: call it in
    /// the setup hook) and starts the expiry timer. The server itself is
    /// started by [`apply_settings`].
    pub fn new(app: &AppHandle, data_dir: &Path, settings: &Settings) -> Self {
        let events = app.clone();
        let notify: Notify = Arc::new(move |e| match e {
            CloneEvent::Added(r) => emit(&events, EV_CLONE_REQUEST_ADDED, r),
            CloneEvent::Resolved(r) => emit(&events, EV_CLONE_REQUEST_RESOLVED, r),
        });
        let queue = Arc::new(CloneQueue::new(data_dir.join("clone-requests"), notify));
        let stop_expiry = CancellationToken::new();
        tauri::async_runtime::spawn(queue.clone().run_expiry(stop_expiry.clone()));
        let tools = app_tools(app, &queue, false);
        Self {
            queue,
            token: TokenCell::new(settings.local_api_token.clone().unwrap_or_default()),
            tools,
            slot: tokio::sync::Mutex::new(ServerSlot::default()),
            stop_expiry,
        }
    }

    async fn status(&self, settings: &Settings) -> LocalApiStatus {
        let slot = self.slot.lock().await;
        let running = slot.server.as_ref().is_some_and(LocalServer::is_running);
        status_of(settings, running, slot.error.clone())
    }

    /// Stops the server and the expiry timer (app exit).
    pub async fn shutdown(&self) {
        self.stop_expiry.cancel();
        if let Some(s) = self.slot.lock().await.server.take() {
            s.stop().await;
        }
    }
}

/// The app's studio as the in-app assistant sees it (the stage's model
/// list reads the same facts as its tools).
pub(crate) fn app_studio(app: &AppHandle) -> Arc<dyn cs_server::Studio> {
    Arc::new(AppStudio {
        app: app.clone(),
        assistant: true,
    })
}

/// The tools over the app, as MCP serves them, for one caller: the MCP
/// server, or the in-app assistant (its own instance, so `stop_speaking`
/// only stops what that caller's `speak` started). The clone queue is
/// shared: requests from either land in the same approval flow, and the
/// [`AgentCloneQueue`] handle can only submit and read.
pub(crate) fn app_tools(app: &AppHandle, queue: &Arc<CloneQueue>, assistant: bool) -> Tools {
    let tools = Tools::new(
        Arc::new(AppStudio {
            app: app.clone(),
            assistant,
        }),
        Some(Arc::new(AppAudio {
            app: app.clone(),
            playback: Mutex::new(None),
            assistant,
        })),
        AgentCloneQueue::new(queue.clone()),
    )
    // The settings for both, with the same permissions; a window to show
    // views in only for the in-app assistant.
    .with_settings(Arc::new(crate::settings_api::AppSettingsHost {
        app: app.clone(),
    }));
    // For outside agents too: ids, kinds, times and handles, no name.
    // MCP callers (outside agents, the CLI brains' private instance) read
    // pseudonyms, never the names the app knows.
    let tools = match app.try_state::<AppState>() {
        Some(s) => tools
            .with_action_history(s.action_history.clone())
            .with_pseudonyms(s.pseudonyms.clone()),
        None => tools,
    };
    // A window to show views in, and voice deletion and model installs
    // confirmed by the user in it: only for the in-app assistant, never for
    // outside agents.
    if assistant {
        let tools = match app.try_state::<crate::stage::StageHost>() {
            Some(h) => tools
                .with_stage(h.stage.clone())
                .with_stage_window(h.window.clone())
                .with_workflows(h.workflows.clone()),
            None => tools,
        };
        tools
            .with_system_volume(Arc::new(crate::volume::AppVolume(app.clone())))
            .with_audio_devices(Arc::new(crate::audio_devices::AppAudioDevices {
                app: app.clone(),
            }))
            .with_speech_timings(app.state::<AppState>().speech_timings.clone())
            .with_brains(Arc::new(crate::brains::AppBrains(app.clone())))
            .with_views(Arc::new(crate::settings_api::AppViews { app: app.clone() }))
            .with_voice_deletion(Arc::new(crate::voice_deletion::AppVoiceDeletion {
                app: app.clone(),
            }))
            .with_model_install(Arc::new(crate::model_requests::AppModelInstall {
                app: app.clone(),
            }))
            // A catalogue entry for an unknown model, accepted by the user.
            .with_model_entries(Arc::new(crate::model_entries::AppModelEntries::new(
                app.clone(),
            )))
            // Offered while `assistant.web` is on.
            .with_page(Arc::new(crate::page::AppPages { app: app.clone() }))
            .with_model_removal(Arc::new(crate::model_requests::AppModelRemoval {
                app: app.clone(),
            }))
            .with_voice_models(Arc::new(crate::voice_model::AppVoiceModels {
                app: app.clone(),
            }))
    } else {
        tools
    }
}

/// Starts, stops or restarts the server to match the settings, and emits
/// the status. A port in use is not an error of the command: the status
/// says so (`running: false`, `error`).
pub async fn apply_settings(app: &AppHandle) -> LocalApiStatus {
    let state = app.state::<AppState>();
    let api = app.state::<LocalApi>();
    let settings = state.settings.lock().await.clone();
    {
        let mut slot = api.slot.lock().await;
        let keep = slot.server.as_ref().is_some_and(|s| {
            settings.local_api_enabled
                && s.is_running()
                && s.addr().port() == settings.local_api_port
        });
        if !keep {
            if let Some(s) = slot.server.take() {
                s.stop().await;
                log::info!("local API stopped");
            }
            slot.error = None;
            if settings.local_api_enabled {
                api.token
                    .set(settings.local_api_token.clone().unwrap_or_default());
                match cs_server::start(
                    api.tools.clone(),
                    settings.local_api_port,
                    api.token.clone(),
                )
                .await
                {
                    Ok(s) => slot.server = Some(s),
                    Err(e) => {
                        log::warn!("local API: {e}");
                        slot.error = Some(e.to_string());
                    }
                }
            }
        }
    }
    let status = api.status(&settings).await;
    emit(app, EV_STATUS, status.clone());
    status
}

/// The token changed in the settings: the server takes it at once (clients
/// with the old one are refused), and the status shows it.
pub async fn token_changed(app: &AppHandle) {
    let state = app.state::<AppState>();
    let api = app.state::<LocalApi>();
    let settings = state.settings.lock().await.clone();
    api.token
        .set(settings.local_api_token.clone().unwrap_or_default());
    let status = api.status(&settings).await;
    emit(app, EV_STATUS, status);
}

// ---------------------------------------------------------------- commands

#[tauri::command]
pub async fn get_local_api_status(
    state: State<'_, AppState>,
    api: State<'_, LocalApi>,
) -> Result<LocalApiStatus> {
    let settings = state.settings.lock().await.clone();
    Ok(api.status(&settings).await)
}

/// Turns the local API on or off and saves the choice. The first time it
/// is turned on, a token is generated.
#[tauri::command]
pub async fn set_local_api_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    api: State<'_, LocalApi>,
    enabled: bool,
) -> Result<LocalApiStatus> {
    patch_user(&app, one("localApi.enabled", enabled)).await?;
    log::info!("local API {}", if enabled { "enabled" } else { "disabled" });
    let settings = state.settings.lock().await.clone();
    Ok(api.status(&settings).await)
}

/// Saves the port (1024 to 65535) and restarts the server on it if it runs.
#[tauri::command]
pub async fn set_local_api_port(
    app: AppHandle,
    state: State<'_, AppState>,
    api: State<'_, LocalApi>,
    port: u16,
) -> Result<LocalApiStatus> {
    if !settings::valid_port(port) {
        return Err(Error::InvalidArgument(format!(
            "the port must be between 1024 and 65535, not {port}"
        )));
    }
    patch_user(&app, one("localApi.port", port)).await?;
    let settings = state.settings.lock().await.clone();
    Ok(api.status(&settings).await)
}

/// Replaces the token. Takes effect at once: clients configured with the
/// old one are refused until they get the new one.
#[tauri::command]
pub async fn regenerate_local_api_token(
    app: AppHandle,
    state: State<'_, AppState>,
    api: State<'_, LocalApi>,
) -> Result<LocalApiStatus> {
    crate::settings_api::run_action(&app, "localApi.regenerateToken", cs_server::Actor::User)
        .await?;
    let settings = state.settings.lock().await.clone();
    Ok(api.status(&settings).await)
}

#[tauri::command]
pub async fn list_clone_requests(api: State<'_, LocalApi>) -> Result<Vec<CloneRequest>> {
    let queue = api.queue.clone();
    blocking(move || queue.list()).await
}

/// Plays a pending request's recording, for the user to hear whose voice
/// it is before answering.
#[tauri::command]
pub async fn play_clone_request(
    app: AppHandle,
    state: State<'_, AppState>,
    api: State<'_, LocalApi>,
    id: String,
) -> Result<u64> {
    let queue = api.queue.clone();
    let rid = id.clone();
    let clip = blocking(move || -> Result<Clip> {
        let wav = queue.pending_wav(&rid)?;
        Ok(Clip::load_wav(&wav)?)
    })
    .await??;
    commands::play(&state, &app, clip, Source::CloneRequest(id)).await
}

#[tauri::command]
pub async fn reject_clone_request(
    app: AppHandle,
    api: State<'_, LocalApi>,
    id: String,
) -> Result<CloneRequest> {
    let queue = api.queue.clone();
    let rejected = blocking(move || queue.reject(&id)).await??;
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::approval_declined("voice_clone", None),
    );
    Ok(rejected)
}

/// The user approves a clone request. `consent` is the same checkbox as in
/// the New voice flow and must be true. Clones as `create_voice` does (the
/// recording trimmed and cut like a recorded take, `voice://progress`
/// events), then resolves with the request in state `approved`. If cloning
/// fails the request ends `failed` and the command rejects with the reason.
#[tauri::command]
pub async fn approve_clone_request(
    app: AppHandle,
    state: State<'_, AppState>,
    api: State<'_, LocalApi>,
    id: String,
    consent: bool,
    name: Option<String>,
    replace: Option<String>,
) -> Result<CloneRequest> {
    // A name and model already there is never overwritten silently: the
    // request stays pending until the user, in the window, overwrites the
    // voice (`replace`, its id) or gives another name.
    if let Some(r) = api.queue.get(&id) {
        let name = name.clone().unwrap_or(r.name.clone());
        let taken = state.engine.name_conflicts(&name, &[r.model]).await?;
        if let Some(v) = taken.first()
            && replace.as_deref() != Some(v.id.as_str())
        {
            return Err(cs_engine::EngineError::VoiceNameTaken {
                name: v.name.clone(),
                model: v.model,
            }
            .into());
        }
    }
    let queue = api.queue.clone();
    let rid = id.clone();
    let mut job = blocking(move || queue.approve(&rid, consent)).await??;
    if let Some(n) = name {
        job.name = cs_engine::voices::normalize_voice_name(&n)?;
    }
    let outcome = clone_approved(&app, &state, &job, replace.as_deref()).await;
    let queue = api.queue.clone();
    let result = outcome
        .as_ref()
        .map(|m| m.id.clone())
        .map_err(|e| e.to_string());
    let resolved = blocking(move || queue.finish(&id, result)).await?;
    let meta = outcome?;
    log::info!(
        "voice {} ({}, {}) created from an approved clone request",
        meta.id,
        meta.language,
        meta.model
    );
    emit(&app, EV_VOICE_ADDED, Voice::from(meta.clone()));
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::approval_confirmed("voice_clone", Some(&meta.name)),
    );
    commands::preload_in_background(&app, Some(meta.id));
    resolved.ok_or_else(|| Error::Internal("the clone request vanished".into()))
}

/// The New voice pipeline on a request's recording.
async fn clone_approved(
    app: &AppHandle,
    state: &AppState,
    job: &cs_server::ApprovedClone,
    replace: Option<&str>,
) -> Result<VoiceMeta> {
    let wav = job.wav.clone();
    // Trimmed and cut to 10 s at a pause, exactly like a recorded take.
    let take = blocking(move || -> Result<Clip> {
        let clip = Clip::load_wav(&wav)?;
        Ok(clips::finalize(Slot::Reference, clip).0)
    })
    .await??;
    let reference = match (job.model.needs_transcript(), &job.transcript) {
        (false, _) => None,
        (true, Some(text)) => Some(ReferenceText::Transcript { text: text.clone() }),
        (true, None) => Some(ReferenceText::Transcript {
            text: transcribe_take(state, &take, &job.language).await?,
        }),
    };
    let reference = reference_for(job.model, reference)?;
    let target = match replace {
        Some(id) => CloneTarget::Overwrite {
            id,
            name: &job.name,
            language: &job.language,
            model: job.model,
        },
        None => CloneTarget::New {
            name: &job.name,
            language: &job.language,
            model: job.model,
        },
    };
    clone_from_take(
        app,
        state,
        take,
        target,
        reference.as_ref(),
        cs_engine::Provenance::default(),
    )
    .await
}

/// What the request's recording says, for a model that needs it when the
/// agent gave no transcript.
async fn transcribe_take(state: &AppState, take: &Clip, language: &str) -> Result<String> {
    let take = take.clone();
    let samples = blocking(move || stt_input(Slot::Reference, take)).await??;
    let t = state
        .engine
        .transcribe(samples, Some(language.to_string()))
        .await?;
    let text = voices::usable_transcript(&t.text);
    if text.is_empty() {
        return Err(Error::EmptyTranscript);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::ModelId;

    #[test]
    fn status_serialises_like_api_ts() {
        let mut s = Settings::default();
        assert_eq!(
            serde_json::to_value(status_of(&s, false, None)).unwrap(),
            serde_json::json!({"enabled": false, "running": false, "port": 47615,
                "url": "http://127.0.0.1:47615/mcp", "token": null, "error": null,
                "mcpConfig": null})
        );
        s.local_api_enabled = true;
        s.local_api_token = Some("tok".into());
        let v = serde_json::to_value(status_of(&s, false, Some("Port busy".into()))).unwrap();
        assert_eq!(v["token"], "tok");
        assert_eq!(v["error"], "Port busy");
        let cfg: serde_json::Value =
            serde_json::from_str(v["mcpConfig"].as_str().unwrap()).unwrap();
        assert_eq!(
            cfg,
            serde_json::json!({"mcpServers": {"clone-studio": {"type": "http",
                "url": "http://127.0.0.1:47615/mcp",
                "headers": {"Authorization": "Bearer tok"}}}})
        );
    }

    #[test]
    fn event_names_match_api_ts() {
        assert_eq!(EV_STATUS, "local-api://status");
        assert_eq!(EV_CLONE_REQUEST_ADDED, "clone-request://added");
        assert_eq!(EV_CLONE_REQUEST_RESOLVED, "clone-request://resolved");
        assert_eq!(EV_GENERATED_ADDED, "generated://added");
        assert_eq!(EV_VOICE_ADDED, "voice://added");
    }

    #[test]
    fn app_errors_map_to_api_codes() {
        use cs_server::ErrorCode::*;
        let code = |e: Error| api_error(e).code;
        assert_eq!(code(Error::EmptyText), InvalidArgument);
        assert_eq!(
            code(EngineError::VoiceNotFound("x".into()).into()),
            NotFound
        );
        assert_eq!(code(Error::AlreadyRecording), Busy);
        assert_eq!(
            code(EngineError::ModelNotInstalled(ModelId::Zonos3Mini).into()),
            Unavailable
        );
        assert_eq!(code(Error::Internal("x".into())), Failed);
        let e = api_error(Error::EmptyText);
        assert_eq!(e.message, "There is no text to speak.");
    }

    #[test]
    fn queue_errors_read_well() {
        assert_eq!(
            Error::from(cs_server::QueueError::ConsentRequired).to_string(),
            "Cloning a voice requires the explicit consent of the person whose voice it is."
        );
        assert_eq!(
            Error::from(cs_server::QueueError::NotPending(
                cs_server::CloneState::Expired
            ))
            .to_string(),
            "This clone request is expired and can no longer be answered."
        );
    }
}
