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

//! Tauri host wiring for asynchronous development tasks (`cs_server::dev_tasks`),
//! the three CLI coding workers (`cs_agent::worker`), and bidirectional remote
//! channels (`TelegramChannel`, `DiscordChannel`) with local STT and Ogg/Opus TTS.

use async_trait::async_trait;
use cs_agent::channels::{
    DiscordChannel, DiscordConfig, LangProvider, RemoteBridge, RemoteBridgeHandle, TelegramChannel,
    TelegramConfig, VoiceSynthesizer, VoiceTranscriber,
};
use cs_agent::cli::CliKind;
use cs_agent::worker::{AcpCodingWorker, ClaudeCodingWorker, CodexCodingWorker, WorkerConfig};
use cs_engine::children::ChildRegistry;
use cs_lang::{Lang, tr};
use cs_server::channels::{AllowedSender, ChannelGuard, OutboundMessage, RemoteChannel};
use cs_server::dev_tasks::{
    CodingWorker, DevTaskManager, DevTaskStatus, DevTaskSummary, PermissionDecision, SettleAction,
    StartTaskRequest, WorkerError, WorkerLaunch, WorkerSession, WorktreePolicy,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

use crate::projects::Projects;
use crate::state::AppState;

/// `onDevTasksChanged` in api.ts.
pub const EV_DEV_TASKS_CHANGED: &str = "dev-tasks://changed";

const MAX_REMOTE_VOICE_SECS: f64 = 120.0;
const MAX_SPOKEN_SUMMARY_CHARS: usize = 360;

/// Resolves the user's installed vendor CLI on demand and starts the matching worker.
struct DiscoveredCodingWorker {
    kind: CliKind,
    app: AppHandle,
    registry: Arc<ChildRegistry>,
}

#[async_trait]
impl CodingWorker for DiscoveredCodingWorker {
    fn provider_id(&self) -> &'static str {
        self.kind.provider().as_str()
    }

    async fn start(&self, req: WorkerLaunch) -> Result<WorkerSession, WorkerError> {
        let configured = {
            let state = self.app.state::<AppState>();
            let s = state.settings.lock().await;
            s.assistant_providers
                .get(self.kind.provider())
                .cli_path
                .clone()
        };
        let home = cs_agent::cli::platform::user_home().unwrap_or_else(|| PathBuf::from("."));
        let program = cs_agent::cli::discover::locate(self.kind, configured.as_deref(), &home)
            .await
            .ok_or_else(|| WorkerError::MissingExecutable(self.kind.program().to_owned()))?;
        let config = WorkerConfig {
            program,
            home,
            registry: Some(Arc::clone(&self.registry)),
            env: Arc::new(|k| std::env::var_os(k)),
        };
        match self.kind {
            CliKind::Agy => AcpCodingWorker::new(config).start(req).await,
            CliKind::Codex => CodexCodingWorker::new(config).start(req).await,
            CliKind::Claude => ClaudeCodingWorker::new(config).start(req).await,
            // A brain of the assistant only: never registered as a worker.
            CliKind::Opencode => Err(WorkerError::Protocol(
                "opencode is not a coding worker".into(),
            )),
        }
    }
}

/// Managed Tauri state owning [`DevTaskManager`] and active remote channel bridges.
pub struct DevTasks {
    pub manager: Arc<DevTaskManager>,
    data_dir: PathBuf,
    telegram_bridge: tokio::sync::Mutex<Option<RemoteBridgeHandle>>,
    discord_bridge: tokio::sync::Mutex<Option<RemoteBridgeHandle>>,
}

impl DevTasks {
    pub fn new(app: &AppHandle, data_dir: &Path, registry: Arc<ChildRegistry>) -> Self {
        let workers: Vec<Arc<dyn CodingWorker>> = [CliKind::Claude, CliKind::Codex, CliKind::Agy]
            .into_iter()
            .map(|kind| {
                Arc::new(DiscoveredCodingWorker {
                    kind,
                    app: app.clone(),
                    registry: Arc::clone(&registry),
                }) as Arc<dyn CodingWorker>
            })
            .collect();

        let manager = Arc::new(DevTaskManager::new(data_dir, workers, Some(3)));

        // Relay task state changes to the desktop window and announce blocking
        // or completed tasks concisely aloud when the assistant is awake and idle.
        let mut rx = manager.subscribe();
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        crate::commands::emit(&handle, EV_DEV_TASKS_CHANGED, ());
                        let kind = match ev.task.status {
                            DevTaskStatus::NeedsInput(_) => Some(AnnounceKind::NeedsInput),
                            DevTaskStatus::Done { .. } => Some(AnnounceKind::Done),
                            DevTaskStatus::Failed { .. } => Some(AnnounceKind::Failed),
                            _ => None,
                        };
                        if let Some(kind) = kind {
                            let app = handle.clone();
                            let title = ev.task.title.clone();
                            tauri::async_runtime::spawn(async move {
                                announce_locally(&app, &title, kind).await;
                            });
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        crate::commands::emit(&handle, EV_DEV_TASKS_CHANGED, ());
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        Self {
            manager,
            data_dir: data_dir.to_path_buf(),
            telegram_bridge: tokio::sync::Mutex::new(None),
            discord_bridge: tokio::sync::Mutex::new(None),
        }
    }
}

#[derive(Clone, Copy)]
enum AnnounceKind {
    NeedsInput,
    Done,
    Failed,
}

async fn assistant_lang(app: &AppHandle) -> Lang {
    let state = app.state::<AppState>();
    let s = state.settings.lock().await;
    Lang::from_code(&crate::assistant::language_of(&s))
}

fn local_lang_provider(app: AppHandle) -> LangProvider {
    Arc::new(move || {
        let app = app.clone();
        Box::pin(async move { assistant_lang(&app).await })
    })
}

async fn announce_locally(app: &AppHandle, title: &str, kind: AnnounceKind) {
    let Some(assistant) = app.try_state::<crate::assistant::Assistant>() else {
        return;
    };
    if assistant.is_asleep() || crate::assistant::user_first(app) {
        return;
    }
    let (speak, lang) = {
        let state = app.state::<AppState>();
        let s = state.settings.lock().await;
        (
            s.assistant_speak,
            Lang::from_code(&crate::assistant::language_of(&s)),
        )
    };
    if !speak {
        return;
    }
    let phrase = match kind {
        AnnounceKind::NeedsInput => tr!(lang, dev_tasks::ANNOUNCE_NEEDS_INPUT, title = title),
        AnnounceKind::Done => tr!(lang, dev_tasks::ANNOUNCE_DONE, title = title),
        AnnounceKind::Failed => tr!(lang, dev_tasks::ANNOUNCE_FAILED, title = title),
    };
    let _ = crate::assistant::say_alone(app, &phrase).await;
}

fn local_voice_transcriber(app: AppHandle, cache_dir: PathBuf) -> VoiceTranscriber {
    Arc::new(move |ogg_bytes: Vec<u8>| {
        let app = app.clone();
        let cache_dir = cache_dir.clone();
        Box::pin(async move {
            let (engine, lang) = {
                let state = app.state::<AppState>();
                let s = state.settings.lock().await;
                (Arc::clone(&state.engine), s.assistant_language.clone())
            };
            tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
                std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let tmp = cache_dir.join(format!("in-{}-{stamp}.ogg", std::process::id()));
                std::fs::write(&tmp, &ogg_bytes).map_err(|e| e.to_string())?;
                let decoded = cs_engine::media::decode_range(&tmp, 0.0, MAX_REMOTE_VOICE_SECS);
                let _ = std::fs::remove_file(&tmp);
                let decoded = decoded.map_err(|e| e.to_string())?;
                let mono = cs_engine::zonos::audio::Mono {
                    samples: decoded.samples,
                    rate: decoded.sample_rate,
                };
                let samples_16k =
                    cs_engine::zonos::audio::resample(&mono, cs_engine::WHISPER_SAMPLE_RATE)
                        .map_err(|e| e.to_string())?;
                let res = engine
                    .transcriber()
                    .transcribe(&samples_16k.samples, lang.as_deref())
                    .map_err(|e| e.to_string())?;
                Ok(res.text)
            })
            .await
            .map_err(|e| e.to_string())?
        })
    })
}

/// Synthesizes a short summary with the assistant's cloned voice and encodes it
/// to Ogg/Opus via the main webview's WebCodecs encoder (`audio_encode::encode`).
/// Returns `None` gracefully when no voice or Opus encoder is available.
fn local_voice_synthesizer(app: AppHandle, cache_dir: PathBuf) -> VoiceSynthesizer {
    Arc::new(move |text: String| {
        let app = app.clone();
        let cache_dir = cache_dir.clone();
        Box::pin(async move {
            let trimmed: String = text.trim().chars().take(MAX_SPOKEN_SUMMARY_CHARS).collect();
            if trimmed.is_empty() {
                return None;
            }
            let voice_id = crate::voice_deletion::assistant_voice(&app).await?;
            let engine = Arc::clone(&app.state::<AppState>().engine);

            let dir = cache_dir.clone();
            let wav = tauri::async_runtime::spawn_blocking(move || -> Option<PathBuf> {
                std::fs::create_dir_all(&dir).ok()?;
                let stamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                Some(dir.join(format!("out-{}-{stamp}.wav", std::process::id())))
            })
            .await
            .ok()
            .flatten()?;

            if let Err(err) = engine
                .generate_speech(
                    &voice_id,
                    &trimmed,
                    &wav,
                    crate::commands::speech_options(),
                    &|_| {},
                )
                .await
            {
                let _ = std::fs::remove_file(&wav);
                log::warn!("dev-tasks: remote voice summary synthesis failed: {err}");
                return None;
            }

            let wav_read = wav.clone();
            let mono = tauri::async_runtime::spawn_blocking(move || {
                let res = cs_engine::zonos::audio::read_wav(&wav_read).ok();
                let _ = std::fs::remove_file(&wav_read);
                res
            })
            .await
            .ok()
            .flatten()?;

            let encoded = crate::audio_encode::encode(
                &crate::audio_encode::MainView(app),
                &mono.samples,
                mono.rate,
            )
            .await
            .ok()?;

            (encoded.ext == "ogg" && !encoded.bytes.is_empty()).then_some(encoded.bytes)
        })
    })
}

/// Starts, restarts, or stops the Telegram Bot bridge based on current settings.
pub async fn apply_telegram_settings(app: &AppHandle) {
    let Some(dev) = app.try_state::<DevTasks>() else {
        return;
    };
    let (enabled, token, user_id, chat_id, voice_summaries) = {
        let state = app.state::<AppState>();
        let s = state.settings.lock().await;
        (
            s.telegram_enabled,
            s.telegram_bot_token.clone(),
            s.telegram_allowed_user_id.clone(),
            s.telegram_chat_id.clone(),
            s.channels_voice_summaries,
        )
    };

    if let Some(old) = dev.telegram_bridge.lock().await.take() {
        old.stop();
    }

    if !enabled {
        return;
    }
    let (Some(bot_token), Some(allowed_user), Some(chat_id)) = (
        token.filter(|v| !v.is_empty()),
        user_id.filter(|v| !v.is_empty()),
        chat_id.filter(|v| !v.is_empty()),
    ) else {
        log::info!("dev-tasks: telegram enabled but missing token, user ID, or chat ID");
        return;
    };

    let channel = match TelegramChannel::new(TelegramConfig {
        bot_token,
        chat_id: chat_id.clone(),
        api_base: None,
        poll_timeout_secs: None,
    }) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            log::warn!("dev-tasks: could not build telegram channel: {e}");
            return;
        }
    };

    let guard = ChannelGuard::new(vec![AllowedSender {
        channel_id: "telegram".into(),
        user_id: allowed_user,
        chat_id: Some(chat_id),
    }]);
    let projects = app.try_state::<Projects>().map(|p| p.0.clone());
    let cache = dev.data_dir.join("cache").join("remote-voice");
    let transcriber = local_voice_transcriber(app.clone(), cache.clone());
    let synthesizer = voice_summaries.then(|| local_voice_synthesizer(app.clone(), cache));

    let handle = RemoteBridge {
        channel: channel as Arc<dyn RemoteChannel>,
        guard,
        manager: Arc::clone(&dev.manager),
        projects,
        transcriber: Some(transcriber),
        synthesizer,
        lang: Some(local_lang_provider(app.clone())),
    }
    .start();

    *dev.telegram_bridge.lock().await = Some(handle);
    log::info!("dev-tasks: telegram bidirectional bridge started");
}

/// Starts, restarts, or stops the Discord Bot bridge based on current settings.
pub async fn apply_discord_settings(app: &AppHandle) {
    let Some(dev) = app.try_state::<DevTasks>() else {
        return;
    };
    let (enabled, token, user_id, channel_id, voice_summaries) = {
        let state = app.state::<AppState>();
        let s = state.settings.lock().await;
        (
            s.discord_enabled,
            s.discord_bot_token.clone(),
            s.discord_allowed_user_id.clone(),
            s.discord_channel_id.clone(),
            s.channels_voice_summaries,
        )
    };

    if let Some(old) = dev.discord_bridge.lock().await.take() {
        old.stop();
    }

    if !enabled {
        return;
    }
    let (Some(bot_token), Some(allowed_user), Some(channel_id)) = (
        token.filter(|v| !v.is_empty()),
        user_id.filter(|v| !v.is_empty()),
        channel_id.filter(|v| !v.is_empty()),
    ) else {
        log::info!("dev-tasks: discord enabled but missing token, user ID, or channel ID");
        return;
    };

    let channel = match DiscordChannel::new(DiscordConfig {
        bot_token,
        channel_id: channel_id.clone(),
        api_base: None,
        gateway_url: None,
    }) {
        Ok(c) => Arc::new(c),
        Err(e) => {
            log::warn!("dev-tasks: could not build discord channel: {e}");
            return;
        }
    };

    let guard = ChannelGuard::new(vec![AllowedSender {
        channel_id: "discord".into(),
        user_id: allowed_user,
        chat_id: Some(channel_id),
    }]);
    let projects = app.try_state::<Projects>().map(|p| p.0.clone());
    let cache = dev.data_dir.join("cache").join("remote-voice");
    let transcriber = local_voice_transcriber(app.clone(), cache.clone());
    let synthesizer = voice_summaries.then(|| local_voice_synthesizer(app.clone(), cache));

    let handle = RemoteBridge {
        channel: channel as Arc<dyn RemoteChannel>,
        guard,
        manager: Arc::clone(&dev.manager),
        projects,
        transcriber: Some(transcriber),
        synthesizer,
        lang: Some(local_lang_provider(app.clone())),
    }
    .start();

    *dev.discord_bridge.lock().await = Some(handle);
    log::info!("dev-tasks: discord bidirectional bridge started");
}

#[tauri::command]
pub async fn list_dev_tasks(app: AppHandle) -> Result<Vec<DevTaskSummary>, String> {
    let dev = app.state::<DevTasks>();
    Ok(dev.manager.inbox().await)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_dev_task(
    app: AppHandle,
    project_id: String,
    title: String,
    goal: String,
    provider: Option<String>,
    model: Option<String>,
    policy: Option<WorktreePolicy>,
    notify_channels: Option<Vec<String>>,
) -> Result<DevTaskSummary, String> {
    let project = app
        .state::<Projects>()
        .0
        .get(&project_id)
        .await
        .map_err(|e| e.to_string())?;
    let folder = project
        .folder
        .ok_or_else(|| "Project has no approved Git repository folder".to_owned())?;
    let chosen_provider = provider.unwrap_or_else(|| project.provider.clone());
    let chosen_model = model.or_else(|| {
        (chosen_provider == project.provider)
            .then_some(project.model)
            .flatten()
    });
    let dev = app.state::<DevTasks>();
    let channels = notify_channels.unwrap_or_else(|| vec!["telegram".into(), "discord".into()]);
    let task = dev
        .manager
        .start_task(StartTaskRequest {
            project_id,
            repo_path: PathBuf::from(folder),
            title,
            goal,
            provider: chosen_provider,
            model: chosen_model,
            policy: policy.unwrap_or_default(),
            notify_channels: channels,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(task.summary())
}

#[tauri::command]
pub async fn reply_dev_task(
    app: AppHandle,
    task_id: String,
    text: String,
) -> Result<DevTaskSummary, String> {
    let dev = app.state::<DevTasks>();
    dev.manager
        .reply(&task_id, text)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn answer_dev_task_permission(
    app: AppHandle,
    task_id: String,
    request_id: String,
    decision: PermissionDecision,
) -> Result<DevTaskSummary, String> {
    let dev = app.state::<DevTasks>();
    dev.manager
        .answer_permission(&task_id, &request_id, decision)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cancel_dev_task(app: AppHandle, task_id: String) -> Result<DevTaskSummary, String> {
    let dev = app.state::<DevTasks>();
    dev.manager
        .cancel(&task_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn settle_dev_task(
    app: AppHandle,
    task_id: String,
    action: SettleAction,
) -> Result<DevTaskSummary, String> {
    let dev = app.state::<DevTasks>();
    dev.manager
        .settle(&task_id, action)
        .await
        .map_err(|e| e.to_string())
}

pub async fn run_telegram_test(app: &AppHandle) -> Result<String, String> {
    let (token, chat_id, lang) = {
        let state = app.state::<AppState>();
        let s = state.settings.lock().await;
        (
            s.telegram_bot_token.clone(),
            s.telegram_chat_id.clone(),
            Lang::from_code(&crate::assistant::language_of(&s)),
        )
    };
    let channel = TelegramChannel::new(TelegramConfig {
        bot_token: token.unwrap_or_default(),
        chat_id: chat_id.unwrap_or_default(),
        api_base: None,
        poll_timeout_secs: None,
    })
    .map_err(|e| e.to_string())?;
    let verified = tr!(lang, dev_tasks::TELEGRAM_VERIFIED);
    channel
        .send(OutboundMessage {
            task_id: String::new(),
            title: "Clone Studio".into(),
            text: verified.clone(),
            voice_ogg: None,
            actions: Vec::new(),
        })
        .await
        .map(|_| verified)
        .map_err(|e| e.to_string())
}

pub async fn run_discord_test(app: &AppHandle) -> Result<String, String> {
    let (token, channel_id, lang) = {
        let state = app.state::<AppState>();
        let s = state.settings.lock().await;
        (
            s.discord_bot_token.clone(),
            s.discord_channel_id.clone(),
            Lang::from_code(&crate::assistant::language_of(&s)),
        )
    };
    let channel = DiscordChannel::new(DiscordConfig {
        bot_token: token.unwrap_or_default(),
        channel_id: channel_id.unwrap_or_default(),
        api_base: None,
        gateway_url: None,
    })
    .map_err(|e| e.to_string())?;
    let verified = tr!(lang, dev_tasks::DISCORD_VERIFIED);
    channel
        .send(OutboundMessage {
            task_id: String::new(),
            title: "Clone Studio".into(),
            text: verified.clone(),
            voice_ogg: None,
            actions: Vec::new(),
        })
        .await
        .map(|_| verified)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn test_telegram_channel(app: AppHandle) -> Result<(), String> {
    run_telegram_test(&app).await.map(|_| ())
}

#[tauri::command]
pub async fn test_discord_channel(app: AppHandle) -> Result<(), String> {
    run_discord_test(&app).await.map(|_| ())
}
