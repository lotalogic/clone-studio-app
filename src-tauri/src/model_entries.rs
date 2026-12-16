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

//! Catalogue entries the assistant proposed (`propose_model_entry`): the
//! tool files the resolved entry here; the user accepts or refuses it on the
//! stage's trusted card or in the window's dialog. Accepting saves it under
//! the user catalogue and joins it to the running engine
//! (`Engine::add_catalogue_entry`), then the normal install request is
//! offered. Refusing writes nothing. One proposal waits at a time, ten
//! minutes at most.

use crate::commands::{emit, now_ms};
use crate::error::{Error, Result};
use cs_engine::entry_proposal::{HubResolver, ProposedEntry, RepoResolver};
use cs_server::model_entry::{ModelEntryHost, ProposalLimits};
use cs_server::{ApiError, ApiResult};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

/// `ModelEntryRequest | null` in api.ts, on every change.
pub const EV_MODEL_ENTRY_REQUEST: &str = "model-entry-request://changed";
pub const EXPIRY_MS: u64 = crate::model_requests::EXPIRY_MS;

/// `ModelEntryRequest` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryRequest {
    pub id: String,
    pub entry: ProposedEntry,
    pub created_at: u64,
    pub expires_at: u64,
}

/// The waiting proposal, the user's turn running and the rate of
/// proposals. No Tauri here: tested on its own.
#[derive(Default)]
pub struct ModelEntries {
    pending: Mutex<Option<EntryRequest>>,
    next: std::sync::atomic::AtomicU64,
    turn: Mutex<Option<String>>,
    limits: ProposalLimits,
}

impl ModelEntries {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<EntryRequest>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn current(&self, now: u64) -> Option<EntryRequest> {
        let mut p = self.lock();
        if p.as_ref().is_some_and(|r| now >= r.expires_at) {
            *p = None;
        }
        p.clone()
    }

    pub fn file(&self, entry: ProposedEntry, now: u64) -> ApiResult<EntryRequest> {
        if self.current(now).is_some() {
            return Err(ApiError::busy(cs_lang::mt!(model_requests::ENTRY_WAITING)));
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let r = EntryRequest {
            id: format!("entry-{now:x}-{n}"),
            entry,
            created_at: now,
            expires_at: now + EXPIRY_MS,
        };
        *self.lock() = Some(r.clone());
        Ok(r)
    }

    pub fn take(&self, id: &str, now: u64) -> Option<EntryRequest> {
        let mut p = self.lock();
        match p.as_ref() {
            Some(r) if r.id == id && now < r.expires_at => p.take(),
            _ => None,
        }
    }

    fn set_turn(&self, turn: Option<String>) {
        *self.turn.lock().unwrap_or_else(|e| e.into_inner()) = turn;
    }
}

/// A request of the user starts: the assistant may propose entries while
/// it is answered.
pub fn begin_turn(app: &AppHandle, turn_id: &str) {
    if let Some(e) = app.try_state::<ModelEntries>() {
        e.set_turn(Some(turn_id.to_string()));
    }
}

/// The request was answered: no proposal until the next one.
pub fn end_turn(app: &AppHandle) {
    if let Some(e) = app.try_state::<ModelEntries>() {
        e.set_turn(None);
    }
}

/// The tool's host, over the app. Reads public Hub metadata; files the
/// entry; never saves or downloads it.
pub struct AppModelEntries {
    pub app: AppHandle,
    pub resolver: HubResolver,
}

impl AppModelEntries {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            resolver: HubResolver::default(),
        }
    }
}

#[async_trait::async_trait]
impl ModelEntryHost for AppModelEntries {
    fn turn(&self) -> Option<String> {
        let e = self.app.try_state::<ModelEntries>()?;
        e.inner()
            .turn
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn limits(&self) -> &ProposalLimits {
        &self.app.state::<ModelEntries>().inner().limits
    }

    fn resolver(&self) -> &dyn RepoResolver {
        &self.resolver
    }

    async fn file(&self, entry: ProposedEntry) -> ApiResult<String> {
        let r = self.app.state::<ModelEntries>().file(entry, now_ms())?;
        log::info!(
            "catalogue entry {} proposed by the assistant: waiting for the user",
            r.entry.id
        );
        emit(&self.app, EV_MODEL_ENTRY_REQUEST, Some(r.clone()));
        Ok(r.id)
    }
}

/// `getModelEntryRequest` in api.ts.
#[tauri::command]
pub fn get_model_entry_request(entries: State<'_, ModelEntries>) -> Option<EntryRequest> {
    entries.current(now_ms())
}

/// `answerModelEntryRequest` in api.ts: the user's answer. On `accept`,
/// the entry is saved and joins the catalogue, then its install is offered
/// (the normal request: nothing downloads by itself). Resolves with the
/// new model's id, or `null` when refused.
#[tauri::command]
pub async fn answer_model_entry_request(
    app: AppHandle,
    entries: State<'_, ModelEntries>,
    id: String,
    accept: bool,
) -> Result<Option<String>> {
    let r = entries
        .take(&id, now_ms())
        .ok_or_else(|| Error::InvalidArgument(cs_lang::mt!(model_requests::ENTRY_GONE)))?;
    emit(&app, EV_MODEL_ENTRY_REQUEST, None::<EntryRequest>);
    if !accept {
        log::info!("the user refused the catalogue entry {}", r.entry.id);
        crate::assistant::record_state_change(
            &app,
            cs_server::StateChange::approval_declined("model_entry", Some(&r.entry.name)),
        );
        return Ok(None);
    }
    let engine = app.state::<crate::state::AppState>().engine.clone();
    let model = engine
        .add_catalogue_entry(&r.entry)
        .await
        .map_err(|e| Error::InvalidArgument(e.to_string()))?;
    log::info!(
        "catalogue entry {} accepted by the user: saved and added",
        model.as_str()
    );
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::approval_confirmed(model.as_str(), Some(&r.entry.name)),
    );
    match crate::model_requests::voice_install(&app, model).await {
        Ok(m) => {
            if let Err(e) = crate::model_requests::file_and_show(&app, m) {
                log::info!(
                    "install of {} not offered now: {}",
                    model.as_str(),
                    e.message
                );
            }
        }
        Err(e) => log::warn!("install of {}: {e}", model.as_str()),
    }
    Ok(Some(model.as_str().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> ProposedEntry {
        ProposedEntry {
            id: id.into(),
            name: "Pocket TTS French (community)".into(),
            description: String::new(),
            adapter: "pocket-tts".into(),
            adapter_name: "Pocket TTS".into(),
            sources: Vec::new(),
            code_licence: "MIT".into(),
            weights_licence: "cc-by-4.0".into(),
            claimed_licence: None,
            commercial_use: true,
            download_bytes: 5,
            environment_bytes: 0,
            languages: vec!["fr".into()],
            clones: false,
            preset_count: 1,
            file_count: 1,
            text: "id = \"x\"".into(),
        }
    }

    #[test]
    fn one_proposal_waits_until_answered_or_expired() {
        let e = ModelEntries::default();
        let a = e.file(entry("a"), 1_000).unwrap();
        assert_eq!(
            e.file(entry("b"), 2_000).unwrap_err().code,
            cs_server::ErrorCode::Busy
        );
        assert!(e.take("x", 2_000).is_none());
        assert_eq!(e.take(&a.id, 2_000), Some(a));
        assert!(e.current(2_000).is_none());
        let b = e.file(entry("b"), 3_000).unwrap();
        assert!(e.take(&b.id, 3_000 + EXPIRY_MS).is_none());
        let j = serde_json::to_value(e.file(entry("c"), 3_000 + EXPIRY_MS).unwrap()).unwrap();
        assert_eq!(j["entry"]["id"], "c");
        assert_eq!(j["entry"]["adapterName"], "Pocket TTS");
        // The entry's text is never sent to the window.
        assert!(j["entry"].get("text").is_none());
    }
}
