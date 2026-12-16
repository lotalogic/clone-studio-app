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

//! Host wiring for `watch_discussion` and `reply_draft` (draft-only and
//! bounded automatic-reply mode):
//! - Manages the single active background watcher task (`DiscussionWatch`, in
//!   memory only — never persisted as a resume point across launches).
//! - Reads messages via `page::host_driver` and downloads incoming voice notes
//!   via `page::note_saver`.
//! - Transcribes downloaded voice notes with the app's active speech-to-text
//!   engine (`AppTranscriber`).
//! - Drafts replies through the user's current assistant brain with NO tools
//!   and nonce-wrapped untrusted-data tags (`AppDrafter`).
//! - In bounded automatic-reply mode (enabled ONLY by a trusted
//!   `AutoReplyGrant`), sends each reply through the existing `AppVoiceMessages`
//!   host send sequence after re-checking the page address and header
//!   (`AppAutoSender`).
//! - Updates the stage `work` strip (with Stop button `host-work`) and starts
//!   `reply_draft` once the stage is free (`AppWatchSink`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cs_agent::interpreter::cli::{ClaudeConfig, ClaudeOneShot, CodexConfig, CodexExec};
use cs_agent::interpreter::{Backend, Prompt};
use cs_agent::provider::ProviderKind;
use cs_agent::provider::local::EngineLlm;
use cs_engine::WHISPER_SAMPLE_RATE;
use cs_lang::{mt, tr};
use cs_server::discussion_watch::{
    AudioTranscriber, AutoReplyGrant, AutoReplySender, AutoStatus, DraftRequest, IncomingDraft,
    MAX_VOICE_NOTE_SECS, ReplyDrafter, StopReason, WatchHost, WatchPhase, WatchSink, WatchSpec,
    WatchUpdate, WatcherConfig, build_draft_prompt, random_nonce, run_watcher, same_discussion,
    same_host,
};
use cs_server::page_tabs::TabTask;
use cs_server::stage::{Consent, Tone};
use cs_server::workflows::voice_message::{Form, VoiceMessageHost as _};
use cs_server::workflows::{Origin, edit_watch, reply_draft};
use cs_server::{ApiError, ApiResult};
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

use crate::cli_brain::CliBrains;
use crate::commands::blocking;
use crate::state::AppState;

/// How long an incoming draft waits for the stage to become free; past it,
/// the draft waits in the stage's waiting list instead.
const WAIT_STAGE_FREE: Duration = Duration::from_secs(20);

struct ActiveWatch {
    id: u64,
    auto: bool,
    stop: CancellationToken,
    /// Its hold on the page tab it watches.
    tab: crate::page::TaskTab,
    /// Live editable voice and reply instructions (discussion, site, and
    /// auto-reply bounds are never modified here).
    spec: Arc<Mutex<WatchSpec>>,
}

/// Managed by Tauri: tracks the currently running discussion watcher, if any.
/// Never written to disk and never resumed at launch.
#[derive(Default)]
pub struct DiscussionWatch {
    next_id: AtomicU64,
    active: Mutex<Option<ActiveWatch>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether any discussion watcher (draft-only or automatic) is running.
pub fn is_active(app: &AppHandle) -> bool {
    app.try_state::<DiscussionWatch>()
        .is_some_and(|w| lock(&w.active).is_some())
}

/// Whether bounded automatic replies are currently active.
pub fn is_auto_active(app: &AppHandle) -> bool {
    app.try_state::<DiscussionWatch>()
        .is_some_and(|w| lock(&w.active).as_ref().is_some_and(|a| a.auto))
}

/// Stops the running discussion watcher, if any, and clears its stage strip.
/// Returns `Some(true)` if automatic replies were stopped, `Some(false)` if
/// draft-only watching was stopped, or `None` if nothing was running.
pub fn stop_kind(app: &AppHandle) -> Option<bool> {
    let w = app.try_state::<DiscussionWatch>()?;
    let prev = lock(&w.active).take()?;
    prev.stop.cancel();
    crate::page::release_tab(app, prev.tab);
    if let Some(stage) = app.try_state::<crate::stage::StageHost>() {
        stage.stage.set_work_with_stop(None, None, None);
    }
    log::info!("watch_discussion: stopped by host (auto={})", prev.auto);
    Some(prev.auto)
}

/// Stops the running discussion watcher, if any, and clears its stage strip.
pub fn stop(app: &AppHandle) -> bool {
    stop_kind(app).is_some()
}

/// Opens the trusted `edit_watch` workflow on the stage so the user can edit
/// the active watch's prompt or voice without stopping it or altering bounds.
pub fn open_edit(app: &AppHandle) {
    if !is_active(app) {
        return;
    }
    let Some(host) = app.try_state::<crate::stage::StageHost>() else {
        return;
    };
    let wf = host.workflows.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = wf
            .start(edit_watch::NAME, &serde_json::Map::new(), Origin::Click)
            .await
        {
            log::info!("watch_discussion: edit_watch not opened: {}", e.message);
        }
    });
}

/// Stops the watcher holding page tab `key` (its tab was closed).
pub fn stop_key(app: &AppHandle, key: u64) -> bool {
    let holds = app
        .try_state::<DiscussionWatch>()
        .is_some_and(|w| lock(&w.active).as_ref().is_some_and(|a| a.tab.key() == key));
    holds && stop(app)
}

/// Workflow host implementation for `watch_discussion` and `reply_draft`.
pub struct AppWatchHost {
    pub app: AppHandle,
}

impl AppWatchHost {
    async fn spawn_watch(&self, spec: WatchSpec, grant: Option<AutoReplyGrant>) -> ApiResult<()> {
        if crate::page::context(&self.app).is_none() {
            return Err(ApiError::unavailable(mt!(reply_draft::NO_WATCHER_HOST))
                .with_user(tr!(spec.lang, watch_discussion::NO_PAGE)));
        }
        let Some(watch) = self.app.try_state::<DiscussionWatch>() else {
            return Err(ApiError::unavailable(mt!(reply_draft::NO_WATCHER_HOST)));
        };
        let is_auto = grant.is_some();
        // One watch at a time: the one it replaces (automatic replies
        // switched on) lets its tab go before this one takes it.
        let old = lock(&watch.active).take();
        if let Some(old) = old {
            old.stop.cancel();
            crate::page::release_tab(&self.app, old.tab);
        }
        let task = if is_auto {
            TabTask::AutoReplying
        } else {
            TabTask::Watching
        };
        // The watched discussion's tab, held for the watch's life: the
        // user can open other pages meanwhile, in other tabs.
        let tab = crate::page::claim_tab(&self.app, task, &spec.site)
            .map_err(|e| e.with_user(tr!(spec.lang, watch_discussion::NO_PAGE)))?;
        let id = watch.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let stop = CancellationToken::new();
        let live_spec = Arc::new(Mutex::new(spec.clone()));
        let prev = lock(&watch.active).replace(ActiveWatch {
            id,
            auto: is_auto,
            stop: stop.clone(),
            tab,
            spec: live_spec.clone(),
        });
        if let Some(old) = prev {
            old.stop.cancel();
        }
        let app = self.app.clone();
        let language = spec.lang.code().to_string();
        let lang = spec.lang;
        tauri::async_runtime::spawn(async move {
            let driver = crate::page::host_driver(&app);
            let saver = crate::page::note_saver(&app);
            let transcriber = AppTranscriber {
                app: app.clone(),
                language,
            };
            let drafter = AppDrafter { app: app.clone() };
            let auto_sender = AppAutoSender { app: app.clone() };
            let sink = AppWatchSink {
                app: app.clone(),
                watch_id: id,
                tab,
                lang,
                live_spec,
            };
            // Every page action of the watch (reads, downloads, automatic
            // sends) goes to its own tab, shown or not.
            crate::page::in_tab(
                tab,
                run_watcher(
                    spec,
                    driver.as_ref(),
                    saver.as_ref(),
                    &transcriber,
                    &drafter,
                    is_auto.then_some(&auto_sender as &dyn AutoReplySender),
                    &sink,
                    grant,
                    stop,
                    WatcherConfig::default(),
                ),
            )
            .await;
        });
        Ok(())
    }
}

#[async_trait]
impl WatchHost for AppWatchHost {
    async fn start_watch(&self, spec: WatchSpec) -> ApiResult<()> {
        self.spawn_watch(spec, None).await
    }

    async fn start_auto_watch(&self, spec: WatchSpec, grant: AutoReplyGrant) -> ApiResult<()> {
        self.spawn_watch(spec, Some(grant)).await
    }

    async fn enable_auto_reply(&self, spec: WatchSpec, grant: AutoReplyGrant) -> ApiResult<()> {
        self.spawn_watch(spec, Some(grant)).await
    }

    async fn active_spec(&self) -> Option<WatchSpec> {
        let w = self.app.try_state::<DiscussionWatch>()?;
        let g = lock(&w.active);
        g.as_ref().map(|a| lock(&a.spec).clone())
    }

    async fn update_watch(&self, update: WatchUpdate) -> ApiResult<()> {
        let Some(w) = self.app.try_state::<DiscussionWatch>() else {
            return Err(ApiError::unavailable(mt!(reply_draft::NO_WATCHER_HOST)));
        };
        let g = lock(&w.active);
        let Some(active) = g.as_ref() else {
            return Err(ApiError::unavailable(mt!(reply_draft::NO_WATCHER_HOST)));
        };
        let mut s = lock(&active.spec);
        if !update.voice_id.is_empty() {
            s.voice_id = update.voice_id;
            s.voice_name = update.voice_name;
        }
        if !update.context.trim().is_empty() {
            s.context = update.context;
        }
        log::info!(
            "watch_discussion: live settings updated (auto={}, voice {})",
            active.auto,
            s.voice_id
        );
        Ok(())
    }

    async fn stop_watch(&self) {
        stop(&self.app);
    }

    async fn is_watching(&self) -> bool {
        is_active(&self.app)
    }

    async fn is_auto_replying(&self) -> bool {
        is_auto_active(&self.app)
    }
}

/// Sends one automatic reply through the existing `AppVoiceMessages` host send
/// sequence, re-verifying the page address and conversation header first.
struct AppAutoSender {
    app: AppHandle,
}

#[async_trait]
impl AutoReplySender for AppAutoSender {
    async fn send_auto_reply(
        &self,
        spec: &WatchSpec,
        text: &str,
        consent: &Consent,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        let Some(messages) = self
            .app
            .try_state::<Arc<crate::voice_message::AppVoiceMessages>>()
        else {
            return Err("no_voice_messages".into());
        };
        let Some(shown_url) = crate::page::shown_url(&self.app) else {
            return Err("navigated_away".into());
        };
        if !spec.site.is_empty() {
            let expected = format!("https://{}/", spec.site);
            if !same_host(&expected, shown_url.as_str()) {
                return Err("navigated_away".into());
            }
        }
        let driver = crate::page::host_driver(&self.app);
        let open = cs_server::page_steps::open_title(driver.as_ref())
            .await
            .map_err(|_| "navigated_away".to_string())?;
        if let Some(ref title) = open
            && !same_discussion(&spec.discussion, title)
        {
            return Err("header_mismatch".into());
        }
        let target = messages
            .target(None, None)
            .await
            .map_err(|_| "no_target".to_string())?;
        if let Some(ref chat) = target.chat
            && !same_discussion(&spec.discussion, chat)
        {
            return Err("header_mismatch".into());
        }
        messages
            .generate(&spec.voice_id, text)
            .await
            .map_err(|_| "generate_failed".to_string())?;
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            let label = tr!(
                spec.lang,
                watch_discussion::phase::SENDING,
                name = spec.discussion
            );
            let stop_btn = tr!(spec.lang, watch_discussion::auto::STOP_BUTTON);
            let edit_btn = tr!(spec.lang, watch_discussion::edit::BUTTON);
            host.stage
                .set_work_with_actions(Some(label), None, Some(stop_btn), Some(edit_btn));
        }
        let form = if target.record_pin.is_empty() {
            Form::File
        } else {
            Form::Voice
        };
        let res = messages
            .send(&target, None, form, consent, stop.clone())
            .await;
        messages.discard().await;
        res.map(|_| ()).map_err(|_| "send_failed".to_string())
    }
}

/// Decodes and transcribes a downloaded voice note with the active STT model.
struct AppTranscriber {
    app: AppHandle,
    language: String,
}

#[async_trait]
impl AudioTranscriber for AppTranscriber {
    async fn transcribe(&self, path: &Path) -> Result<String, String> {
        let p = path.to_path_buf();
        let samples = blocking(move || -> Result<Vec<f32>, String> {
            let d = cs_engine::media::decode_range(&p, 0.0, MAX_VOICE_NOTE_SECS)
                .map_err(|e| e.to_string())?;
            let clip = cs_audio::Clip::new(d.samples, d.sample_rate);
            clip.resample(WHISPER_SAMPLE_RATE)
                .map(|c| c.samples)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| e.to_string())??;
        let state = self.app.state::<AppState>();
        let t = state
            .engine
            .transcribe(samples, Some(self.language.clone()))
            .await
            .map_err(|e| e.to_string())?;
        Ok(crate::voices::usable_transcript(&t.text))
    }
}

/// Runs a single prompt through the user's current assistant brain with NO
/// tools and NO web access. Shared by `watch_discussion` (reply drafting) and
/// `outreach` (one-time template drafting from the user's goal).
pub(crate) async fn draft_without_tools(
    app: &AppHandle,
    system: String,
    user: String,
    stop: &CancellationToken,
) -> Result<String, String> {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().await.clone();
    let kind = settings.assistant_provider;

    match kind {
        ProviderKind::Local
        | ProviderKind::Anthropic
        | ProviderKind::Openai
        | ProviderKind::Google
        | ProviderKind::Custom => {
            let mut cfg = crate::assistant::provider_config(
                &settings,
                kind,
                state.engine.active_llm_model().id,
            );
            if let Some(a) = app.try_state::<crate::assistant::Assistant>() {
                cfg.effort = a.effort_in_use(kind, &cfg.model, cfg.effort.take());
            }
            let local: Arc<dyn cs_agent::provider::local::LocalLlm> = Arc::new(EngineLlm {
                engine: state.engine.clone(),
            });
            let provider = cs_agent::build_provider(&cfg, Some(local))
                .map(|p| crate::privacy::provider(app, p))
                .map_err(|e| e.kind().to_string())?;
            cs_agent::ask::ask_once(provider.as_ref(), &system, &[], &user, stop)
                .await
                .map_err(|e| e.kind().to_string())
        }
        ProviderKind::ClaudeCli => {
            let cli = app
                .try_state::<CliBrains>()
                .ok_or_else(|| "no_cli".to_string())?;
            let entry = settings.assistant_providers.get(kind);
            let st = cli
                .status(kind, entry.cli_path.as_deref(), false)
                .await
                .filter(|s| s.usable)
                .ok_or_else(|| "cli_unavailable".to_string())?;
            let program = PathBuf::from(st.path.ok_or_else(|| "no_path".to_string())?);
            let model = entry
                .model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or("haiku")
                .to_string();
            let backend = ClaudeOneShot::new(ClaudeConfig {
                program,
                model,
                effort: Some("low".into()),
                env: Arc::new(|k: &str| std::env::var_os(k)),
                registry: Some(state.engine.child_registry()),
            })
            .map_err(|e| e.to_string())?;
            let guard = crate::privacy::guard(app).ok_or_else(|| "no_state".to_string())?;
            guard
                .backend(backend)
                .interpret(&Prompt { system, user }, stop)
                .await
                .map_err(|e| e.to_string())
        }
        ProviderKind::CodexCli => {
            let cli = app
                .try_state::<CliBrains>()
                .ok_or_else(|| "no_cli".to_string())?;
            let entry = settings.assistant_providers.get(kind);
            let st = cli
                .status(kind, entry.cli_path.as_deref(), false)
                .await
                .filter(|s| s.usable)
                .ok_or_else(|| "cli_unavailable".to_string())?;
            let program = PathBuf::from(st.path.ok_or_else(|| "no_path".to_string())?);
            let model = entry
                .model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .unwrap_or("gpt-6-luna")
                .to_string();
            let backend = CodexExec::new(CodexConfig {
                program,
                model,
                effort: Some("low".into()),
                env: Arc::new(|k: &str| std::env::var_os(k)),
                registry: Some(state.engine.child_registry()),
            })
            .await
            .map_err(|e| e.to_string())?;
            let guard = crate::privacy::guard(app).ok_or_else(|| "no_state".to_string())?;
            guard
                .backend(backend)
                .interpret(&Prompt { system, user }, stop)
                .await
                .map_err(|e| e.to_string())
        }
        ProviderKind::AgyCli => {
            struct AgyNoTools(cs_agent::cli::brain::CliBrain);

            #[async_trait]
            impl Backend for AgyNoTools {
                fn name(&self) -> String {
                    format!(
                        "agy-oneshot/{}",
                        self.0.model.as_deref().unwrap_or("default")
                    )
                }

                async fn interpret(
                    &self,
                    prompt: &Prompt,
                    cancel: &CancellationToken,
                ) -> Result<String, cs_agent::interpreter::BackendError> {
                    cs_agent::cli::acp::ask_no_tools(&self.0, &prompt.system, &prompt.user, cancel)
                        .await
                        .map_err(|e| match e {
                            cs_agent::provider::ProviderError::Cancelled => {
                                cs_agent::interpreter::BackendError::Cancelled
                            }
                            other => cs_agent::interpreter::BackendError::Failed(other.to_string()),
                        })
                }
            }

            let cli = app
                .try_state::<CliBrains>()
                .ok_or_else(|| "no_cli".to_string())?;
            let entry = settings.assistant_providers.get(kind);
            let st = cli
                .status(kind, entry.cli_path.as_deref(), false)
                .await
                .filter(|s| s.usable)
                .ok_or_else(|| "cli_unavailable".to_string())?;
            let program = PathBuf::from(st.path.ok_or_else(|| "no_path".to_string())?);
            let model = entry
                .model
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(String::from);
            let effort = entry
                .effort
                .as_deref()
                .map(str::trim)
                .filter(|e| !e.is_empty())
                .map(String::from)
                .or_else(|| Some("low".into()));
            let (home, run_dir) = cli.draft_dirs();
            let brain = cs_agent::cli::brain::CliBrain {
                kind: cs_agent::cli::CliKind::Agy,
                program,
                model,
                effort,
                home,
                developer: false,
                cwd: run_dir.clone(),
                run_dir,
                codex_catalog: None,
                registry: Some(state.engine.child_registry()),
                timeout: Duration::from_secs(60),
                env: Arc::new(|k: &str| std::env::var_os(k)),
            };
            let guard = crate::privacy::guard(app).ok_or_else(|| "no_state".to_string())?;
            guard
                .backend(AgyNoTools(brain))
                .interpret(&Prompt { system, user }, stop)
                .await
                .map_err(|e| e.to_string())
        }
        ProviderKind::OpencodeCli => {
            log::info!("watch_discussion: tool-less drafting not supported on {kind:?}");
            Err("unsupported_provider".into())
        }
    }
}

/// Drafts replies through the user's current assistant brain with NO tools.
struct AppDrafter {
    app: AppHandle,
}

#[async_trait]
impl ReplyDrafter for AppDrafter {
    async fn draft(&self, req: &DraftRequest, stop: &CancellationToken) -> Result<String, String> {
        let nonce = random_nonce();
        let (system, user) = build_draft_prompt(req, &nonce);
        draft_without_tools(&self.app, system, user, stop).await
    }
}

/// Updates the stage `work` strip, announces automatic replies, and starts
/// `reply_draft` once the stage is free.
struct AppWatchSink {
    app: AppHandle,
    watch_id: u64,
    tab: crate::page::TaskTab,
    /// The watch's language, for what it shows outside its own steps.
    lang: cs_lang::Lang,
    live_spec: Arc<Mutex<WatchSpec>>,
}

impl AppWatchSink {
    fn show_strip(&self, spec: &WatchSpec, auto: Option<&AutoStatus>) {
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            let stop_btn = tr!(spec.lang, watch_discussion::auto::STOP_BUTTON);
            let edit_btn = tr!(spec.lang, watch_discussion::edit::BUTTON);
            let label = match auto {
                Some(st) => tr!(
                    spec.lang,
                    watch_discussion::auto::STRIP,
                    name = spec.discussion,
                    left = st.remaining,
                    until = st.until_hhmm
                ),
                None => tr!(spec.lang, watch_discussion::STRIP, name = spec.discussion),
            };
            host.stage
                .set_work_with_actions(Some(label), None, Some(stop_btn), Some(edit_btn));
        }
    }
}

#[async_trait]
impl WatchSink for AppWatchSink {
    async fn on_started(&self, spec: &WatchSpec, auto: Option<&AutoStatus>) {
        self.show_strip(spec, auto);
        // The next turn's app state says what the app does now (the site's
        // id and the mode, never the discussion's name).
        crate::assistant::record_state_change(
            &self.app,
            cs_server::StateChange::watch_started(&spec.site, auto.is_some())
                .titled(Some(&spec.discussion)),
        );
    }

    async fn on_incoming(&self, draft: IncomingDraft, stop: &CancellationToken) {
        let Some(host) = self.app.try_state::<crate::stage::StageHost>() else {
            return;
        };
        let wf = host.workflows.clone();
        let since = Instant::now();
        while wf.busy() {
            if stop.is_cancelled() {
                return;
            }
            if since.elapsed() >= WAIT_STAGE_FREE {
                // Not lost: the waiting list offers it until the user
                // shows or dismisses it (a later message replaces it).
                log::info!("watch_discussion: incoming draft set aside (stage busy)");
                let lang = self.lang;
                let title = tr!(
                    lang,
                    watch_discussion::reply::TITLE,
                    name = draft.discussion
                );
                let toast = tr!(
                    lang,
                    watch_discussion::paused::SET_ASIDE,
                    name = draft.discussion
                );
                let preview = cs_server::discussion_watch::short_preview(&draft.received);
                let key = format!("{}|{}", draft.site, draft.discussion);
                host.stage
                    .add_pending_draft(&key, title, preview, draft.into_args());
                host.stage.toast(Tone::Neutral, &toast, Some(6000));
                return;
            }
            tokio::select! {
                biased;
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
        if stop.is_cancelled() {
            return;
        }
        match wf
            .start(reply_draft::NAME, &draft.into_args(), Origin::Click)
            .await
        {
            Ok(_) => log::info!("watch_discussion: reply_draft shown"),
            Err(e) => log::warn!("watch_discussion: reply_draft not shown: {}", e.message),
        }
    }

    fn suspended(&self) -> bool {
        self.app
            .try_state::<crate::stage::StageHost>()
            .is_some_and(|h| h.workflows.exclusive_audio())
    }

    fn live_update(&self) -> Option<WatchUpdate> {
        let s = lock(&self.live_spec);
        Some(WatchUpdate {
            voice_id: s.voice_id.clone(),
            voice_name: s.voice_name.clone(),
            context: s.context.clone(),
        })
    }

    async fn on_suspended(&self, spec: &WatchSpec, _auto: Option<&AutoStatus>) {
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            let label = tr!(
                spec.lang,
                watch_discussion::paused::STRIP,
                name = spec.discussion
            );
            let stop_btn = tr!(spec.lang, watch_discussion::auto::STOP_BUTTON);
            let edit_btn = tr!(spec.lang, watch_discussion::edit::BUTTON);
            host.stage
                .set_work_with_actions(Some(label), None, Some(stop_btn), Some(edit_btn));
        }
    }

    async fn on_resumed(&self, spec: &WatchSpec, auto: Option<&AutoStatus>, arrived: usize) {
        self.show_strip(spec, auto);
        if arrived == 0 {
            return;
        }
        let line = tr!(
            spec.lang,
            watch_discussion::paused::RESUMED,
            name = spec.discussion,
            n = arrived
        );
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            host.stage.toast(Tone::Neutral, &line, Some(6000));
        }
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            crate::assistant::say_alone(&app, &line).await;
        });
    }

    async fn on_phase(&self, spec: &WatchSpec, auto: Option<&AutoStatus>, phase: WatchPhase) {
        if phase == WatchPhase::Idle {
            self.show_strip(spec, auto);
            return;
        }
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            let label = match phase {
                WatchPhase::Transcribing => tr!(
                    spec.lang,
                    watch_discussion::phase::TRANSCRIBING,
                    name = spec.discussion
                ),
                WatchPhase::Drafting => tr!(
                    spec.lang,
                    watch_discussion::phase::DRAFTING,
                    name = spec.discussion
                ),
                WatchPhase::Waiting => tr!(
                    spec.lang,
                    watch_discussion::phase::WAITING,
                    name = spec.discussion
                ),
                WatchPhase::Generating => tr!(
                    spec.lang,
                    watch_discussion::phase::GENERATING,
                    name = spec.discussion
                ),
                WatchPhase::Sending => tr!(
                    spec.lang,
                    watch_discussion::phase::SENDING,
                    name = spec.discussion
                ),
                WatchPhase::Idle => return,
            };
            let stop_btn = tr!(spec.lang, watch_discussion::auto::STOP_BUTTON);
            let edit_btn = tr!(spec.lang, watch_discussion::edit::BUTTON);
            host.stage
                .set_work_with_actions(Some(label), None, Some(stop_btn), Some(edit_btn));
        }
    }

    async fn on_auto_replied(&self, spec: &WatchSpec, preview: &str, status: &AutoStatus) {
        self.show_strip(spec, Some(status));
        crate::assistant::record_state_change(
            &self.app,
            cs_server::StateChange::auto_reply_sent(&spec.site).titled(Some(&spec.discussion)),
        );
        let line = tr!(
            spec.lang,
            watch_discussion::auto::REPLIED,
            name = spec.discussion,
            preview = preview
        );
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            host.stage.toast(Tone::Neutral, &line, Some(6000));
        }
        // Only speak the confirmation aloud when the assistant voice uses the
        // same TTS model as the reply voice: switching models after every
        // automatic reply would evict the reply model (e.g. OmniVoice) and add
        // a 15–20 s cold reload on every incoming message.
        let same_model = {
            let state = self.app.state::<AppState>();
            let assistant_vid = crate::voice_deletion::assistant_voice(&self.app).await;
            let voices = state.engine.list_voices().await;
            let reply_m = voices
                .iter()
                .find(|v| v.id == spec.voice_id)
                .map(|v| &v.model);
            let asst_m = assistant_vid
                .as_deref()
                .and_then(|id| voices.iter().find(|v| v.id == id))
                .map(|v| &v.model);
            match (reply_m, asst_m) {
                (Some(r), Some(a)) => r == a,
                _ => true,
            }
        };
        if same_model {
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move {
                crate::assistant::say_alone(&app, &line).await;
            });
        } else {
            log::info!(
                "watch_discussion: spoken auto-reply notice skipped (different TTS model; toast shown)"
            );
        }
    }

    async fn on_stopped(&self, spec: &WatchSpec, auto: bool, reason: StopReason) {
        crate::assistant::record_state_change(
            &self.app,
            cs_server::StateChange::watch_stopped(&spec.site, reason.as_str())
                .titled(Some(&spec.discussion)),
        );
        let mut cleared = false;
        if let Some(w) = self.app.try_state::<DiscussionWatch>() {
            let mut g = lock(&w.active);
            if g.as_ref().is_some_and(|a| a.id == self.watch_id) {
                *g = None;
                cleared = true;
            }
        }
        // The tab returns to the user (a no-op when it was let go already).
        crate::page::release_tab(&self.app, self.tab);
        if cleared && let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            host.stage.set_work_with_stop(None, None, None);
        }
        let line = match (auto, reason) {
            (true, StopReason::AutoTimeReached) => {
                Some(tr!(spec.lang, watch_discussion::auto::STOPPED_TIME))
            }
            (true, StopReason::AutoCountReached) => {
                Some(tr!(spec.lang, watch_discussion::auto::STOPPED_COUNT))
            }
            (true, StopReason::NavigatedAway) => {
                Some(tr!(spec.lang, watch_discussion::auto::STOPPED_NAVIGATED))
            }
            (false, StopReason::NavigatedAway) => {
                Some(tr!(spec.lang, watch_discussion::STOPPED_NAVIGATED))
            }
            (_, StopReason::IdleTimeout) => Some(tr!(spec.lang, watch_discussion::STOPPED_IDLE)),
            (_, StopReason::UserStopped | StopReason::PageUnavailable) => None,
            (false, StopReason::AutoTimeReached | StopReason::AutoCountReached) => None,
        };
        if let Some(line) = line {
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move {
                crate::assistant::say_alone(&app, &line).await;
            });
        }
    }
}
