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

//! The stage wired into the app (`docs/stage.md`): its server, started
//! with the app from the settings (`stage.enabled`, on by default; its own
//! port and token); the workflows' host over the same command functions
//! the New voice screens call; the approval cards over the same approval
//! commands as the window's dialogs; the browser window; and what the page
//! follows (presence, spectrum frames, captions, toasts).

use async_trait::async_trait;
use cs_audio::{Clip, SpectrumFrame, envelope_byte};
use cs_engine::zonos::audio::Mono;
use cs_engine::{ModelId, ModelInfo, ReferenceSource, VoiceMeta};
use cs_server::reference::{
    CleanedFacts, CleaningOffer, FrameSink, HostClip, MIN_SPEECH_SECS, PlayEnd, Played, ProbedFile,
    ReferenceFacts, ReferenceHost, ReferenceKind,
};
use cs_server::stage::{
    Approval, ApprovalHost, AudioSource, Consent, Decision, Framing, PresenceHost, PresenceState,
    PresenceStyle, PressAction, Role, Stage, StageServer, StageWindow, StaticFiles, Tone, browser,
};
use cs_server::workflows::{Outcome, VoiceOrder, VoiceText, WorkflowHost, Workflows};
use cs_server::{ApiError, ApiResult, TokenCell};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Listener, Manager};

use crate::assistant::{self, Phase};
use crate::clips::{ReferenceVersion, Slot};
use crate::commands::{self, blocking};
use crate::error::Result;
use crate::handsfree::HfState;
use crate::local_api::{self, api_error};
use crate::settings::{PresenceStyle as AppStyle, Settings, StageSurface};
use crate::state::AppState;
use crate::voices::ReferenceText;

/// Managed by Tauri next to [`AppState`].
pub struct StageHost {
    brain_refresh: Arc<tokio::sync::Notify>,
    models_refresh: Arc<tokio::sync::Notify>,
    pub stage: Arc<Stage>,
    pub workflows: Arc<Workflows>,
    pub window: Arc<AppWindow>,
    token: TokenCell,
    server: tokio::sync::Mutex<Option<StageServer>>,
    error: Mutex<Option<String>>,
    /// How the reference was made, and its source for the voice to keep.
    made: Mutex<Option<(ReferenceKind, Option<ReferenceSource>)>>,
    /// The ready-made voice's sample prepared last (`HostClip::Designed`).
    designed: Mutex<Option<String>>,
    cache: PathBuf,
}

impl StageHost {
    /// How the reference being prepared was made (a voice isolated from a
    /// video: kind video, its source with the pieces).
    pub(crate) fn set_made(&self, kind: ReferenceKind, source: Option<ReferenceSource>) {
        *lock(&self.made) = Some((kind, source));
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The workflows the app must register: cs-server's own built-ins and
/// every workflow a scene or another workflow hands over to (a hand-over to
/// a workflow the app lacks fails at run time only).
pub const REQUIRED_WORKFLOWS: &[&str] = &[
    "clone_voice",
    "isolate_voices",
    "browse_directory",
    "audio_workbench",
    "open_files",
    "send_voice_message",
    "generated_audio",
    "choose_voice_for_model",
    "ask_brain",
    "models_list",
    "choose_brain",
    "watch_discussion",
    "reply_draft",
    "edit_watch",
    "outreach",
];

/// Of [`REQUIRED_WORKFLOWS`] and cs-server's hand-over targets, those
/// `names` lacks.
pub fn missing_workflows(names: &[&str]) -> Vec<&'static str> {
    REQUIRED_WORKFLOWS
        .iter()
        .chain(cs_server::workflows::open_files::HANDOVER_TARGETS.iter())
        .copied()
        .filter(|w| !names.contains(w))
        .collect()
}

pub fn style_of(s: AppStyle) -> PresenceStyle {
    match s {
        AppStyle::Ring => PresenceStyle::Ring,
        AppStyle::Bars => PresenceStyle::Bars,
        AppStyle::Wave => PresenceStyle::Wave,
        AppStyle::Orb => PresenceStyle::Orb,
        AppStyle::Prism => PresenceStyle::Prism,
    }
}

impl StageHost {
    pub fn new(app: &AppHandle, data_dir: &Path, settings: &Settings) -> Self {
        let stage = Stage::new(&assistant::language_of(settings));
        // The page's own words follow the interface language when it is
        // chosen; the step texts the host builds stay in the assistant's.
        stage.set_ui_locale(crate::ui_language::explicit(settings).as_deref());
        stage.set_style(style_of(settings.presence_style));
        stage.set_captions(settings.stage_captions);
        crate::volume::connect(app, &stage);
        let clear_app = app.clone();
        stage.on_active_voice_clear(Arc::new(move || {
            crate::active_voice::clear_from_stage(&clear_app);
        }));
        let stop_watch_app = app.clone();
        stage.on_work_stop(Arc::new(move || {
            crate::watch_discussion::stop(&stop_watch_app);
            crate::outreach::stop(&stop_watch_app);
        }));
        let edit_watch_app = app.clone();
        stage.on_work_edit(Arc::new(move || {
            crate::watch_discussion::open_edit(&edit_watch_app);
        }));
        connect_install_shown(app, &stage);
        connect_install_actions(app, &stage);
        connect_attention(app, &stage);
        stage.set_approval_host(Arc::new(AppApprovals { app: app.clone() }));
        stage.set_presence_host(Arc::new(AppPresence { app: app.clone() }));
        stage.set_ignored_host(Arc::new(AppIgnored { app: app.clone() }));
        stage.set_link_host(Arc::new(AppLinks));
        // Pastes of this session only: the folder is emptied at each launch.
        stage.set_paste_store(cs_server::stage::paste::PasteStore::new(
            data_dir.join("cache").join("pasted"),
        ));
        stage.set_paste_host(Arc::new(crate::paste::AppPaste { app: app.clone() }));
        #[cfg(debug_assertions)]
        crate::dev_driver::install(app, &stage);
        let messages = Arc::new(crate::voice_message::AppVoiceMessages::new(app, data_dir));
        app.manage(messages.clone());
        app.manage(crate::voice_language::VoiceLanguage::default());
        let workflows = Workflows::with(
            stage.clone(),
            Arc::new(AppFlowHost {
                app: app.clone(),
                last_file: Default::default(),
                #[cfg(any(target_os = "macos", windows))]
                finder: Default::default(),
            }),
            vec![
                Arc::new(cs_server::workflows::settings::Def {
                    host: Arc::new(crate::settings_api::AppSettingsHost { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::settings::discord::Def {
                    host: Arc::new(crate::settings_api::AppSettingsHost { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::clone_voice::Def),
                Arc::new(cs_server::workflows::isolate_voices::Def),
                Arc::new(cs_server::workflows::downloads::WebDef {
                    host: Arc::new(crate::page::AppDownloads { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::models_list::Def {
                    host: Arc::new(cs_server::workflows::models_list::StudioModels {
                        studio: crate::local_api::app_studio(app),
                        installs: Arc::new(crate::model_requests::AppModelInstall {
                            app: app.clone(),
                        }),
                        uses: Some(Arc::new(crate::voice_model::AppModelUse {
                            app: app.clone(),
                        })),
                        brains: Some(Arc::new(crate::brains::AppBrains(app.clone()))),
                    }),
                }),
                Arc::new(cs_server::workflows::voices_list::Def {
                    host: Arc::new(AppVoicesList { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::downloads::ListDef {
                    host: Arc::new(crate::page::AppDownloads { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::browse_directory::Def),
                Arc::new(cs_server::workflows::open_files::Def),
                Arc::new(cs_server::workflows::open_discussion::Def),
                Arc::new(cs_server::workflows::delete_message::Def {
                    page: crate::page::host_driver(app),
                }),
                Arc::new(cs_server::workflows::watch_discussion::Def {
                    watch: Arc::new(crate::watch_discussion::AppWatchHost { app: app.clone() }),
                    projects: Some(app.state::<crate::projects::Projects>().0.clone()),
                }),
                Arc::new(cs_server::workflows::reply_draft::Def {
                    watch: Arc::new(crate::watch_discussion::AppWatchHost { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::edit_watch::Def {
                    watch: Arc::new(crate::watch_discussion::AppWatchHost { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::outreach::Def::new(Arc::new(
                    crate::outreach::AppOutreachHost { app: app.clone() },
                ))),
                Arc::new(cs_server::workflows::audio_workbench::Def),
                #[cfg(any(target_os = "macos", windows))]
                Arc::new(crate::desktop::Def),
                Arc::new(cs_server::workflows::choose_brain::Def {
                    brains: Arc::new(crate::brains::AppBrains(app.clone())),
                }),
                Arc::new(cs_server::workflows::ask_brain::Def {
                    brains: Arc::new(crate::brains::AppBrains(app.clone())),
                    host: Arc::new(crate::ask_brain::AppAsk { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::new_project::Def {
                    brains: Arc::new(crate::brains::AppBrains(app.clone())),
                    host: Arc::new(crate::projects::host(app)),
                }),
                Arc::new(cs_server::workflows::start_dev_task::Def {
                    projects: app.state::<crate::projects::Projects>().0.clone(),
                    manager: app.state::<crate::dev_tasks::DevTasks>().manager.clone(),
                }),
                Arc::new(cs_server::workflows::dev_inbox::Def {
                    manager: app.state::<crate::dev_tasks::DevTasks>().manager.clone(),
                }),
                Arc::new(cs_server::workflows::audio_devices::Def {
                    host: Arc::new(crate::audio_devices::AppAudioDevices { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::owner_voice::Def {
                    host: crate::owner::host(app),
                }),
                Arc::new(cs_server::workflows::owner_voice::ForgetDef {
                    host: crate::owner::host(app),
                }),
                Arc::new(cs_server::workflows::voice_for_model::Def {
                    host: Arc::new(crate::voice_model::AppVoiceModels { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::voice_message::Def::new(messages)),
                Arc::new(cs_server::workflows::generated_audio::Def {
                    host: Arc::new(crate::generated_audio::AppGenerated { app: app.clone() }),
                }),
                Arc::new(cs_server::workflows::voice_language::Def {
                    host: Arc::new(crate::voice_language::AppVoiceLanguages { app: app.clone() }),
                }),
            ],
            cs_server::workflows::IDLE_TIMEOUT,
        );
        let names = workflows.names();
        let missing = missing_workflows(&names);
        if !missing.is_empty() {
            log::error!("stage: workflows not registered: {missing:?}");
        }
        debug_assert!(missing.is_empty(), "workflows not registered: {missing:?}");
        Self {
            window: Arc::new(AppWindow {
                app: app.clone(),
                profile: data_dir.join("stage-browser"),
                child: Mutex::new(None),
            }),
            stage,
            workflows,
            brain_refresh: Arc::new(tokio::sync::Notify::new()),
            models_refresh: Arc::new(tokio::sync::Notify::new()),
            token: TokenCell::new(settings.stage_token.clone().unwrap_or_default()),
            server: tokio::sync::Mutex::new(None),
            error: Mutex::new(None),
            made: Mutex::new(None),
            designed: Mutex::new(None),
            cache: data_dir.join("cache").join("stage"),
        }
    }

    /// The page's URL with the token, when the stage runs.
    pub async fn page_url(&self, settings: &Settings) -> Option<String> {
        let g = self.server.lock().await;
        let s = g.as_ref().filter(|s| s.is_running())?;
        Some(s.page_url(settings.stage_token.as_deref().unwrap_or("")))
    }
}

/// The pages that may show the stage in a frame: the app's own webview
/// (its Assistant tab), and nothing else. Built app: `tauri://localhost` on
/// macOS and Linux, `http://tauri.localhost` on Windows (or `https://` with
/// `useHttpsScheme`); in development the dev server the webview loads
/// (`build.devUrl`, `http://localhost:1420`).
pub fn app_origins(app: &AppHandle) -> Vec<String> {
    let mut o = vec![
        "tauri://localhost".to_string(),
        "http://tauri.localhost".to_string(),
        "https://tauri.localhost".to_string(),
    ];
    if tauri::is_dev()
        && let Some(url) = app.config().build.dev_url.as_ref()
    {
        o.push(url.origin().ascii_serialization());
    }
    o
}

fn framing(app: &AppHandle) -> Framing {
    Framing::only(app_origins(app)).unwrap_or_else(|e| {
        log::warn!("stage: {e}; the stage cannot be framed");
        Framing::none()
    })
}

/// Starts, stops or restarts the stage to match the settings. The first
/// start generates its token.
pub async fn apply_settings(app: &AppHandle) {
    let Some(host) = app.try_state::<StageHost>() else {
        return;
    };
    let state = app.state::<AppState>();
    if state.settings.lock().await.stage_token.is_none() {
        match cs_server::generate_token() {
            Ok(t) => {
                if let Err(e) = commands::update_settings(&state, |s| s.stage_token = Some(t)).await
                {
                    log::warn!("stage: the token could not be saved: {e}");
                }
            }
            Err(e) => log::warn!("stage: no randomness for a token: {e}"),
        }
    }
    let s = state.settings.lock().await.clone();
    host.token.set(s.stage_token.clone().unwrap_or_default());
    host.stage.set_locale(&assistant::language_of(&s));
    host.stage
        .set_ui_locale(crate::ui_language::explicit(&s).as_deref());
    host.stage.set_style(style_of(s.presence_style));
    host.stage.set_captions(s.stage_captions);
    let mut slot = host.server.lock().await;
    let keep = slot.as_ref().is_some_and(|srv| {
        s.stage_enabled && srv.is_running() && srv.addr().port() == s.stage_port
    });
    if keep {
        return;
    }
    // The app's tab follows (its frame, or why there is none).
    let _changed = Changed(app.clone());
    if let Some(srv) = slot.take() {
        host.stage.bye("stopping");
        srv.stop().await;
        log::info!("stage stopped");
    }
    *lock(&host.error) = None;
    if s.stage_enabled {
        match cs_server::stage::start(
            host.stage.clone(),
            s.stage_port,
            host.token.clone(),
            StaticFiles::from_env(),
            framing(app),
        )
        .await
        {
            Ok(srv) => *slot = Some(srv),
            Err(e) => {
                log::warn!("stage: {e}");
                *lock(&host.error) = Some(e.to_string());
            }
        }
    }
}

/// Sends `stage://changed` when dropped: after every way out of
/// [`apply_settings`] that may have started or stopped the server.
struct Changed(AppHandle);

impl Drop for Changed {
    fn drop(&mut self) {
        commands::emit(&self.0, EV_STAGE_CHANGED, ());
    }
}

pub const EV_STAGE_CHANGED: &str = "stage://changed";

/// `StageEmbed` in api.ts: what the Assistant's Conversation tab shows.
/// Not `Debug`: the URL carries the token, and nothing may log it.
#[derive(Clone, Serialize)]
#[serde(
    tag = "state",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum StageEmbed {
    /// The page, with the token in its fragment.
    Ready { url: String },
    /// Turned off in the settings.
    Off,
    /// The server could not start (the port is taken…).
    Failed { reason: String },
    /// Starting (at launch).
    Starting,
}

async fn embed(app: &AppHandle) -> StageEmbed {
    let Some(host) = app.try_state::<StageHost>() else {
        return StageEmbed::Starting;
    };
    let settings = app.state::<AppState>().settings.lock().await.clone();
    if let Some(url) = host.page_url(&settings).await {
        return StageEmbed::Ready { url };
    }
    if !settings.stage_enabled {
        return StageEmbed::Off;
    }
    match lock(&host.error).clone() {
        Some(reason) => StageEmbed::Failed { reason },
        None => StageEmbed::Starting,
    }
}

/// The stage page for the Conversation tab: its URL with the token (for
/// the frame only: never logged, never in the app's own URL or storage),
/// or why there is none.
#[tauri::command]
pub async fn get_stage_embed(app: AppHandle) -> Result<StageEmbed> {
    Ok(embed(&app).await)
}

/// Event: the model whose install a stage step shows now (`null`: none).
/// The window's install banner steps aside for it while the stage is on
/// screen: one display per install.
pub const EV_STAGE_INSTALL: &str = "stage://install-shown";

/// `getStageInstallShown` in api.ts.
#[tauri::command]
pub fn get_stage_install_shown(app: AppHandle) -> Option<String> {
    app.try_state::<StageHost>()
        .and_then(|h| h.stage.shown_install())
}

fn connect_install_shown(app: &AppHandle, stage: &Arc<Stage>) {
    let mut rx = stage.watch_install_shown();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(model) = rx.recv().await {
            crate::commands::emit(&app, EV_STAGE_INSTALL, &model);
        }
    });
}

/// Cancel and Retry pressed on the stage's install scene: the same paths
/// as the window's (the shared install slot).
fn connect_install_actions(app: &AppHandle, stage: &Arc<Stage>) {
    use cs_server::stage::install_scene::InstallAction;
    let mut rx = stage.watch_install_actions();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(action) = rx.recv().await {
            match action {
                InstallAction::Cancel => crate::commands::cancel_model_install(app.state()),
                InstallAction::Retry(model) => {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let r = if let Ok(id) = model.parse::<cs_engine::ModelId>() {
                            crate::commands::install_model(app.clone(), app.state(), id, None)
                                .await
                                .map(|_| ())
                        } else {
                            crate::commands::install_stt_model(
                                app.clone(),
                                app.state(),
                                model.clone(),
                            )
                            .await
                            .map(|_| ())
                        };
                        if let Err(e) = r {
                            log::info!("stage: the install of {model} retried: {e}");
                        }
                    });
                }
            }
        }
    });
}

/// A step, a question or an approval waits for the user: the stage comes
/// in front of a web page shown in place of the assistant view (hidden,
/// not closed), and brings the app's Assistant Conversation view forward
/// when another screen or embedded action panel was shown.
fn connect_attention(app: &AppHandle, stage: &Arc<Stage>) {
    let mut rx = stage.watch_attention();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(on) = rx.recv().await {
            crate::page::set_attention(&app, on);
            if on && surface(&app).await == StageSurface::App {
                commands::emit(
                    &app,
                    crate::settings_api::EV_SHOW_VIEW,
                    crate::settings_api::ShowViewDto {
                        view: cs_server::View::Voice,
                        section: None,
                    },
                );
            }
        }
    });
}

/// The tab's "Try again": starts the server again if it is not running.
#[tauri::command]
pub async fn retry_stage(app: AppHandle) -> Result<StageEmbed> {
    apply_settings(&app).await;
    Ok(embed(&app).await)
}

/// Brings the app's window to the front on the Assistant's Conversation
/// tab (the stage inside the app). False when there is no window to show.
/// The app's main window, whatever webviews it holds. Not
/// `get_webview_window`: Tauri answers `None` for a window that holds more
/// than its own webview, so while a web page is shown (the page view is a
/// child webview of this window) the window looked gone, the stage was
/// judged unseen and a browser window was opened beside the app's frame.
pub fn main_window(app: &AppHandle) -> Option<tauri::Window> {
    app.get_window("main")
}

/// Whether the stage goes to a browser window: only when the user chose
/// the browser surface, or when the app's window could not be shown. The
/// page's layout (side by side, hidden behind a step, narrow) plays no
/// part: the app's own frame shows the stage in all of them.
pub fn use_browser(surface: StageSurface, shown_in_app: bool) -> bool {
    surface == StageSurface::Browser || !shown_in_app
}

pub fn show_in_app(app: &AppHandle, view: cs_server::View) -> bool {
    let Some(w) = main_window(app) else {
        return false;
    };
    let _ = w.unminimize();
    let shown = w.show().is_ok();
    let _ = w.set_focus();
    if shown {
        commands::emit(
            app,
            crate::settings_api::EV_SHOW_VIEW,
            crate::settings_api::ShowViewDto {
                view,
                section: None,
            },
        );
    }
    shown
}

async fn surface(app: &AppHandle) -> StageSurface {
    app.state::<AppState>().settings.lock().await.stage_surface
}

/// The brain choice of the first run was answered with a brain
/// (`onBrainChosen` in api.ts).
pub const EV_BRAIN_CHOSEN: &str = "init://brain-chosen";

/// At launch: the server, and the approval cards kept in step with the
/// requests (the window's dialogs and the cards show the same ones;
/// answering on one clears the other).
pub fn start_at_launch(app: &AppHandle) {
    connect_brain(app);
    connect_models(app);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        apply_settings(&handle).await;
        refresh_presence(&handle);
        loop {
            refresh_approvals(&handle).await;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
}

/// Coalesce changes and build reports serially so an older report cannot
/// overwrite a newer one. Settings events follow applied (not pending) switches.
fn connect_brain(app: &AppHandle) {
    let wake = app.state::<StageHost>().brain_refresh.clone();
    for event in [
        crate::settings_api::EV_SETTINGS_CHANGED,
        assistant::EV_STATUS,
    ] {
        let wake = wake.clone();
        app.listen(event, move |_| wake.notify_one());
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let live = live_state(&app, Vec::new()).await;
            app.state::<StageHost>()
                .stage
                .set_brain_badge(live.brain_badge);
            wake.notified().await;
        }
    });
}

pub fn refresh_brain(app: &AppHandle) {
    if let Some(host) = app.try_state::<StageHost>() {
        host.brain_refresh.notify_one();
    }
}

/// The model of the assistant's voice, else the default for new voices.
pub(crate) async fn active_voice_model(app: &AppHandle) -> Option<ModelId> {
    let state = app.state::<AppState>();
    let s = state.settings.lock().await.clone();
    let voices = state.engine.list_voices().await;
    crate::assistant::resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    )
    .map(|v| v.model)
    .or(s.last_model_id)
}

/// One canonical host builder for both the stage's model/brain cards
/// (`connect_models`, `connect_brain`) and the model-facing app-state
/// snapshot attached to turns, so the displayed cards and what the model
/// sees cannot diverge.
pub async fn live_state(
    app: &AppHandle,
    changed: Vec<cs_server::StateChange>,
) -> cs_server::BuiltState {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().await.clone();
    let stt_models = state.engine.list_stt_models().await;
    let voice_models = state.engine.list_models().await;
    let voices = state.engine.list_voices().await;
    let resolved_voice = crate::assistant::resolve_voice(
        settings.assistant_voice_id.as_deref(),
        settings.last_voice_id.as_deref(),
        &voices,
    );
    let current_tts = resolved_voice
        .as_ref()
        .map(|v| v.model)
        .or(settings.last_model_id);
    let voice_ref = resolved_voice.as_ref().map(|v| cs_server::VoiceRef {
        id: v.id.as_str(),
        name: v.name.as_str(),
    });
    let report = crate::brains::AppBrains(app.clone()).current_report().await;
    let stage_state = match app.try_state::<StageHost>() {
        Some(h) => h.workflows.stage_state().await,
        None => cs_server::StageState::default(),
    };
    cs_server::build_state(
        &stt_models,
        &voice_models,
        current_tts,
        voice_ref,
        settings.assistant_speak,
        &report,
        stage_state,
        changed,
    )
}

/// Coalesce speech-to-text and voice-model changes serially so the stage's
/// model cards stay in sync with the active models without blocking async
/// runtime threads on file stats.
fn connect_models(app: &AppHandle) {
    let wake = app.state::<StageHost>().models_refresh.clone();
    for event in [
        crate::settings_api::EV_SETTINGS_CHANGED,
        crate::voice_deletion::EV_VOICES_CHANGED,
        crate::commands::EV_VOICE_MODELS_CHANGED,
        "stt-models://changed",
        assistant::EV_STATUS,
    ] {
        let wake = wake.clone();
        app.listen(event, move |_| wake.notify_one());
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let live = live_state(&app, Vec::new()).await;
            app.state::<StageHost>()
                .stage
                .set_models(live.stt_card, live.tts_card);
            wake.notified().await;
        }
    });
}

/// App exit: the page is told, the server stops, our window closes.
pub async fn shutdown(app: &AppHandle) {
    let Some(host) = app.try_state::<StageHost>() else {
        return;
    };
    host.stage.bye("stopping");
    if let Some(s) = host.server.lock().await.take() {
        s.stop().await;
    }
    host.window.kill().await;
}

// ---------------------------------------------------------------- presence

/// The animation's state from the assistant's phase and hands-free
/// (`user_paused`: turned off by a press, shown as paused).
pub fn presence_of(
    phase: Phase,
    tool: Option<&str>,
    hf: HfState,
    asleep: bool,
    blocked: bool,
    user_paused: bool,
) -> PresenceState {
    if asleep {
        return PresenceState::Sleeping;
    }
    if blocked && !user_paused && phase == Phase::Idle {
        return PresenceState::Blocked;
    }
    let listening = match hf {
        HfState::Hearing => Some(PresenceState::Hearing),
        HfState::Waiting => Some(PresenceState::Waiting),
        _ => None,
    };
    match phase {
        Phase::LoadingModel => PresenceState::Loading,
        Phase::Listening => PresenceState::Hearing,
        Phase::Transcribing => PresenceState::Transcribing,
        Phase::Thinking => PresenceState::Thinking,
        Phase::Speaking => PresenceState::Speaking,
        // Waiting for the user on the stage: the ear is open.
        Phase::CallingTool if cs_server::LONG_TOOLS.contains(&tool.unwrap_or("")) => {
            listening.unwrap_or(PresenceState::Waiting)
        }
        Phase::CallingTool => PresenceState::Tool,
        Phase::Idle => match hf {
            HfState::Paused => PresenceState::Paused,
            HfState::Off if user_paused => PresenceState::Paused,
            HfState::Starting => PresenceState::Loading,
            HfState::Sleeping => PresenceState::Sleeping,
            _ => listening.unwrap_or(PresenceState::Idle),
        },
    }
}

/// Shows or clears the active cloned voice banner on the stage.
pub fn set_active_voice(app: &AppHandle, name: Option<String>) {
    if let Some(host) = app.try_state::<StageHost>() {
        host.stage.set_active_voice(name);
    }
}

/// Sends the presence again (the assistant's status or hands-free changed).
pub fn refresh_presence(app: &AppHandle) {
    let Some(host) = app.try_state::<StageHost>() else {
        return;
    };
    let Some(a) = app.try_state::<assistant::Assistant>() else {
        return;
    };
    let (phase, tool, blocked) = a.presence_inputs();
    let (hf, asleep, user_paused) = app
        .try_state::<crate::handsfree::HandsFree>()
        .map(|h| {
            let s = h.status();
            (s.state, s.asleep, s.user_paused)
        })
        .unwrap_or((HfState::Off, false, false));
    let asleep = asleep || a.is_asleep();
    // Said by screen readers only: "searching the web".
    let activity = tool
        .as_deref()
        .filter(|t| cs_agent::web::WEB_TOOLS.contains(t))
        .map(|_| cs_server::stage::Activity::Web);
    let mut state = presence_of(phase, tool.as_deref(), hf, asleep, blocked, user_paused);
    // Someone else's voice was just ignored: a brief cue, no text.
    if app
        .try_state::<crate::owner::Owner>()
        .is_some_and(|o| o.ignored_now())
        && matches!(
            state,
            PresenceState::Waiting
                | PresenceState::Hearing
                | PresenceState::Idle
                | PresenceState::Speaking
        )
    {
        state = PresenceState::Ignored;
    }
    host.stage.set_presence_full(
        state,
        Some(crate::press::press_action(
            phase,
            blocked && !user_paused,
            asleep,
            hf,
            crate::press::request_of(&a),
            crate::press::others_talking(app),
        )),
        activity,
    );
}

/// A press on the stage's presence: the app's click rule (`press.rs`).
struct AppPresence {
    app: AppHandle,
}

#[async_trait]
impl PresenceHost for AppPresence {
    async fn press(&self, expected: Option<PressAction>) -> ApiResult<()> {
        crate::press::press(&self.app, expected)
            .await
            .map(|_| ())
            .map_err(api_error)
    }
}

/// The action of an "ignored" line on the stage (a click with its nonce).
struct AppIgnored {
    app: AppHandle,
}

#[async_trait]
impl cs_server::stage::IgnoredHost for AppIgnored {
    async fn turn_off_voice_filter(&self) -> ApiResult<()> {
        crate::owner::turn_off_from_notice(&self.app, "the stage's ignored line")
            .await
            .map_err(api_error)
    }
}

/// A microphone frame for the page.
pub fn mic_frame(app: &AppHandle, f: &SpectrumFrame) {
    if let Some(h) = app.try_state::<StageHost>() {
        h.stage
            .audio(AudioSource::Mic, f.bands, envelope_byte(f.rms_db));
    }
}

/// The assistant's speech for the page: the track analysed before playing
/// (`SPEECH_TRACK_STRIDE` bytes per `hop_ms`: envelope, then 24 bands),
/// streamed from the moment the sound started, about 30 frames a second,
/// until it ends or `stop`.
pub fn stream_speech(
    app: &AppHandle,
    frames: Arc<Vec<u8>>,
    hop_ms: u32,
    started: std::time::Instant,
    stop: tokio_util::sync::CancellationToken,
) {
    let Some(h) = app.try_state::<StageHost>() else {
        return;
    };
    if h.stage.pages() == 0 {
        return;
    }
    let stage = h.stage.clone();
    tauri::async_runtime::spawn(async move {
        let stride = cs_audio::SPEECH_TRACK_STRIDE;
        let count = frames.len() / stride;
        let mut tick = tokio::time::interval(Duration::from_millis(33));
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tick.tick() => {}
            }
            let now = std::time::Instant::now();
            if now < started {
                continue;
            }
            let i = (now.duration_since(started).as_millis() / u128::from(hop_ms.max(1))) as usize;
            if i >= count {
                return;
            }
            let f = &frames[i * stride..(i + 1) * stride];
            let mut bands = [0u8; 24];
            bands.copy_from_slice(&f[1..25]);
            stage.audio(AudioSource::Speech, bands, f[0]);
        }
    });
}

/// Opens a source in the default browser, on the user's press on the stage
/// (the stage has checked it is a page a turn used).
struct AppLinks;

impl cs_server::stage::LinkHost for AppLinks {
    fn open(&self, url: &str) -> ApiResult<()> {
        let u = cs_server::web_source::checked_url(url)
            .ok_or_else(|| ApiError::invalid("Not a web address."))?;
        browser::open_url(u.as_str())
            .map_err(|e| ApiError::failed(format!("No browser could be opened: {e}")))
    }
}

/// Lists the user's available voices for the `voices_list` stage workflow.
struct AppVoicesList {
    app: AppHandle,
}

#[async_trait]
impl cs_server::workflows::voices_list::VoicesListHost for AppVoicesList {
    async fn voices(&self) -> Vec<cs_server::workflows::voices_list::VoiceRow> {
        let state = self.app.state::<AppState>();
        let voices = state.engine.list_voices().await;
        let models = state.engine.list_models().await;
        let assistant = crate::voice_deletion::assistant_voice(&self.app).await;
        let active = state.active_voice.get().map(|v| v.id);
        voices
            .into_iter()
            .map(|v| {
                let model_info = models.iter().find(|m| m.id == v.model);
                cs_server::workflows::voices_list::VoiceRow {
                    is_assistant: assistant.as_deref() == Some(v.id.as_str()),
                    is_active: active.as_deref() == Some(v.id.as_str()),
                    installed: model_info.is_some_and(|m| m.installed),
                    model_id: v.model.as_str().to_string(),
                    model_name: model_info
                        .map(|m| m.name.clone())
                        .unwrap_or_else(|| v.model.display_name().to_string()),
                    id: v.id,
                    name: v.name,
                    language: v.language,
                }
            })
            .collect()
    }
}

/// Keeps a turn's web pages for `show_sources` and the stage's links.
pub fn remember_sources(app: &AppHandle, turn_id: &str, sources: &[cs_server::WebSource]) {
    if let Some(h) = app.try_state::<StageHost>() {
        h.stage.remember_sources(turn_id, sources.to_vec());
    }
}

pub fn caption(app: &AppHandle, role: Role, text: &str, is_final: bool) {
    if let Some(h) = app.try_state::<StageHost>() {
        h.stage.caption(role, text, is_final);
    }
}

/// Someone can see the stage, so what a tool shows there need not be read
/// aloud (cs-agent `display`): a page in a browser, or the app's own page
/// while the window is visible and not minimised. The best signal there
/// is: the app's frame stays mounted on the other tabs, so the Assistant
/// tab being the one shown is not known here.
pub fn display_seen(app: &AppHandle) -> bool {
    let Some(h) = app.try_state::<StageHost>() else {
        return false;
    };
    if h.stage.browser_pages() > 0 {
        return true;
    }
    h.stage.pages() > 0
        && app
            .get_window("main")
            .is_some_and(|w| w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false))
}

pub fn toast(app: &AppHandle, tone: Tone, text: &str) {
    if let Some(h) = app.try_state::<StageHost>() {
        h.stage.toast(tone, text, Some(8000));
    }
}

// ---------------------------------------------------------------- voice

/// A `ui_ask` waits and takes a spoken answer.
pub fn awaits_voice(app: &AppHandle) -> bool {
    app.try_state::<StageHost>()
        .is_some_and(|h| h.stage.awaits_voice())
}

pub fn deliver_spoken(app: &AppHandle, text: &str) -> bool {
    app.try_state::<StageHost>()
        .is_some_and(|h| h.stage.deliver_spoken(text))
}

pub fn deliver_stop(app: &AppHandle) -> bool {
    app.try_state::<StageHost>()
        .is_some_and(|h| h.stage.deliver_stop())
}

/// The turn slot is free again: a workflow prompt that could not be said
/// is said now, if its step is still the one shown (after a short pause,
/// so speech that follows at once claims the slot first).
pub fn slot_freed(app: &AppHandle) {
    let Some(h) = app.try_state::<StageHost>() else {
        return;
    };
    if !h.workflows.has_deferred() {
        return;
    }
    let wf = h.workflows.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        wf.say_deferred().await;
    });
}

/// An utterance while a workflow waits, matched in code; `None`: a turn.
pub async fn workflow_spoken(app: &AppHandle, text: &str) -> Option<Outcome> {
    let h = app.try_state::<StageHost>()?;
    if !h.workflows.active().await {
        return None;
    }
    h.workflows.spoken(text).await
}

/// [`workflow_spoken`] restricted to the instant core the interpreter
/// leaves to code (docs/interpreter.md, "The split").
pub async fn workflow_spoken_instant(app: &AppHandle, text: &str) -> Option<Outcome> {
    let h = app.try_state::<StageHost>()?;
    if !h.workflows.active().await {
        return None;
    }
    h.workflows.spoken_instant(text).await
}

/// `text` answers the running workflow's step as matched in code (the
/// owner gate is lenient for it: the app has just asked).
pub async fn expects_spoken(app: &AppHandle, text: &str) -> bool {
    let Some(h) = app.try_state::<StageHost>() else {
        return false;
    };
    h.workflows.expects_spoken(text).await
}

/// What the system prompt adds for the stage: the stage paragraph, and the
/// running workflow's step.
pub async fn prompt_extra(app: &AppHandle, lang: cs_agent::PromptLanguage) -> String {
    if !running(app).await {
        return String::new();
    }
    format!("\n\n{}", cs_agent::stage_prompt(lang))
}

/// The running workflow's context (or the line saying none runs), while the
/// stage runs. Last in the system prompt: it changes between requests, and
/// what follows it would not be reused from the local model's prompt cache.
pub async fn workflow_prompt(app: &AppHandle) -> String {
    let Some(h) = app.try_state::<StageHost>() else {
        return String::new();
    };
    if h.server.lock().await.is_none() {
        return String::new();
    }
    // The rules are English for every assistant language: the workflow's
    // context too.
    let mut out = String::from(
        "

",
    );
    match h.workflows.context(cs_lang::Lang::English).await {
        Some(c) => out.push_str(&c),
        None => out.push_str(&cs_agent::lang::line("workflow.none", &[])),
    }
    if let Some(c) = h.workflows.selection_context() {
        out.push(' ');
        out.push_str(&c);
    }
    out
}

async fn running(app: &AppHandle) -> bool {
    match app.try_state::<StageHost>() {
        Some(h) => h.server.lock().await.is_some(),
        None => false,
    }
}

// ---------------------------------------------------------------- approvals

/// The pending requests, as cards.
async fn refresh_approvals(app: &AppHandle) {
    let (Some(h), Some(api)) = (
        app.try_state::<StageHost>(),
        app.try_state::<local_api::LocalApi>(),
    ) else {
        return;
    };
    let queue = api.queue.clone();
    let clones = blocking(move || queue.list()).await.unwrap_or_default();
    let mut list: Vec<Approval> = clones
        .into_iter()
        .rev()
        .filter(|r| r.state == cs_server::CloneState::Pending)
        .map(|r| Approval::Clone {
            request_id: r.id,
            name: r.name,
            language: r.language,
            model: r.model.display_name().to_string(),
            duration_secs: r.duration_secs,
            by_assistant: false,
        })
        .collect();
    let now = commands::now_ms();
    if let Some(d) = app
        .try_state::<crate::voice_deletion::VoiceDeletions>()
        .and_then(|d| d.current(now))
    {
        list.push(Approval::Deletion {
            request_id: d.id,
            voices: d.voices.into_iter().map(|v| v.name).collect(),
        });
    }
    if let Some(m) = app
        .try_state::<crate::model_requests::ModelRequests>()
        .and_then(|m| m.current(now))
    {
        list.push(Approval::Install {
            request_id: m.id,
            name: m.name,
            source_url: m.source_url,
            speech_to_text: m.kind == cs_server::ModelKind::SpeechToText,
            bytes: m.download_bytes,
            licence: m.licence,
            use_it: m.use_it,
            gate_terms: m.gate_terms,
            gate_url: m.gate_url,
            languages: m.languages,
            cloning: m.cloning,
            runtime: m.runtime,
        });
    }
    if let Some(m) = app
        .try_state::<crate::model_requests::ModelRemovals>()
        .and_then(|m| m.current(now))
    {
        list.push(Approval::Removal {
            request_id: m.id,
            name: m.name,
            bytes: m.bytes,
            voices: m.voices,
        });
    }
    if let Some(r) = app
        .try_state::<crate::model_entries::ModelEntries>()
        .and_then(|m| m.current(now))
    {
        let e = r.entry;
        list.push(Approval::Entry {
            request_id: r.id,
            name: e.name,
            adapter: e.adapter_name,
            page: e
                .sources
                .first()
                .map(|s| s.page.clone())
                .unwrap_or_default(),
            sources: e.sources.into_iter().map(|s| s.repo).collect(),
            code_licence: e.code_licence,
            weights_licence: e.weights_licence,
            claimed_licence: e.claimed_licence,
            commercial_use: e.commercial_use,
            bytes: e.download_bytes,
            languages: e.languages,
        });
    }
    let stay = |host: String| Approval::StaySignedIn {
        request_id: format!("stay-{host}"),
        host,
    };
    let (now, waiting) = crate::page::stay_question(app).await;
    list.extend(now.map(stay));
    h.stage
        .set_approvals_waiting(list, waiting.into_iter().map(stay).collect());
}

/// The cards' answers, through the same commands as the window's dialogs.
struct AppApprovals {
    app: AppHandle,
}

#[async_trait]
impl ApprovalHost for AppApprovals {
    async fn answer(&self, a: &Approval, d: Decision) -> ApiResult<()> {
        let app = self.app.clone();
        let approve = matches!(d, Decision::Approve(_));
        let r = match a {
            Approval::Clone { request_id, .. } => match d {
                // The consent box of the trusted card was ticked: the
                // command's explicit consent flag.
                Decision::Approve(Some(_consent)) => local_api::approve_clone_request(
                    app.clone(),
                    app.state(),
                    app.state(),
                    request_id.clone(),
                    true,
                    None,
                    None,
                )
                .await
                .map(|_| ()),
                Decision::Approve(None) => {
                    return Err(ApiError::forbidden(
                        "Cloning a voice requires the explicit consent of the person whose voice it is.",
                    ));
                }
                Decision::Reject => {
                    local_api::reject_clone_request(app.clone(), app.state(), request_id.clone())
                        .await
                        .map(|_| ())
                }
            },
            Approval::Deletion { request_id, .. } => {
                crate::voice_deletion::answer_voice_deletion_request(
                    app.clone(),
                    app.state(),
                    request_id.clone(),
                    approve,
                )
                .await
                .map(|_| ())
            }
            Approval::Install { request_id, .. } => {
                let state = app.state::<AppState>();
                let slot = &state.installation;
                let before = crate::installation::failure_mark(slot);
                let r = crate::model_requests::answer_model_install_request(
                    app.clone(),
                    app.state(),
                    request_id.clone(),
                    approve,
                )
                .await
                .map(|_| ());
                // One notice per failure: an install that started reports
                // its failure through the install slot (the window's
                // banner, or the stage's install scene), in the user's
                // language; the card's answer does not toast it again.
                let after = crate::installation::failure_mark(slot);
                match r {
                    Err(e) if after.1 && after.0 != before.0 => {
                        log::info!("stage: the install failed ({e}); reported by the install slot");
                        Ok(())
                    }
                    r => r,
                }
            }
            Approval::Removal { request_id, .. } => {
                crate::model_requests::answer_model_removal_request(
                    app.clone(),
                    app.state(),
                    request_id.clone(),
                    approve,
                )
                .await
                .map(|_| ())
            }
            Approval::StaySignedIn { host, .. } => {
                crate::page::answer_stay(&app, host, if approve { "yes" } else { "later" })
                    .await
                    .map(|_| ())
            }
            Approval::Entry { request_id, .. } => crate::model_entries::answer_model_entry_request(
                app.clone(),
                app.state(),
                request_id.clone(),
                approve,
            )
            .await
            .map(|_| ()),
        };
        refresh_approvals(&app).await;
        r.map_err(api_error)
    }

    async fn never(&self, a: &Approval) -> ApiResult<()> {
        let Approval::StaySignedIn { host, .. } = a else {
            return Ok(());
        };
        let r = crate::page::answer_stay(&self.app, host, "never").await;
        refresh_approvals(&self.app).await;
        r.map_err(api_error)
    }

    async fn show_pending(
        &self,
        args: serde_json::Map<String, serde_json::Value>,
    ) -> ApiResult<()> {
        let Some(h) = self.app.try_state::<StageHost>() else {
            return Err(ApiError::unavailable(String::new()));
        };
        h.workflows
            .start(
                cs_server::workflows::reply_draft::NAME,
                &args,
                cs_server::workflows::Origin::Click,
            )
            .await
            .map(|_| ())
    }

    async fn want_cloning(&self, a: &Approval) -> ApiResult<()> {
        let Approval::Install { request_id, .. } = a else {
            return Ok(());
        };
        crate::model_requests::set_aside_for_token(
            &self.app,
            request_id,
            crate::model_requests::TokenAsked::Stage,
        )
        .await
    }

    async fn open_model_card(&self, url: &str) -> ApiResult<()> {
        let url = tauri::Url::parse(url).map_err(|e| ApiError::invalid(e.to_string()))?;
        crate::page::open_in_browser(&url)
    }

    async fn listen(&self, a: &Approval) -> ApiResult<()> {
        let Approval::Clone { request_id, .. } = a else {
            return Ok(());
        };
        local_api::play_clone_request(
            self.app.clone(),
            self.app.state(),
            self.app.state(),
            request_id.clone(),
        )
        .await
        .map(|_| ())
        .map_err(api_error)
    }
}

// ---------------------------------------------------------------- window

/// The stage's browser window.
pub struct AppWindow {
    app: AppHandle,
    profile: PathBuf,
    /// The app-mode browser this app started (its own profile: ours alone).
    child: Mutex<Option<std::process::Child>>,
}

impl AppWindow {
    fn alive_pid(&self) -> Option<u32> {
        let mut g = lock(&self.child);
        let alive = g.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if !alive {
            *g = None;
        }
        g.as_ref().map(|c| c.id())
    }

    /// Ends our browser process, off the runtime's core threads (it may
    /// wait up to [`CLOSE_GRACE`]).
    async fn kill(&self) {
        let Some(c) = lock(&self.child).take() else {
            return;
        };
        let _ = tokio::task::spawn_blocking(move || end_browser(c)).await;
    }
}

/// How long a browser asked to close its windows gets before it is killed.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

/// Asks the browser to close its windows first where the OS lets us
/// (Windows: a killed Chromium offers to "restore pages" at its next start),
/// then kills what is left after [`CLOSE_GRACE`]. Blocking.
fn end_browser(mut c: std::process::Child) {
    if browser::request_close(c.id()) > 0 {
        let deadline = std::time::Instant::now() + CLOSE_GRACE;
        while std::time::Instant::now() < deadline {
            if !matches!(c.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = c.kill();
    let _ = c.wait();
}

/// "Affiche-toi", `stage_window`, `show_view`: one rule. With
/// `stage.surface` = `app` (the default) the stage is the Conversation tab
/// of the app's window, brought to the front; a browser window only with
/// `browser`, or when the app's window cannot be shown.
#[async_trait]
impl StageWindow for AppWindow {
    async fn open(&self) -> ApiResult<String> {
        let host = self.app.state::<StageHost>();
        let settings = self.app.state::<AppState>().settings.lock().await.clone();
        if !use_browser(
            settings.stage_surface,
            settings.stage_surface == StageSurface::App
                && show_in_app(&self.app, cs_server::View::Voice),
        ) {
            return Ok(if settings.stage_enabled {
                "Shown in the Clone Studio window (Assistant, Conversation).".into()
            } else {
                "The Clone Studio window is in front, but the stage is off (Settings, Stage window)."
                    .into()
            });
        }
        let url = host
            .page_url(&settings)
            .await
            .ok_or_else(|| ApiError::unavailable("The stage is off (Settings, Stage window)."))?;
        // The page inside the app's window is not a browser window.
        if host.stage.browser_pages() > 0 {
            host.stage.focus();
            if let Some(pid) = self.alive_pid() {
                let _ = browser::activate(pid);
            }
            return Ok("The stage is open; brought to the front.".into());
        }
        self.kill().await;
        let profile = self.profile.clone();
        let found = browser::find_browsers();
        let spawned = blocking(
            move || -> std::io::Result<(Option<std::process::Child>, String)> {
                std::fs::create_dir_all(&profile)?;
                for b in found {
                    match browser::spawn_app_window(&b, &url, &profile) {
                        Ok(c) => return Ok((Some(c), format!("Opened in {}.", b.name))),
                        Err(e) => log::warn!("stage: {} did not start: {e}", b.name),
                    }
                }
                browser::open_url(&url)?;
                Ok((None, "Opened in the default browser.".into()))
            },
        )
        .await
        .map_err(api_error)?
        .map_err(|e| ApiError::failed(format!("No browser could be opened: {e}")))?;
        *lock(&self.child) = spawned.0;
        log::info!("stage: {}", spawned.1);
        Ok(spawned.1)
    }

    async fn close(&self) -> ApiResult<String> {
        let host = self.app.state::<StageHost>();
        let ours = self.alive_pid().is_some();
        if ours {
            // Our own browser process: ended, no message needed (the page
            // inside the app's window must stay connected).
            self.kill().await;
        } else if host.stage.browser_pages() > 0 {
            // A page in the default browser: it closes itself on `hidden`
            // (the app's frame ignores it).
            host.stage.bye("hidden");
            tokio::time::sleep(Duration::from_millis(800)).await;
        }
        if surface(&self.app).await == StageSurface::App
            && let Some(w) = main_window(&self.app)
        {
            let _ = w.minimize();
            return Ok("The Clone Studio window is minimised.".into());
        }
        Ok("The stage is hidden.".into())
    }
}

/// "Affiche-toi" / "cache-toi", "affiche le texte" / "cache le texte",
/// decided in code.
pub async fn window_command(app: &AppHandle, cmd: cs_agent::voice_commands::WindowCommand) {
    use cs_agent::voice_commands::WindowCommand as W;
    if let W::ShowText | W::HideText = cmd {
        // The user's own words: the same path as their settings screen.
        let on = cmd == W::ShowText;
        let mut patch = serde_json::Map::new();
        patch.insert("stage.captions".into(), serde_json::Value::Bool(on));
        match crate::settings_api::patch_user(app, patch).await {
            Ok(()) => log::info!("stage: captions {}", if on { "on" } else { "off" }),
            Err(e) => log::warn!("stage: captions could not change: {e}"),
        }
        return;
    }
    let Some(h) = app.try_state::<StageHost>() else {
        return;
    };
    let w = h.window.clone();
    let r = match cmd {
        W::Show => w.open().await,
        // The Generate list, as a host scene.
        W::ShowGenerated => {
            if let Err(e) = h
                .workflows
                .start(
                    "generated_audio",
                    &serde_json::Map::new(),
                    cs_server::workflows::Origin::Voice,
                )
                .await
            {
                log::info!("stage: the generated audio not shown: {}", e.message);
            }
            w.open().await
        }
        // The models of a family, installed then installable, as a host
        // scene: each installable one with Install (a request).
        W::ShowModels(family) => {
            let mut args = serde_json::Map::new();
            if let Some(f) = family {
                args.insert("family".into(), f.into());
            }
            if let Err(e) = h
                .workflows
                .start("models_list", &args, cs_server::workflows::Origin::Voice)
                .await
            {
                log::info!("stage: the models not shown: {}", e.message);
            }
            w.open().await
        }
        // The user's available voices, grouped by name with a toggle to group
        // by model, as a host scene.
        W::ShowVoices => {
            if let Err(e) = h
                .workflows
                .start(
                    "voices_list",
                    &serde_json::Map::new(),
                    cs_server::workflows::Origin::Voice,
                )
                .await
            {
                log::info!("stage: the voices not shown: {}", e.message);
            }
            w.open().await
        }
        // "Annule tout": the workflow, the clone task, the waiting
        // request and the page, whoever opened it; the speech stops.
        W::CancelAll => {
            crate::assistant::hush_for_answer(app).await;
            crate::watch_discussion::stop(app);
            crate::outreach::stop(app);
            h.workflows.cancel_everything().await;
            crate::page::close_because(app, "everything cancelled").await;
            log::info!("stage: everything cancelled");
            w.open().await
        }
        // "Ferme la page", "reviens": the page goes and the assistant view
        // is shown.
        W::ClosePage => {
            let done = crate::page::close(app).await;
            log::info!("stage: {done}");
            w.open().await
        }
        W::Hide | W::ShowText | W::HideText => w.close().await,
    };
    if let Err(e) = r {
        log::warn!("stage: {e}");
    }
}

/// "Close the page" from any path when it may not name what is shown: the
/// page when one is shown; else the workflow waiting on screen (cancelled,
/// as its Cancel does); else nothing, said in one line. Never silent:
/// `Some` is the line to say.
pub(crate) async fn close_shown(app: &AppHandle, lang: cs_lang::Lang) -> Option<String> {
    if crate::page::context(app).is_some() {
        window_command(app, cs_agent::voice_commands::WindowCommand::ClosePage).await;
        return None;
    }
    if let Some(h) = app.try_state::<StageHost>()
        && h.workflows.busy()
        && let Some(o) = h.workflows.cancel_spoken().await
    {
        log::info!("stage: close asked with no page: the workflow on screen cancelled");
        return Some(
            o.say
                .unwrap_or_else(|| cs_lang::tr!(lang, workflow::CANCELLED)),
        );
    }
    log::info!("stage: close asked, nothing shown to close (no-effect)");
    Some(cs_lang::tr!(lang, voice_commands::NOTHING_TO_CLOSE))
}

// ---------------------------------------------------------------- workflow host

/// What the workflows do, over the app: the New voice commands.
struct AppFlowHost {
    #[cfg(any(target_os = "macos", windows))]
    finder: Arc<crate::desktop::Finder>,
    app: AppHandle,
    /// The audio file chosen last in this session ("this file").
    last_file: std::sync::Mutex<Option<PathBuf>>,
}

/// A take from the microphone into `slot`, until `stop` or `max_secs`
/// (then `capped`). Nothing of the assistant may be in it: the assistant is
/// silenced and deaf for its length, what plays is stopped and the room's
/// echo waited for first.
async fn record_into(
    app: &AppHandle,
    slot: Slot,
    max_secs: f32,
    stop: tokio_util::sync::CancellationToken,
    frames: FrameSink,
) -> ApiResult<(crate::clips::ClipInfo, bool)> {
    let state = app.state::<AppState>();
    assistant::begin_take(app).await;
    struct Taking(AppHandle);
    impl Drop for Taking {
        fn drop(&mut self) {
            assistant::end_take(&self.0);
        }
    }
    let _taking = Taking(app.clone());
    let _ = commands::stop_playback(app.state()).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while let Some(wait) = cs_server::reference::take_wait(
        state.clips.playing().is_some(),
        state.clips.since_playback_end(),
    ) {
        if std::time::Instant::now() >= deadline {
            return Err(ApiError::busy(
                "A sound is still playing: the take did not start, so it cannot contain it.",
            ));
        }
        tokio::time::sleep(wait.min(Duration::from_millis(100))).await;
    }
    let spectrum = move |f: SpectrumFrame| frames(f.bands, envelope_byte(f.rms_db));
    commands::start_recording_with(
        app.clone(),
        &state,
        slot,
        max_secs,
        Some(Box::new(spectrum)),
    )
    .await
    .map_err(api_error)?;
    let mut capped = false;
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                if state.clips.current().is_some_and(|c| c.2.is_some()) {
                    capped = true;
                    break;
                }
            }
        }
    }
    let info = commands::stop_recording(app.state())
        .await
        .map_err(api_error)?;
    Ok((info, capped))
}

fn facts(
    kind: ReferenceKind,
    info: &crate::clips::ClipInfo,
    capped: bool,
    version: Option<&str>,
) -> ReferenceFacts {
    ReferenceFacts {
        kind,
        duration_secs: f64::from(info.duration_secs),
        trimmed_secs: f64::from(info.trimmed_secs),
        cut_secs: f64::from(info.cut_secs),
        capped,
        too_short: f64::from(info.duration_secs) < MIN_SPEECH_SECS,
        version: version.map(String::from),
        noisy: info.noisy,
        snr_db: info.snr_db,
        ended: None,
    }
}

impl AppFlowHost {
    async fn discord_setup(&self) -> Option<cs_agent::channels::discord_setup::Setup> {
        let state = self.app.state::<AppState>();
        let s = state.settings.lock().await;
        if !s.assistant_web {
            return None;
        }
        cs_agent::channels::discord_setup::Setup::new(
            s.discord_bot_token.as_deref()?,
            s.channels_voice_summaries,
        )
    }

    fn host(&self) -> tauri::State<'_, StageHost> {
        self.app.state::<StageHost>()
    }

    fn kind(&self) -> ReferenceKind {
        lock(&self.host().made)
            .as_ref()
            .map(|m| m.0)
            .unwrap_or(ReferenceKind::Recording)
    }

    /// Plays `clip`; the playback's id once its sound started.
    async fn play_id(&self, clip: HostClip) -> ApiResult<u64> {
        let (app, state) = (self.app.clone(), self.app.state());
        match clip {
            HostClip::Reference => commands::play_clip(app, state, Slot::Reference).await,
            HostClip::ReferenceOriginal => {
                commands::play_reference_version(app, state, ReferenceVersion::Original).await
            }
            HostClip::ReferenceCleaned => {
                commands::play_reference_version(app, state, ReferenceVersion::Cleaned).await
            }
            HostClip::FileRange { path, start, end } => {
                commands::play_audio_file_range(
                    app,
                    state,
                    path.to_string_lossy().into_owned(),
                    start,
                    end,
                )
                .await
            }
            HostClip::WholeFile { path } => commands::play_audio_file_whole(app, state, path).await,
            HostClip::CloneRequest(id) => {
                local_api::play_clone_request(app.clone(), state, app.state(), id).await
            }
            HostClip::Isolation(c) => {
                return crate::isolation::AppIsolation {
                    app: self.app.clone(),
                }
                .play_clip(c)
                .await;
            }
            HostClip::Edited(c) => crate::editing::play(&app, &c.session, c.version).await,
            HostClip::VoiceMessage => crate::voice_message::play(&app).await,
            HostClip::Generated(id) => commands::play_generated(app.clone(), state, id).await,
            HostClip::Designed => {
                let id = lock(&self.host().designed).clone();
                match id {
                    Some(id) => crate::designed::play(&app, &id).await,
                    None => return Err(ApiError::not_found("No ready-made voice was prepared.")),
                }
            }
        }
        .map_err(api_error)
    }
}

#[async_trait]
impl ReferenceHost for AppFlowHost {
    async fn default_language(&self) -> String {
        assistant::language_of(&*self.app.state::<AppState>().settings.lock().await)
    }

    async fn cleaning(&self) -> CleaningOffer {
        let state = self.app.state::<AppState>();
        CleaningOffer {
            available: commands::capability(state.engine.list_cleaners().await).available,
            enabled: state.settings.lock().await.clean_reference,
        }
    }

    async fn record_take(
        &self,
        max_secs: f32,
        stop: tokio_util::sync::CancellationToken,
        frames: FrameSink,
    ) -> ApiResult<ReferenceFacts> {
        let (info, capped) =
            record_into(&self.app, Slot::Reference, max_secs, stop, frames).await?;
        *lock(&self.host().made) = Some((ReferenceKind::Recording, None));
        Ok(facts(ReferenceKind::Recording, &info, capped, None))
    }

    async fn record_message(
        &self,
        max_secs: f32,
        stop: tokio_util::sync::CancellationToken,
        frames: FrameSink,
    ) -> ApiResult<ReferenceFacts> {
        // Its own slot, kept whole: the reference is never touched.
        let (info, capped) = record_into(&self.app, Slot::Message, max_secs, stop, frames).await?;
        Ok(facts(ReferenceKind::Recording, &info, capped, None))
    }

    async fn import_video(&self, url: &str, start: f64, end: f64) -> ApiResult<ReferenceFacts> {
        let r = commands::import_reference_from_video(
            self.app.clone(),
            self.app.state(),
            url.into(),
            start,
            end,
        )
        .await
        .map_err(api_error)?;
        *lock(&self.host().made) = Some((ReferenceKind::Video, Some(r.source)));
        Ok(facts(ReferenceKind::Video, &r.clip, false, None))
    }

    async fn import_video_again(
        &self,
        url: &str,
        start: f64,
        end: f64,
    ) -> ApiResult<ReferenceFacts> {
        let state = self.app.state::<AppState>();
        let r = commands::import_video_reference(&self.app, &state, url.into(), start, end, true)
            .await
            .map_err(api_error)?;
        *lock(&self.host().made) = Some((ReferenceKind::Video, Some(r.source)));
        Ok(facts(ReferenceKind::Video, &r.clip, false, None))
    }

    async fn recall_video(
        &self,
        url: &str,
        start: f64,
        end: f64,
    ) -> Option<cs_engine::downloads::VideoRecall> {
        let state = self.app.state::<AppState>();
        state.engine.recall_video(url, start, end, false).await.ok()
    }

    async fn probe_file(&self, path: &Path) -> ApiResult<ProbedFile> {
        let i = commands::probe_audio_file(self.app.state(), path.to_string_lossy().into_owned())
            .await
            .map_err(api_error)?;
        Ok(ProbedFile {
            file_name: i.file_name,
            duration_secs: i.duration_secs,
            codec: i.codec,
            sample_rate: i.sample_rate,
            channels: u16::try_from(i.channels).unwrap_or(u16::MAX),
            is_video: i.has_video,
        })
    }

    async fn import_file(&self, path: &Path, start: f64, end: f64) -> ApiResult<ReferenceFacts> {
        let r = commands::import_reference_from_file(
            self.app.state(),
            path.to_string_lossy().into_owned(),
            start,
            end,
        )
        .await
        .map_err(api_error)?;
        *lock(&self.host().made) = Some((ReferenceKind::File, Some(r.source)));
        Ok(facts(ReferenceKind::File, &r.clip, false, None))
    }

    async fn play(&self, clip: HostClip) -> ApiResult<()> {
        self.play_id(clip).await.map(|_| ())
    }

    async fn play_tracked(&self, clip: HostClip) -> ApiResult<Played> {
        let clips = self.app.state::<AppState>().clips.clone();
        // Subscribed before it starts: even a very short clip's end is heard.
        let mut ends = clips.subscribe_ends();
        let mut pauses = clips.subscribe_pauses();
        let id = self.play_id(clip).await?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let (ptx, prx) = tokio::sync::watch::channel(false);
        tauri::async_runtime::spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                let ended = tokio::select! {
                    e = ends.recv() => e,
                    p = pauses.recv() => {
                        if let Ok((i, on)) = p
                            && i == id
                        {
                            ptx.send_replace(on);
                        }
                        continue;
                    }
                };
                match ended {
                    Ok((i, how)) if i == id => {
                        let _ = tx.send(match how {
                            crate::clips::EndKind::Finished => PlayEnd::Finished,
                            crate::clips::EndKind::Stopped => PlayEnd::Stopped,
                            crate::clips::EndKind::Cut => PlayEnd::Cut,
                            crate::clips::EndKind::Failed => PlayEnd::Failed,
                        });
                        return;
                    }
                    Ok(_) => {}
                    // Missed ends: ask whether it still plays.
                    Err(RecvError::Lagged(_)) => {
                        if clips.playing_id() != Some(id) {
                            let _ = tx.send(PlayEnd::Stopped);
                            return;
                        }
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
        Ok(Played {
            id,
            secs: self.app.state::<AppState>().clips.playback_secs(id),
            ended: Some(rx),
            paused: Some(prx),
        })
    }

    async fn play_tracked_at(&self, clip: HostClip, start_secs: f64) -> ApiResult<Played> {
        commands::play_from(start_secs, self.play_tracked(clip)).await
    }

    async fn stop_playing(&self) {
        let _ = commands::stop_playback(self.app.state()).await;
    }

    async fn seek_playing(&self, secs: f64) -> Option<f64> {
        commands::seek_playback(&self.app.state::<AppState>(), secs).await
    }

    async fn pause_playing(&self) -> bool {
        commands::pause_playback(&self.app.state::<AppState>())
    }

    async fn resume_playing(&self) -> bool {
        commands::resume_playback(&self.app.state::<AppState>())
    }

    async fn clean(&self) -> ApiResult<CleanedFacts> {
        let c = commands::clean_reference(self.app.clone(), self.app.state())
            .await
            .map_err(api_error)?;
        Ok(CleanedFacts {
            cleaners: c.cleaning.stages.iter().map(|s| s.name.clone()).collect(),
            secs: c.cleaning.total_secs(),
            reference: facts(self.kind(), &c.clip, false, Some("cleaned")),
        })
    }

    async fn choose_version(&self, cleaned: bool) -> ApiResult<ReferenceFacts> {
        let v = if cleaned {
            ReferenceVersion::Cleaned
        } else {
            ReferenceVersion::Original
        };
        let info = commands::choose_reference_version(self.app.state(), v).map_err(api_error)?;
        Ok(facts(
            self.kind(),
            &info,
            false,
            Some(if cleaned { "cleaned" } else { "original" }),
        ))
    }

    async fn transcribe(&self, language: &str) -> ApiResult<String> {
        commands::transcribe_reference(self.app.clone(), self.app.state(), language.into())
            .await
            .map(|t| t.text)
            .map_err(api_error)
    }

    async fn reference(&self) -> Option<ReferenceFacts> {
        let clip = self.app.state::<AppState>().clips.get(Slot::Reference)?;
        let info = crate::clips::ClipInfo {
            duration_secs: clip.duration_secs(),
            trimmed_secs: 0.0,
            cut_secs: 0.0,
            noisy: false,
            snr_db: None,
        };
        Some(facts(self.kind(), &info, false, None))
    }

    async fn reference_audio(&self) -> ApiResult<Mono> {
        let clip = self
            .app
            .state::<AppState>()
            .clips
            .get(Slot::Reference)
            .ok_or_else(|| ApiError::not_found("There is no reference."))?;
        Ok(Mono {
            samples: clip.samples,
            rate: clip.sample_rate,
        })
    }
}

#[async_trait]
impl WorkflowHost for AppFlowHost {
    fn keep_resume_point(&self, point: Option<cs_server::workflows::resume_work::ResumePoint>) {
        crate::resume::keep(point);
    }

    fn background_done(
        &self,
        workflow: &'static str,
        out: Result<serde_json::Map<String, serde_json::Value>, String>,
    ) {
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            crate::resume::background_done(&app, workflow, out).await;
        });
    }

    async fn clipboard_text(&self) -> Option<String> {
        tauri::async_runtime::spawn_blocking(crate::clipboard::text)
            .await
            .ok()
            .flatten()
    }

    /// The recording kept with voice `id` becomes the reference being
    /// prepared, as it was cloned (with its version before cleaning when
    /// the cleaned one was), and the voice's source is what the new voice
    /// will keep: the consent step words it as for that source.
    async fn use_voice_original(&self, id: &str) -> ApiResult<cs_server::workflows::VoiceOriginal> {
        let state = self.app.state::<AppState>();
        let voice = state.engine.voice(id).await.ok_or_else(|| {
            ApiError::not_found(cs_lang::mt!(workflows::clone_voice::NO_ORIGINAL_HOST))
        })?;
        let kept = state.engine.voice_original(id).await.ok_or_else(|| {
            ApiError::not_found(cs_lang::mt!(workflows::clone_voice::NO_ORIGINAL_HOST))
        })?;
        let record = voice.original.clone();
        let cleaning = voice.cleaning.clone();
        let used = kept.used().to_path_buf();
        let before = kept.cleaned.as_ref().map(|_| kept.original.clone());
        let (used, before) = blocking(move || -> Result<(Clip, Option<Clip>)> {
            let used = Clip::load_wav(&used)?;
            let before = before.map(|p| Clip::load_wav(&p)).transpose()?;
            Ok((used, before))
        })
        .await
        .map_err(api_error)?
        .map_err(api_error)?;
        let secs = f64::from(used.duration_secs());
        let cleaned = before.zip(cleaning);
        let version = cleaned.as_ref().map(|_| "cleaned");
        state.clips.set_kept(used, cleaned);
        let kind = match &voice.source {
            Some(ReferenceSource::Video(_)) => ReferenceKind::Video,
            Some(ReferenceSource::File(_)) => ReferenceKind::File,
            _ => ReferenceKind::Recording,
        };
        *lock(&self.host().made) = Some((kind, voice.source.clone()));
        Ok(cs_server::workflows::VoiceOriginal {
            reference: ReferenceFacts {
                kind,
                duration_secs: secs,
                trimmed_secs: 0.0,
                cut_secs: 0.0,
                capped: false,
                too_short: secs < MIN_SPEECH_SECS,
                version: version.map(String::from),
                noisy: false,
                snr_db: None,
                ended: None,
            },
            transcript: record.map(|r| r.text).unwrap_or_default(),
        })
    }

    async fn cancel_install(&self) {
        crate::commands::cancel_model_install(self.app.state::<AppState>());
    }

    async fn request_clone_install(&self, model: ModelId) -> ApiResult<()> {
        let m = crate::model_requests::voice_install(&self.app, model)
            .await
            .map_err(|e| cs_server::ApiError::invalid(e.to_string()))?;
        if m.bytes == 0 {
            return Ok(());
        }
        crate::model_requests::file_and_show(&self.app, m)?;
        self.app
            .state::<crate::model_requests::ModelRequests>()
            .for_workflow(model.as_str());
        Ok(())
    }

    async fn install_pending(&self, model: ModelId) -> bool {
        let waiting = self
            .app
            .state::<crate::model_requests::ModelRequests>()
            .waiting_for(model.as_str(), crate::commands::now_ms());
        let running = crate::installation::get_installation_status(self.app.state::<AppState>())
            .is_some_and(|s| s.running() && s.model == model.as_str());
        waiting || running
    }

    async fn open_token_settings(&self) -> ApiResult<()> {
        crate::settings_api::open_settings_at(&self.app, "huggingface");
        Ok(())
    }

    async fn open_model_page(&self, url: &str) -> ApiResult<()> {
        cs_server::stage::browser::open_url(url)
            .map_err(|e| cs_server::ApiError::unavailable(e.to_string()))
    }

    fn isolation(&self) -> Option<Arc<dyn cs_server::isolation::IsolationHost>> {
        Some(crate::isolation::host(&self.app))
    }

    fn editing(&self) -> Option<Arc<dyn cs_server::editing::EditHost>> {
        Some(crate::editing::host(&self.app))
    }

    async fn recent_download(&self) -> Option<PathBuf> {
        crate::page::recent_audio_download(&self.app)
    }

    async fn page_audio_count(&self) -> usize {
        crate::page::page_audio_count(&self.app)
    }

    async fn collect_page_audio(
        &self,
        search: cs_server::workflows::NotesSearch,
    ) -> ApiResult<cs_server::workflows::NotesFound> {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .collect_audio(search)
        .await
    }

    async fn page_shown(&self) -> bool {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .shown()
    }

    async fn page_rows(&self, max: usize) -> Vec<String> {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .rows(max)
        .await
    }

    async fn open_discussion(&self, name: &str) -> ApiResult<cs_server::workflows::Discussion> {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .open_discussion(name)
        .await
    }

    async fn open_row(&self, title: &str) -> ApiResult<cs_server::workflows::Discussion> {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .open_row(title)
        .await
    }

    fn page_use(&self, running: cs_server::workflows::PageUse) {
        crate::page::page_use(&self.app, running);
    }

    fn clone_task_changed(&self, old: u64, new: Option<(u64, &str)>) {
        crate::page::clone_task_changed(&self.app, old, new);
    }

    async fn page_readiness(&self) -> cs_server::workflows::PageReadiness {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .readiness()
        .await
    }

    async fn show_page(&self) {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .show_page();
    }

    async fn recent_downloads(&self, n: usize) -> Vec<PathBuf> {
        crate::page::recent_audio_downloads(&self.app, n)
    }

    async fn note_quality(&self, path: &Path) -> ApiResult<cs_engine::note_quality::NoteQuality> {
        // A note measured is a note offered: decoded ahead, in the
        // background, so its Play starts at once.
        {
            let (app, path) = (self.app.clone(), path.to_path_buf());
            tauri::async_runtime::spawn(async move {
                let state = app.state::<AppState>();
                let cancel = tokio_util::sync::CancellationToken::new();
                if let Err(e) = state.engine.listen_file_audio(&path, &cancel).await {
                    log::info!("stage: a note could not be decoded ahead: {e}");
                }
            });
        }
        let path = path.to_path_buf();
        commands::blocking(move || {
            cs_engine::media::decode_range(&path, 0.0, 60.0)
                .map(|d| cs_engine::note_quality::measure(&d.samples, d.sample_rate))
        })
        .await
        .map_err(|e| ApiError::failed(e.to_string()))?
        .map_err(|e| ApiError::failed(e.to_string()))
    }

    fn record_change(&self, change: cs_server::StateChange) {
        crate::assistant::record_state_change(&self.app, change);
    }

    fn known_names(&self) -> Option<Arc<cs_server::pseudonyms::Pseudonyms>> {
        Some(
            self.app
                .try_state::<crate::state::AppState>()?
                .pseudonyms
                .clone(),
        )
    }

    fn recorded_act(&self, seq: u64) -> Option<(cs_server::StateChange, Option<String>)> {
        let history = &self
            .app
            .try_state::<crate::state::AppState>()?
            .action_history;
        let act = history.get(seq)?;
        let title = act
            .discussion
            .as_deref()
            .and_then(|d| history.discussion_title(d));
        Some((act, title))
    }

    /// The brain chosen at first run: the owner's steps come next. A voice
    /// picked among those isolated from a video: `clone_voice` takes it
    /// over at its transcript check (consent asked there).
    fn workflow_done(&self, name: &'static str, result: &serde_json::Value) {
        // "Depuis foobar" → "c'est un site web" → its address: the user's
        // own answer on a trusted step opens it.
        if name == "clone_voice"
            && result["source"] == "website"
            && let Some(url) = result["open"].as_str()
        {
            let (app, url) = (self.app.clone(), url.to_string());
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::page::open_for_user(&app, &url).await {
                    log::info!("page: the site the user gave was not opened: {}", e.message);
                }
            });
            return;
        }
        // "Send…" in the generated audio: send_voice_message with that
        // audio, to whom and where the user said.
        if name == "generated_audio"
            && let (Some(audio), Some(to)) = (
                Some(result["send"]["audio"].clone()).filter(|a| a.is_array() || a.is_string()),
                result["send"]["to"].as_str(),
            )
        {
            let app = self.app.clone();
            let mut args = serde_json::Map::new();
            args.insert("audio".into(), audio);
            args.insert("to".into(), to.into());
            if let Some(site) = result["send"]["site"].as_str() {
                args.insert("site".into(), site.into());
            }
            tauri::async_runtime::spawn(async move {
                let Some(h) = app.try_state::<StageHost>() else {
                    return;
                };
                if let Err(e) = h
                    .workflows
                    .start(
                        "send_voice_message",
                        &args,
                        cs_server::workflows::Origin::Click,
                    )
                    .await
                {
                    log::info!(
                        "voice message: the generated audio was not sent: {}",
                        e.message
                    );
                    h.stage
                        .toast(cs_server::stage::Tone::Warning, &e.message, Some(8000));
                }
            });
            return;
        }
        if name == "isolate_voices"
            && let (Some(id), Some(n)) = (
                result["handover"]["isolation"].as_str(),
                result["handover"]["voice"].as_u64(),
            )
        {
            let (app, id) = (self.app.clone(), id.to_string());
            let language = result["handover"]["language"]
                .as_str()
                .filter(|l| !l.is_empty())
                .map(String::from);
            let carry = result["handover"]["carry"].as_object().cloned();
            tauri::async_runtime::spawn(async move {
                let Some(h) = app.try_state::<StageHost>() else {
                    return;
                };
                // The isolation workflow has ended (the lock is free once
                // this task runs).
                let mut args = serde_json::Map::new();
                args.insert("isolation".into(), id.into());
                args.insert("isolated_voice".into(), n.into());
                // Carried by the hand-over: clone_voice opens at the first
                // step that needs the user (the name), the model answers
                // nothing for them.
                if let Some(l) = language {
                    args.insert("language".into(), l.into());
                }
                // What clone_voice had gathered before it handed the link
                // to the isolation (name, language, models).
                if let Some(c) = carry {
                    args.extend(c);
                }
                if let Err(e) = h
                    .workflows
                    .start("clone_voice", &args, cs_server::workflows::Origin::Click)
                    .await
                {
                    log::warn!("isolation: clone_voice could not take over: {}", e.message);
                    toast(&app, Tone::Danger, &e.message);
                }
            });
            return;
        }
        // "Envoie-le à Alice" in the audio editor: send_voice_message with
        // the file open there (remembered as the file last chosen).
        if name == "audio_workbench"
            && let Some(to) = result["send"]["to"].as_str()
        {
            let app = self.app.clone();
            let mut args = serde_json::Map::new();
            args.insert("file".into(), "last".into());
            args.insert("to".into(), to.into());
            if let Some(site) = result["send"]["site"].as_str() {
                args.insert("site".into(), site.into());
            }
            tauri::async_runtime::spawn(async move {
                let Some(h) = app.try_state::<StageHost>() else {
                    return;
                };
                if let Err(e) = h
                    .workflows
                    .start(
                        "send_voice_message",
                        &args,
                        cs_server::workflows::Origin::Click,
                    )
                    .await
                {
                    log::info!("workbench: the file was not sent: {}", e.message);
                    toast(&app, Tone::Warning, &e.message);
                }
            });
            return;
        }
        // "Clone cette voix" in the audio editor: clone_voice with the
        // edited clip as the reference, or at its range step on a span of
        // the file longer than a reference (consent asked there).
        if name == "audio_workbench" && result["private"].is_object() {
            let p = result["private"].clone();
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move {
                let Some(h) = app.try_state::<StageHost>() else {
                    return;
                };
                let mut args = serde_json::Map::new();
                if let Some(id) = p["edited"].as_str() {
                    args.insert("edited".into(), id.into());
                } else if let (Some(f), Some(a), Some(b)) =
                    (p["file"].as_str(), p["start"].as_f64(), p["end"].as_f64())
                {
                    args.insert("path".into(), f.into());
                    args.insert("start".into(), a.into());
                    args.insert("end".into(), b.into());
                } else {
                    return;
                }
                if let Some(l) = p["language"].as_str().filter(|l| !l.is_empty()) {
                    args.insert("language".into(), l.into());
                }
                if let Err(e) = h
                    .workflows
                    .start("clone_voice", &args, cs_server::workflows::Origin::Click)
                    .await
                {
                    log::warn!("workbench: clone_voice could not take over: {}", e.message);
                    toast(&app, Tone::Danger, &e.message);
                }
            });
            return;
        }
        // "Cloner une nouvelle voix avec ce modèle": clone_voice at its
        // first step, the model chosen (never a mode on its own).
        if name == "choose_voice_for_model"
            && let Some(model) = result["clone"]["model"].as_str()
        {
            let (app, model) = (self.app.clone(), model.to_string());
            tauri::async_runtime::spawn(async move {
                let Some(h) = app.try_state::<StageHost>() else {
                    return;
                };
                let mut args = serde_json::Map::new();
                args.insert("model".into(), model.into());
                if let Err(e) = h
                    .workflows
                    .start("clone_voice", &args, cs_server::workflows::Origin::Click)
                    .await
                {
                    toast(&app, Tone::Danger, &e.message);
                }
            });
            return;
        }
        if name != "choose_brain" || result["status"] == "refused" {
            return;
        }
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<AppState>();
            if let Err(e) = commands::update_settings(&state, |s| s.init.brain_chosen()).await {
                log::warn!("first run: could not save the brain step: {e}");
            }
            // The setup wizard's assistant page ends on it.
            commands::emit(&app, EV_BRAIN_CHOSEN, ());
            crate::owner::continue_init(&app);
        });
    }

    fn audio_devices(&self) -> Option<Arc<dyn cs_server::audio_devices::AudioDevicesHost>> {
        Some(Arc::new(crate::audio_devices::AppAudioDevices {
            app: self.app.clone(),
        }))
    }

    #[cfg(any(target_os = "macos", windows))]
    async fn close_directory(&self, dir: Option<&Path>) -> ApiResult<String> {
        let finder = self.finder.clone();
        let dir = dir.map(Path::to_owned);
        tokio::task::spawn_blocking(move || finder.close(dir.as_deref()))
            .await
            .map_err(|_| ApiError::failed("The file manager task failed."))?
    }

    async fn open_directory(&self, dir: &Path) -> ApiResult<()> {
        let dir = dir.to_owned();
        #[cfg(any(target_os = "macos", windows))]
        let finder = self.finder.clone();
        tokio::task::spawn_blocking(move || {
            if !dir.is_absolute() || !dir.is_dir() {
                return Err(ApiError::invalid("Choose an existing directory."));
            }
            // Target the file manager, not a file association (notably
            // .app bundles), and keep a receipt so `close_directory` closes
            // only this window.
            #[cfg(any(target_os = "macos", windows))]
            {
                finder.open(dir)
            }
            #[cfg(not(any(target_os = "macos", windows)))]
            {
                tauri_plugin_opener::open_path(dir, None::<&str>)
                    .map_err(|_| ApiError::failed("The file manager could not open the directory."))
            }
        })
        .await
        .map_err(|_| ApiError::failed("The file manager task failed."))?
    }

    async fn voices(&self) -> Vec<VoiceMeta> {
        self.app.state::<AppState>().engine.list_voices().await
    }

    async fn voice_models(&self) -> Vec<ModelInfo> {
        self.app.state::<AppState>().engine.list_models().await
    }

    /// The model of the assistant's voice, else the default for new voices.
    async fn current_voice_model(&self) -> Option<ModelId> {
        active_voice_model(&self.app).await
    }

    async fn default_model(&self) -> Option<ModelId> {
        self.app
            .state::<AppState>()
            .settings
            .lock()
            .await
            .last_model_id
    }

    async fn assistant_voice(&self) -> Option<String> {
        let state = self.app.state::<AppState>();
        let voices = state.engine.list_voices().await;
        let s = state.settings.lock().await;
        crate::assistant::resolve_voice(
            s.assistant_voice_id.as_deref(),
            s.last_voice_id.as_deref(),
            &voices,
        )
        .map(|v| v.id.clone())
    }

    /// `consent` proves the trusted confirm was ticked and pressed: the
    /// stage's equivalent of the New voice consent checkbox.
    async fn create_voice(&self, order: VoiceOrder, consent: Consent) -> ApiResult<VoiceMeta> {
        // The trusted click's `Consent` is the proof; the command's flag
        // below stands for it.
        let _ = consent;
        let reference = order.text.map(|t| match t {
            VoiceText::Script(text) => ReferenceText::Script { text },
            VoiceText::Transcript(text) => ReferenceText::Transcript { text },
        });
        if let Some(from) = order.from_voice {
            let transcript = reference.and_then(|r| match r {
                ReferenceText::Transcript { text } => Some(text),
                ReferenceText::Script { .. } => None,
            });
            let v = commands::clone_voice_from_original(
                self.app.clone(),
                self.app.state(),
                from,
                order.name,
                order.model,
                transcript,
                true,
                order.replace,
            )
            .await
            .map_err(api_error)?;
            *lock(&self.host().made) = None;
            commands::emit(&self.app, local_api::EV_VOICE_ADDED, v.clone());
            return self
                .app
                .state::<AppState>()
                .engine
                .voice(&v.id)
                .await
                .ok_or_else(|| ApiError::failed("The new voice could not be read back."));
        }
        let source = lock(&self.host().made).as_ref().and_then(|m| m.1.clone());
        let v = commands::create_voice(
            self.app.clone(),
            self.app.state(),
            order.name,
            order.language,
            reference,
            order.model,
            source,
            order.replace,
        )
        .await
        .map_err(api_error)?;
        *lock(&self.host().made) = None;
        commands::emit(&self.app, local_api::EV_VOICE_ADDED, v.clone());
        self.app
            .state::<AppState>()
            .engine
            .voice(&v.id)
            .await
            .ok_or_else(|| ApiError::failed("The new voice could not be read back."))
    }

    async fn forget_original(&self, id: &str) -> ApiResult<cs_engine::VoiceMeta> {
        let state = self.app.state::<AppState>();
        let meta = state.engine.forget_original(id).await.map_err(|e| {
            log::warn!("clone_voice: forgetting the recording of {id}: {e}");
            ApiError::failed(e.to_string())
        })?;
        let _ = tauri::Emitter::emit(&self.app, crate::voice_deletion::EV_VOICES_CHANGED, ());
        Ok(meta)
    }

    async fn discard_reference(&self) {
        let state = self.app.state::<AppState>();
        state.clips.clear(Slot::Reference);
        *lock(&self.host().made) = None;
    }

    async fn say(&self, text: &str) -> bool {
        assistant::say_alone(&self.app, text).await
    }

    async fn hush(&self) {
        assistant::hush_notice(&self.app).await;
    }

    fn clip_playing(&self) -> bool {
        self.app.state::<AppState>().clips.clip_playing()
    }

    async fn start_dir(&self) -> Option<PathBuf> {
        let s = self.app.state::<AppState>();
        let dir = s.settings.lock().await.last_browse_dir.clone()?;
        Some(PathBuf::from(dir))
    }

    async fn remember_dir(&self, dir: &Path) {
        let s = self.app.state::<AppState>();
        let d = dir.to_string_lossy().into_owned();
        if let Err(e) = commands::update_settings(&s, |x| x.last_browse_dir = Some(d)).await {
            log::warn!("stage: the last folder could not be saved: {e}");
        }
    }

    async fn remember_file(&self, path: &Path) {
        *self.last_file.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_path_buf());
    }

    async fn shown_site(&self) -> Option<String> {
        crate::page::shown_url(&self.app).and_then(|u| u.host_str().map(String::from))
    }

    async fn discord_owner(&self) -> Option<cs_server::workflows::settings::discord::Owner> {
        self.discord_setup().await?.owner().await
    }

    async fn prepare_discord(
        &self,
        owner: &cs_server::workflows::settings::discord::Owner,
    ) -> bool {
        let Some(api) = self.discord_setup().await else {
            return false;
        };
        match api.prepare(owner).await {
            Some(Some(url)) => crate::page::open_kept(&self.app, &url).await.is_ok(),
            Some(None) => true,
            None => false,
        }
    }

    async fn discord_rooms(
        &self,
        owner: &cs_server::workflows::settings::discord::Owner,
    ) -> Vec<cs_server::workflows::settings::discord::Room> {
        let Some(api) = self.discord_setup().await else {
            return vec![];
        };
        tokio::time::timeout(std::time::Duration::from_secs(12), api.rooms(owner))
            .await
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    async fn open_discord_portal(&self) -> Option<u64> {
        crate::page::open_discord_portal(&self.app).await
    }

    async fn discord_portal_step(
        &self,
        portal: &cs_server::workflows::settings::discord::Portal,
    ) -> serde_json::Value {
        crate::page::discord_portal_step(&self.app, portal).await
    }

    async fn open_site(&self, host: &str) -> cs_server::studio::ApiResult<()> {
        let shown =
            crate::page::shown_url(&self.app).map(|u| u.host_str().unwrap_or_default().to_string());
        if shown.as_deref() == Some(host) {
            return Ok(());
        }
        crate::page::open_kept(&self.app, &cs_server::messaging_sites::open_url(host))
            .await
            .map(|_| ())
    }

    async fn open_site_for_task(&self, host: &str) -> cs_server::studio::ApiResult<()> {
        let shown =
            crate::page::shown_url(&self.app).map(|u| u.host_str().unwrap_or_default().to_string());
        if shown.as_deref() == Some(host) {
            return Ok(());
        }
        crate::page::open_for_task(&self.app, &cs_server::messaging_sites::open_url(host))
            .await
            .map(|_| ())
    }

    fn opens_sites(&self) -> bool {
        crate::page::can_show(&self.app)
    }

    async fn open_chat(&self) -> Option<String> {
        crate::page::AppPages {
            app: self.app.clone(),
        }
        .open_chat()
        .await
    }

    async fn composer_draft(&self) -> Option<String> {
        self.app
            .try_state::<Arc<crate::voice_message::AppVoiceMessages>>()?
            .take_draft()
            .await
    }

    async fn last_file(&self) -> Option<PathBuf> {
        self.last_file
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|p| p.is_file())
    }

    async fn pick_file(&self) -> ApiResult<Option<PathBuf>> {
        use tauri_plugin_dialog::DialogExt;
        let exts: Vec<&str> = cs_engine::media::SUPPORTED_EXTENSIONS.to_vec();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut d = self.app.dialog().file().add_filter("Audio", &exts);
        if let Some(dir) = self.start_dir().await {
            d = d.set_directory(dir);
        }
        d.pick_file(move |f| {
            let _ = tx.send(f.and_then(|f| f.into_path().ok()));
        });
        let picked = rx.await.unwrap_or(None);
        if let Some(parent) = picked.as_ref().and_then(|p| p.parent()) {
            self.remember_dir(parent).await;
        }
        Ok(picked)
    }

    async fn design_preview(
        &self,
        card: &str,
        language: &str,
    ) -> ApiResult<cs_engine::DesignedPreview> {
        let p = crate::designed::preview(&self.app, card, language)
            .await
            .map_err(api_error)?;
        *lock(&self.host().designed) = Some(p.id.clone());
        Ok(p)
    }

    /// No [`Consent`]: the engine adopts only a sample it generated, by id,
    /// so no recording of a real person can come this way.
    async fn adopt_designed(
        &self,
        preview_id: &str,
        name: &str,
        replace: Option<&str>,
    ) -> ApiResult<VoiceMeta> {
        crate::designed::adopt(&self.app, preview_id, name, replace)
            .await
            .map_err(api_error)
    }

    async fn speak_with(&self, voice_id: &str, text: &str) -> ApiResult<()> {
        let state = self.app.state::<AppState>();
        let dir = self.host().cache.clone();
        let wav = dir.join(format!("first-words-{}.wav", std::process::id()));
        let d = dir.clone();
        blocking(move || std::fs::create_dir_all(&d))
            .await
            .map_err(api_error)?
            .map_err(|e| ApiError::failed(e.to_string()))?;
        let options = commands::speech_options();
        let info = state
            .engine
            .generate_speech(voice_id, text, &wav, options, &|_| {})
            .await
            .map_err(|e| api_error(e.into()))?;
        state.speech_timings.generated(&wav, &info, "voice_preview");
        let w = wav.clone();
        let clip = blocking(move || {
            let c = Clip::load_wav(&w);
            let _ = std::fs::remove_file(&w);
            c
        })
        .await
        .map_err(api_error)?
        .map_err(|e| api_error(e.into()))?;
        commands::play(
            &state,
            &self.app,
            clip,
            crate::clips::Source::VoicePreview(wav),
        )
        .await
        .map(|_| ())
        .map_err(api_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The browser window is the user's choice of surface, or the last
    /// resort when the app's window cannot be shown; never because a web
    /// page is shown in the app.
    #[test]
    fn the_browser_window_only_for_the_browser_surface_or_no_app_window() {
        assert!(!use_browser(StageSurface::App, true));
        assert!(use_browser(StageSurface::App, false));
        assert!(use_browser(StageSurface::Browser, true));
        assert!(use_browser(StageSurface::Browser, false));
    }

    /// Every workflow a scene hands over to is registered by the app (the
    /// fake hosts of cs-server's tests have them all; the app's list is its
    /// own): each required workflow's module is constructed in
    /// `StageHost::new`, and the names match the modules.
    #[test]
    fn every_hand_over_target_is_registered_in_the_app() {
        use cs_server::workflows::WorkflowDef;
        let src = include_str!("stage.rs");
        let new = &src[src.find("pub fn new(app: &AppHandle").unwrap()..];
        let new = &new[..new.find("cs_server::workflows::IDLE_TIMEOUT").unwrap()];
        fn module(name: &str) -> &str {
            match name {
                "send_voice_message" => "voice_message",
                "choose_voice_for_model" => "voice_for_model",
                n => n,
            }
        }
        for name in REQUIRED_WORKFLOWS
            .iter()
            .chain(cs_server::workflows::open_files::HANDOVER_TARGETS.iter())
        {
            let m = module(name);
            assert!(
                new.contains(&format!("cs_server::workflows::{m}::Def")),
                "{name} is not registered by the app"
            );
        }
        let defs: [&dyn WorkflowDef; 5] = [
            &cs_server::workflows::clone_voice::Def,
            &cs_server::workflows::isolate_voices::Def,
            &cs_server::workflows::browse_directory::Def,
            &cs_server::workflows::audio_workbench::Def,
            &cs_server::workflows::open_files::Def,
        ];
        for d in defs {
            assert_eq!(module(d.name()), d.name());
        }
        assert!(missing_workflows(REQUIRED_WORKFLOWS).is_empty());
        assert!(missing_workflows(&["clone_voice"]).contains(&"audio_workbench"));
    }

    #[test]
    fn presence_follows_the_assistant_and_hands_free() {
        use HfState as H;
        use Phase as P;
        use PresenceState as S;
        let p =
            |phase, tool, hf, asleep, blocked| presence_of(phase, tool, hf, asleep, blocked, false);
        assert_eq!(p(P::Idle, None, H::Off, false, false), S::Idle);
        assert_eq!(p(P::Idle, None, H::Waiting, false, false), S::Waiting);
        assert_eq!(p(P::Idle, None, H::Hearing, false, false), S::Hearing);
        assert_eq!(p(P::Idle, None, H::Paused, false, false), S::Paused);
        assert_eq!(
            presence_of(P::Idle, None, H::Off, false, false, true),
            S::Paused
        );
        assert_eq!(
            presence_of(P::Idle, None, H::Off, false, true, true),
            S::Paused
        );
        assert_eq!(p(P::Idle, None, H::Waiting, true, false), S::Sleeping);
        assert_eq!(p(P::Idle, None, H::Waiting, false, true), S::Blocked);
        assert_eq!(
            p(P::Transcribing, None, H::Busy, false, false),
            S::Transcribing
        );
        assert_eq!(p(P::Thinking, None, H::Busy, false, true), S::Thinking);
        assert_eq!(p(P::LoadingModel, None, H::Busy, false, false), S::Loading);
        assert_eq!(
            p(P::CallingTool, Some("speak"), H::Busy, false, false),
            S::Tool
        );
        assert_eq!(
            p(P::CallingTool, Some("ui_ask"), H::Hearing, false, false),
            S::Hearing
        );
        assert_eq!(
            p(P::CallingTool, Some("ui_ask"), H::Busy, false, false),
            S::Waiting
        );
        assert_eq!(p(P::Speaking, None, H::Busy, false, false), S::Speaking);
    }

    #[test]
    fn styles_map() {
        assert_eq!(style_of(AppStyle::Orb), PresenceStyle::Orb);
    }
}
