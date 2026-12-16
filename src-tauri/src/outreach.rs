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

//! Desktop host wiring for `outreach` (`cs_server::outreach` and
//! `cs_server::workflows::outreach`):
//! - Reuses `watch_discussion::draft_without_tools` for one-time tool-less
//!   template drafting from the goal (contact data never reaches a model).
//! - Sends single text messages after a trusted box-ticked confirm click
//!   (`send_text_on_page`), verifying the host URL and open conversation
//!   header before typing and submitting.
//! - Manages the single active background batch outreach task (`OutreachBatch`,
//!   in memory only — never persisted as a resume point), updating the stage
//!   `work` strip with a Stop button and stopping cleanly on stop / cancel
//!   everything / Stop click / page close / app close.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cs_lang::{mt, tr};
use cs_server::discussion_watch::{same_discussion, same_host};
use cs_server::outreach::{
    BatchGrant, BatchOutcome, BatchProgress, BatchSendError, BatchSender, BatchSink, BatchSpec,
    BatchStopReason, Contact, OutreachForm, OutreachHost, TemplateRequest, build_template_prompt,
    run_batch,
};
use cs_server::page_steps::Opened;
use cs_server::page_tabs::TabTask;
use cs_server::stage::Consent;
use cs_server::workflows::voice_message::{Form, VoiceMessageHost as _};
use cs_server::{ApiError, ApiResult};
use serde_json::json;
use tauri::{AppHandle, Manager};
use tokio_util::sync::CancellationToken;

struct ActiveBatch {
    id: u64,
    stop: CancellationToken,
    /// Its hold on a page tab (taken when its site's page opens).
    tab: crate::page::TaskTab,
}

/// Managed by Tauri: tracks the currently running outreach batch, if any.
/// Never written to disk and never resumed at launch.
#[derive(Default)]
pub struct OutreachBatch {
    next_id: AtomicU64,
    active: Mutex<Option<ActiveBatch>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a bounded batch outreach campaign is currently running.
pub fn is_active(app: &AppHandle) -> bool {
    app.try_state::<OutreachBatch>()
        .is_some_and(|b| lock(&b.active).is_some())
}

/// Stops the running batch outreach campaign, if any, and clears its strip.
pub fn stop(app: &AppHandle) -> bool {
    let Some(b) = app.try_state::<OutreachBatch>() else {
        return false;
    };
    let Some(prev) = lock(&b.active).take() else {
        return false;
    };
    prev.stop.cancel();
    crate::page::release_tab(app, prev.tab);
    if let Some(stage) = app.try_state::<crate::stage::StageHost>() {
        stage.stage.set_work_with_stop(None, None, None);
    }
    log::info!("outreach batch: stopped by host");
    true
}

/// Stops the batch holding page tab `key` (its tab was closed).
pub fn stop_key(app: &AppHandle, key: u64) -> bool {
    let holds = app
        .try_state::<OutreachBatch>()
        .is_some_and(|b| lock(&b.active).as_ref().is_some_and(|a| a.tab.key() == key));
    holds && stop(app)
}

/// Types and sends one text message into the open discussion on the page
/// shown, after verifying the page host and open conversation header.
async fn send_text_on_page(
    app: &AppHandle,
    site: &str,
    discussion: &str,
    text: &str,
    stop: &CancellationToken,
) -> Result<(), String> {
    if stop.is_cancelled() {
        return Err("cancelled".into());
    }
    let Some(shown_url) = crate::page::shown_url(app) else {
        return Err("page_unavailable".into());
    };
    if !site.is_empty() {
        let expected = format!("https://{site}/");
        if !same_host(&expected, shown_url.as_str()) {
            return Err("navigated_away".into());
        }
    }
    let driver = crate::page::host_driver(app);
    if !discussion.is_empty()
        && let Ok(Some(open)) = cs_server::page_steps::open_title(driver.as_ref()).await
        && !same_discussion(discussion, &open)
    {
        return Err("header_mismatch".into());
    }
    let comp = driver
        .run(json!({"action": "composer", "clear": true}))
        .await
        .map_err(|_| "no_composer".to_string())?;
    let Some(box_id) = comp.field else {
        return Err("no_composer".into());
    };
    let _ = driver.run(json!({"action": "mark"})).await;
    let typed = driver
        .type_into(&box_id, text)
        .await
        .map_err(|_| "type_failed".to_string())?;
    if !typed {
        return Err("not_typed".into());
    }
    if stop.is_cancelled() {
        return Err("cancelled".into());
    }
    // Press an explicit send button if one appeared; otherwise submit via Enter.
    let found = driver
        .run(json!({
            "action": "find_new",
            "pattern": crate::voice_message::SEND_WORDS.as_str(),
        }))
        .await
        .ok();
    if let Some(r) = found
        && r.elements.len() == 1
    {
        let _ = driver
            .run(json!({"action": "click", "target": r.elements[0].id}))
            .await;
    } else {
        let _ = driver.run(json!({"action": "submit_composer"})).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    Ok(())
}

/// Workflow host implementation for `outreach`.
pub struct AppOutreachHost {
    pub app: AppHandle,
}

#[async_trait]
impl OutreachHost for AppOutreachHost {
    async fn draft_template(
        &self,
        req: &TemplateRequest,
        stop: &CancellationToken,
    ) -> Result<String, String> {
        let (system, user) = build_template_prompt(req);
        crate::watch_discussion::draft_without_tools(&self.app, system, user, stop).await
    }

    async fn send_text(
        &self,
        site: &str,
        discussion: &str,
        text: &str,
        _consent: &Consent,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        send_text_on_page(&self.app, site, discussion, text, stop).await
    }

    async fn start_batch(&self, spec: BatchSpec, grant: BatchGrant) -> ApiResult<()> {
        let Some(batch) = self.app.try_state::<OutreachBatch>() else {
            return Err(ApiError::unavailable(mt!(outreach::NO_OUTREACH_HOST)));
        };
        let id = batch.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let stop = CancellationToken::new();
        let old = lock(&batch.active).take();
        if let Some(old) = old {
            old.stop.cancel();
            crate::page::release_tab(&self.app, old.tab);
        }
        // The site's tab when one is open and free; else the batch opens
        // its own when it first needs the site (never the tab shown in its
        // place: the user keeps that one).
        let tab = crate::page::claim_tab(&self.app, TabTask::Outreach, &spec.site)
            .unwrap_or_else(|_| crate::page::task_key(&self.app, TabTask::Outreach));
        let prev = lock(&batch.active).replace(ActiveBatch {
            id,
            stop: stop.clone(),
            tab,
        });
        if let Some(old) = prev {
            old.stop.cancel();
        }
        let app = self.app.clone();
        tauri::async_runtime::spawn(async move {
            let sender = AppBatchSender { app: app.clone() };
            let sink = AppBatchSink {
                app: app.clone(),
                batch_id: id,
                tab,
            };
            crate::page::in_tab(tab, run_batch(spec, grant, &sender, &sink, stop)).await;
        });
        Ok(())
    }

    async fn stop_batch(&self) {
        stop(&self.app);
    }

    async fn is_batch_running(&self) -> bool {
        is_active(&self.app)
    }
}

struct AppBatchSender {
    app: AppHandle,
}

impl AppBatchSender {
    async fn ensure_site(
        &self,
        site: &str,
        stop: &CancellationToken,
    ) -> Result<(), BatchSendError> {
        if site.is_empty() {
            return if crate::page::shown_url(&self.app).is_some() {
                Ok(())
            } else {
                Err(BatchSendError::PageUnavailable)
            };
        }
        let expected = format!("https://{site}/");
        let already =
            crate::page::shown_url(&self.app).is_some_and(|u| same_host(&expected, u.as_str()));
        if !already {
            let open_url = cs_server::messaging_sites::open_url(site);
            crate::page::open_kept(&self.app, &open_url)
                .await
                .map_err(|_| BatchSendError::PageUnavailable)?;
        }
        let driver = crate::page::host_driver(&self.app);
        for _ in 0..30 {
            if stop.is_cancelled() {
                return Err(BatchSendError::ContactFailed("cancelled".into()));
            }
            if cs_server::page_steps::prepare(driver.as_ref())
                .await
                .is_ok_and(|r| r.is_ok())
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
        Ok(())
    }
}

#[async_trait]
impl BatchSender for AppBatchSender {
    async fn send_contact(
        &self,
        spec: &BatchSpec,
        contact: &Contact,
        filled_message: &str,
        consent: &Consent,
        stop: &CancellationToken,
    ) -> Result<(), BatchSendError> {
        let site = contact.site.as_deref().unwrap_or(&spec.site);
        self.ensure_site(site, stop).await?;
        if crate::page::shown_url(&self.app).is_none() {
            return Err(BatchSendError::PageUnavailable);
        }
        let driver = crate::page::host_driver(&self.app);
        let mut opened_title: Option<String> = None;
        for query in contact.lookup_queries() {
            if stop.is_cancelled() {
                return Err(BatchSendError::ContactFailed("cancelled".into()));
            }
            match cs_server::page_steps::open_named(driver.as_ref(), &query).await {
                Ok(Opened::Opened) => {
                    opened_title = cs_server::page_steps::open_title(driver.as_ref())
                        .await
                        .ok()
                        .flatten()
                        .or(Some(query));
                    break;
                }
                Ok(Opened::NotFound | Opened::Near(_) | Opened::Several(_) | Opened::Failed(_)) => {
                }
                Ok(Opened::Blocked(_)) => return Err(BatchSendError::PageUnavailable),
                Err(_) => return Err(BatchSendError::PageUnavailable),
            }
        }
        let Some(discussion) = opened_title else {
            return Err(BatchSendError::ContactFailed("not_found".into()));
        };

        match spec.form {
            OutreachForm::Text => {
                send_text_on_page(&self.app, site, &discussion, filled_message, stop)
                    .await
                    .map_err(|e| {
                        if e == "page_unavailable" || e == "navigated_away" {
                            BatchSendError::PageUnavailable
                        } else {
                            BatchSendError::ContactFailed(e)
                        }
                    })
            }
            OutreachForm::Voice => {
                let Some(voice_id) = spec.voice_id.as_deref() else {
                    return Err(BatchSendError::ContactFailed("no_voice".into()));
                };
                let Some(messages) = self
                    .app
                    .try_state::<Arc<crate::voice_message::AppVoiceMessages>>()
                else {
                    return Err(BatchSendError::PageUnavailable);
                };
                let target = messages
                    .target(None, None)
                    .await
                    .map_err(|_| BatchSendError::ContactFailed("no_target".into()))?;
                messages
                    .generate(voice_id, filled_message)
                    .await
                    .map_err(|_| BatchSendError::ContactFailed("generate_failed".into()))?;
                let form = if target.record_pin.is_empty() {
                    Form::File
                } else {
                    Form::Voice
                };
                let res = messages
                    .send(&target, None, form, consent, stop.clone())
                    .await;
                messages.discard().await;
                res.map(|_| ())
                    .map_err(|_| BatchSendError::ContactFailed("send_failed".into()))
            }
        }
    }
}

struct AppBatchSink {
    app: AppHandle,
    batch_id: u64,
    tab: crate::page::TaskTab,
}

#[async_trait]
impl BatchSink for AppBatchSink {
    async fn on_progress(&self, spec: &BatchSpec, progress: &BatchProgress) {
        if let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            let site_label = cs_server::messaging_sites::label(&progress.site);
            let label = tr!(
                spec.lang,
                outreach::batch::STRIP,
                done = progress.done,
                limit = progress.limit,
                site = site_label
            );
            let fraction = if progress.limit > 0 {
                Some(progress.done as f32 / progress.limit as f32)
            } else {
                None
            };
            let stop_btn = tr!(spec.lang, outreach::batch::STOP_BUTTON);
            host.stage
                .set_work_with_stop(Some(label), fraction, Some(stop_btn));
        }
    }

    async fn on_stopped(&self, spec: &BatchSpec, outcome: &BatchOutcome) {
        let mut cleared = false;
        if let Some(b) = self.app.try_state::<OutreachBatch>() {
            let mut g = lock(&b.active);
            if g.as_ref().is_some_and(|a| a.id == self.batch_id) {
                *g = None;
                cleared = true;
            }
        }
        if cleared && let Some(host) = self.app.try_state::<crate::stage::StageHost>() {
            host.stage.set_work_with_stop(None, None, None);
        }
        // The tab returns to the user (a no-op when it was let go already).
        crate::page::release_tab(&self.app, self.tab);
        let line = match outcome.reason {
            BatchStopReason::Completed => Some(tr!(
                spec.lang,
                outreach::batch::FINISHED,
                sent = outcome.sent,
                failed = outcome.failed
            )),
            BatchStopReason::LimitReached => Some(tr!(
                spec.lang,
                outreach::batch::STOPPED_LIMIT,
                sent = outcome.sent,
                failed = outcome.failed
            )),
            BatchStopReason::PageUnavailable => Some(tr!(spec.lang, outreach::batch::STOPPED_PAGE)),
            BatchStopReason::UserStopped => None,
        };
        if let Some(line) = line {
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move {
                crate::assistant::say_alone(&app, &line).await;
            });
        }
    }
}
