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
//! The app's side of the pseudonyms (`cs_server::pseudonyms`): the names it
//! knows, learnt where it holds them, and the guard every path to a model
//! goes through, reading the user's level (`assistant.privacy`) at each
//! request.

use std::sync::Arc;

use cs_agent::privacy::NameGuard;
use cs_server::pseudonyms::PrivacyLevel;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// The guard over the session's names. The level is read on each request;
/// while the settings are being saved it reads strict (the safe side).
pub fn guard(app: &AppHandle) -> Option<NameGuard> {
    let names = app.try_state::<AppState>()?.pseudonyms.clone();
    let app = app.clone();
    Some(NameGuard::new(names, move || {
        app.try_state::<AppState>()
            .and_then(|s| s.settings.try_lock().ok().map(|g| g.assistant_privacy))
            .unwrap_or(PrivacyLevel::Strict)
    }))
}

/// `provider` behind the guard (unchanged without app state).
pub fn provider(
    app: &AppHandle,
    provider: Arc<dyn cs_agent::ChatProvider>,
) -> Arc<dyn cs_agent::ChatProvider> {
    match guard(app) {
        Some(g) => g.provider(provider),
        None => provider,
    }
}

/// Learns the names the app holds now: the voices' names and the owner's
/// first name (discussions are learnt as the app acts in them, contacts as
/// a file is read).
pub async fn learn_names(app: &AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let names = state.pseudonyms.clone();
    for v in state.engine.list_voices().await {
        names.person(&v.name);
    }
    let owner = state.settings.lock().await.owner_name.clone();
    if let Some(owner) = owner {
        names.person(&owner);
    }
}
