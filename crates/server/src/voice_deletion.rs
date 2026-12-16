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

//! Deleting voices at the assistant's request. Like cloning, the assistant
//! can only *ask*: [`VoiceDeletionHost::file`] queues a request that the
//! user confirms or refuses in the app, and nothing in this crate deletes a
//! voice (the [`crate::Studio`] trait has no way to). The host also names
//! the voice that is never deleted: the assistant's own.
//!
//! Only the in-app assistant gets this (`Tools::with_voice_deletion`); the
//! MCP server for outside agents is built without it, so the tool is
//! neither listed nor dispatched there.

use crate::studio::ApiResult;
use async_trait::async_trait;

/// A voice in a deletion request, with its name as the user knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceToDelete {
    pub id: String,
    pub name: String,
}

#[async_trait]
pub trait VoiceDeletionHost: Send + Sync + 'static {
    /// The voice the assistant speaks with now: it is never deleted, and a
    /// request that names it is filed without it.
    async fn protected_voice(&self) -> Option<String>;

    /// Queues a request for the user to confirm in the app; returns its id
    /// at once. Deletes nothing. `voices` is never empty and never holds
    /// the protected voice. `busy` while another request waits.
    async fn file(&self, voices: Vec<VoiceToDelete>) -> ApiResult<String>;
}

/// A [`VoiceDeletionHost`] that remembers the requests filed and deletes
/// nothing: for tests and the `serve` example.
#[derive(Default)]
pub struct RecordedDeletions {
    /// The voice to protect.
    pub protected: std::sync::Mutex<Option<String>>,
    pub filed: std::sync::Mutex<Vec<Vec<VoiceToDelete>>>,
}

#[async_trait]
impl VoiceDeletionHost for RecordedDeletions {
    async fn protected_voice(&self) -> Option<String> {
        self.protected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn file(&self, voices: Vec<VoiceToDelete>) -> ApiResult<String> {
        let mut filed = self.filed.lock().unwrap_or_else(|e| e.into_inner());
        filed.push(voices);
        Ok(format!("del-{}", filed.len()))
    }
}
