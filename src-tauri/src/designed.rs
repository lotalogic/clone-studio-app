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

//! Ready-made voices (`cs_engine::design`): the gallery, a card's sample
//! (generated the first time, cached by the engine), and adding it as a
//! voice. The Voices screen and the stage's `clone_voice` workflow use the
//! same functions.

use crate::clips::Source;
use crate::commands::{self, blocking};
use crate::error::Result;
use crate::state::AppState;
use crate::voices::Voice;
use cs_audio::Clip;
use cs_engine::{DesignedPreview, EngineError, GALLERY, GalleryCard};
use serde::Serialize;
use tauri::{AppHandle, Manager};

/// `Gallery` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gallery {
    pub cards: Vec<GalleryCard>,
    /// Languages in which the cards were measured to work; elsewhere the UI
    /// warns that the result may be unstable.
    pub checked_languages: Vec<&'static str>,
}

#[tauri::command]
pub fn list_designed_voices() -> Gallery {
    Gallery {
        cards: GALLERY.to_vec(),
        checked_languages: cs_server::workflows::clone_voice::DESIGN_CHECKED.to_vec(),
    }
}

/// The sample of `card` in `language` (about 10 s to generate the first
/// time, through the engine's residency rule like any OmniVoice request).
pub(crate) async fn preview(
    app: &AppHandle,
    card: &str,
    language: &str,
) -> Result<DesignedPreview> {
    let c = cs_engine::gallery_card(card)
        .ok_or_else(|| EngineError::UnknownDesignCard(card.to_string()))?;
    let state = app.state::<AppState>();
    let progress = commands::voice_progress(app);
    let p = state
        .engine
        .design_voice(c.spec, c.seed, language, &progress)
        .await?;
    log::info!(
        "ready-made voice {card} in {language}: sample {} ({:.1} s)",
        p.id,
        p.duration_secs
    );
    Ok(p)
}

/// Plays preview `id` (an id the engine made; nothing else is found).
pub(crate) async fn play(app: &AppHandle, id: &str) -> Result<u64> {
    let state = app.state::<AppState>();
    let (_, wav) = state
        .engine
        .designed_preview(id)
        .await
        .ok_or_else(|| EngineError::DesignedPreviewNotFound(id.to_string()))?;
    let clip = blocking(move || Clip::load_wav(&wav)).await??;
    commands::play(&state, app, clip, Source::FilePreview).await
}

/// Adds preview `id` as a voice named `name` (no consent: the engine takes
/// only a sample it made, never a recording of someone).
/// `replace`: the voice of that name and model it takes the place of, by
/// the user's choice (`CloneTarget::Overwrite`).
pub(crate) async fn adopt(
    app: &AppHandle,
    id: &str,
    name: &str,
    replace: Option<&str>,
) -> Result<cs_engine::VoiceMeta> {
    let state = app.state::<AppState>();
    let progress = commands::voice_progress(app);
    let meta = state
        .engine
        .adopt_designed_voice_over(id, name, replace, &progress)
        .await?;
    log::info!(
        "voice {} ({}) added from the ready-made sample {id}",
        meta.id,
        meta.language
    );
    commands::preload_in_background(app, Some(meta.id.clone()));
    Ok(meta)
}

#[tauri::command]
pub async fn preview_designed_voice(
    app: AppHandle,
    card: String,
    language: String,
) -> Result<DesignedPreview> {
    preview(&app, &card, &language).await
}

#[tauri::command]
pub async fn play_designed_preview(app: AppHandle, preview_id: String) -> Result<u64> {
    play(&app, &preview_id).await
}

#[tauri::command]
pub async fn add_designed_voice(
    app: AppHandle,
    preview_id: String,
    name: String,
    replace: Option<String>,
) -> Result<Voice> {
    Ok(adopt(&app, &preview_id, &name, replace.as_deref())
        .await?
        .into())
}
