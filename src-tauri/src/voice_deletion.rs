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

//! Voice deletions the in-app assistant asks for. Its tool
//! (`request_voice_deletion`, cs-server) only files a request here; the
//! voices are deleted by `answer_voice_deletion_request`, a command only the
//! UI calls, after the user confirmed in the window. The assistant's own
//! voice is never deleted: the tool leaves it out, and the answer checks
//! again (the voice may have changed since the request).
//!
//! One request waits at a time and expires after 10 minutes. The MCP server
//! for outside agents does not have the tool at all (see `local_api`).

use crate::commands::{emit, now_ms};
use crate::error::{Error, Result};
use crate::state::AppState;
use cs_server::{ApiError, ApiResult, VoiceDeletionHost, VoiceToDelete};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

/// `VoiceDeletionRequest | null` in api.ts, on every change.
pub const EV_VOICE_DELETION: &str = "voice-deletion://changed";
/// Voices were deleted: the UI reloads its list.
pub const EV_VOICES_CHANGED: &str = "voices://changed";
/// A request not answered by then is dropped.
pub const EXPIRY_MS: u64 = 10 * 60 * 1000;

/// `NamedVoice` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NamedVoice {
    pub id: String,
    pub name: String,
}

/// `VoiceDeletionRequest` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletionRequest {
    pub id: String,
    pub voices: Vec<NamedVoice>,
    pub created_at: u64,
    pub expires_at: u64,
}

/// `VoiceDeletionOutcome` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeletionOutcome {
    pub deleted: Vec<NamedVoice>,
    /// Left out at the last moment: it had become the assistant's voice.
    pub kept: Vec<NamedVoice>,
    /// Voices that could not be deleted, with why.
    pub failed: Vec<(NamedVoice, String)>,
}

/// The waiting request, if any. No Tauri here: tested on its own.
#[derive(Default)]
pub struct VoiceDeletions {
    pending: Mutex<Option<DeletionRequest>>,
    next: std::sync::atomic::AtomicU64,
}

impl VoiceDeletions {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<DeletionRequest>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The waiting request, dropping it once expired.
    pub fn current(&self, now: u64) -> Option<DeletionRequest> {
        let mut p = self.lock();
        if p.as_ref().is_some_and(|r| now >= r.expires_at) {
            *p = None;
        }
        p.clone()
    }

    /// Files a request; `busy` while another one waits.
    pub fn file(&self, voices: Vec<VoiceToDelete>, now: u64) -> ApiResult<DeletionRequest> {
        if voices.is_empty() {
            return Err(ApiError::invalid(cs_lang::mt!(voice_deletion::NO_VOICE)));
        }
        if self.current(now).is_some() {
            return Err(ApiError::busy(cs_lang::mt!(voice_deletion::BUSY)));
        }
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let r = DeletionRequest {
            id: format!("del-{now:x}-{n}"),
            voices: voices
                .into_iter()
                .map(|v| NamedVoice {
                    id: v.id,
                    name: v.name,
                })
                .collect(),
            created_at: now,
            expires_at: now + EXPIRY_MS,
        };
        *self.lock() = Some(r.clone());
        Ok(r)
    }

    /// Takes request `id` out to answer it; `None` when it is not the one
    /// waiting (answered, expired, replaced).
    pub fn take(&self, id: &str, now: u64) -> Option<DeletionRequest> {
        let mut p = self.lock();
        match p.as_ref() {
            Some(r) if r.id == id && now < r.expires_at => p.take(),
            _ => None,
        }
    }
}

/// The voice the assistant speaks with now (the same rule its turns use).
pub(crate) async fn assistant_voice(app: &AppHandle) -> Option<String> {
    let state = app.state::<AppState>();
    let voices = state.engine.list_voices().await;
    let s = state.settings.lock().await;
    crate::assistant::resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    )
    .map(|v| v.id.clone())
}

/// The tool's host, over the app. Files requests; never deletes.
pub struct AppVoiceDeletion {
    pub app: AppHandle,
}

#[async_trait::async_trait]
impl VoiceDeletionHost for AppVoiceDeletion {
    async fn protected_voice(&self) -> Option<String> {
        assistant_voice(&self.app).await
    }

    async fn file(&self, voices: Vec<VoiceToDelete>) -> ApiResult<String> {
        let d = self.app.state::<VoiceDeletions>();
        let r = d.file(voices, now_ms())?;
        log::info!(
            "assistant asked to delete {} voice(s): waiting for the user",
            r.voices.len()
        );
        emit(&self.app, EV_VOICE_DELETION, Some(r.clone()));
        Ok(r.id)
    }
}

/// `getVoiceDeletionRequest` in api.ts.
#[tauri::command]
pub fn get_voice_deletion_request(deletions: State<'_, VoiceDeletions>) -> Option<DeletionRequest> {
    deletions.current(now_ms())
}

/// `answerVoiceDeletionRequest` in api.ts: the user's answer, from the
/// confirmation in the window. Deletes on `confirm`, leaving out the
/// assistant's voice whatever the request says.
#[tauri::command]
pub async fn answer_voice_deletion_request(
    app: AppHandle,
    deletions: State<'_, VoiceDeletions>,
    id: String,
    confirm: bool,
) -> Result<DeletionOutcome> {
    let request = deletions
        .take(&id, now_ms())
        .ok_or_else(|| Error::InvalidArgument(cs_lang::mt!(voice_deletion::NOT_WAITING)))?;
    emit(&app, EV_VOICE_DELETION, None::<DeletionRequest>);
    let mut out = DeletionOutcome::default();
    if !confirm {
        log::info!(
            "the user refused to delete {} voice(s)",
            request.voices.len()
        );
        crate::assistant::record_state_change(
            &app,
            cs_server::StateChange::approval_declined("voice_deletion", None),
        );
        return Ok(out);
    }
    let protected = assistant_voice(&app).await;
    let state = app.state::<AppState>();
    for v in request.voices {
        if protected.as_deref() == Some(v.id.as_str()) {
            out.kept.push(v);
            continue;
        }
        match state.engine.remove_voice(&v.id).await {
            Ok(()) | Err(cs_engine::EngineError::VoiceNotFound(_)) => {
                crate::commands::forget_voice(&state, &v.id).await;
                crate::active_voice::on_voice_deleted(&app, &v.id);
                out.deleted.push(v)
            }
            Err(e) => out.failed.push((v, e.to_string())),
        }
    }
    log::info!(
        "voices deleted at the assistant's request, confirmed by the user: {} deleted, {} kept, {} failed",
        out.deleted.len(),
        out.kept.len(),
        out.failed.len()
    );
    emit(&app, EV_VOICES_CHANGED, ());
    crate::assistant::record_state_change(
        &app,
        cs_server::StateChange::approval_confirmed("voice_deletion", None),
    );
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(id: &str) -> VoiceToDelete {
        VoiceToDelete {
            id: id.into(),
            name: format!("Voice {id}"),
        }
    }

    #[test]
    fn one_request_waits_until_answered_or_expired() {
        let d = VoiceDeletions::default();
        assert!(d.file(Vec::new(), 0).is_err());
        let r = d.file(vec![v("a"), v("b")], 1_000).unwrap();
        assert_eq!(r.voices.len(), 2);
        assert_eq!(r.expires_at, 1_000 + EXPIRY_MS);
        assert_eq!(d.current(2_000), Some(r.clone()));
        // A second one is refused while the first waits.
        let e = d.file(vec![v("c")], 2_000).unwrap_err();
        assert_eq!(e.code, cs_server::ErrorCode::Busy);
        // Only the waiting id can be answered, once.
        assert!(d.take("other", 2_000).is_none());
        assert_eq!(d.take(&r.id, 2_000), Some(r.clone()));
        assert!(d.take(&r.id, 2_000).is_none());
        assert!(d.current(2_000).is_none());
        // Expired: gone, and a new one may be filed.
        let r2 = d.file(vec![v("c")], 10_000).unwrap();
        assert_ne!(r2.id, r.id);
        assert!(d.take(&r2.id, 10_000 + EXPIRY_MS).is_none());
        assert!(d.current(10_000 + EXPIRY_MS).is_none());
        assert!(d.file(vec![v("d")], 10_000 + EXPIRY_MS).is_ok());
    }

    #[test]
    fn shapes_of_api_ts() {
        let d = VoiceDeletions::default();
        let r = d.file(vec![v("a")], 5).unwrap();
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(
            j["voices"],
            serde_json::json!([{"id": "a", "name": "Voice a"}])
        );
        assert_eq!(j["createdAt"], 5);
        assert!(j["expiresAt"].is_u64());
        let o = DeletionOutcome {
            deleted: vec![NamedVoice {
                id: "a".into(),
                name: "A".into(),
            }],
            kept: Vec::new(),
            failed: vec![(
                NamedVoice {
                    id: "b".into(),
                    name: "B".into(),
                },
                "disk".into(),
            )],
        };
        assert_eq!(
            serde_json::to_value(&o).unwrap(),
            serde_json::json!({"deleted":[{"id":"a","name":"A"}],"kept":[],
                "failed":[[{"id":"b","name":"B"},"disk"]]})
        );
    }
}
