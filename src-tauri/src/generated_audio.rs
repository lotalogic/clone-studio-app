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

//! The Generate list for `cs_server::workflows::generated_audio`: the same
//! store, export (with the native save dialog) and deletion as the
//! Generate screen.

use async_trait::async_trait;
use cs_server::workflows::generated_audio::{GenItem, GeneratedHost};
use cs_server::{ApiError, ApiResult};
use tauri::{AppHandle, Manager};

use crate::commands::{self, blocking};
use crate::state::AppState;

pub struct AppGenerated {
    pub app: AppHandle,
}

#[async_trait]
impl GeneratedHost for AppGenerated {
    async fn list(&self) -> Vec<GenItem> {
        let store = self.app.state::<AppState>().generated.clone();
        let list = blocking(move || store.list())
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        list.into_iter()
            .map(|c| GenItem {
                id: c.id,
                voice_id: c.voice_id,
                voice_name: c.voice_name,
                text: c.text,
                secs: f64::from(c.duration_secs),
                at_ms: c.created_at,
                gen_secs: c.generation_secs,
            })
            .collect()
    }

    async fn export(&self, id: &str) -> ApiResult<bool> {
        use tauri_plugin_dialog::DialogExt;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.app
            .dialog()
            .file()
            .add_filter("WAV", &["wav"])
            .set_file_name(format!("{id}.wav"))
            .save_file(move |f| {
                let _ = tx.send(f.and_then(|f| f.into_path().ok()));
            });
        let Some(path) = rx.await.unwrap_or(None) else {
            return Ok(false);
        };
        commands::export_generated(
            self.app.state(),
            id.to_string(),
            path.to_string_lossy().into_owned(),
        )
        .await
        .map_err(|e| ApiError::failed(e.to_string()))?;
        Ok(true)
    }

    async fn delete(&self, id: &str) -> ApiResult<()> {
        commands::delete_generated(self.app.state(), id.to_string())
            .await
            .map_err(|e| ApiError::failed(e.to_string()))
    }
}
