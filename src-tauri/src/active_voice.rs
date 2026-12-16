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

//! Active cloned voice selected by the user for voice messages and actions
//! ("je veux utiliser la voix de John"). Kept in memory for the session; does
//! not change the assistant's own speaking voice.

use cs_agent::voice_commands::ActiveVoiceCommand;
use cs_engine::{ReferenceSource, VoiceMeta};
use cs_lang::Lang;
use cs_server::voice_names::{self, NameMatch};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Manager, State};

use crate::commands::emit;
use crate::error::Result;
use crate::state::AppState;

/// Event emitted to the window whenever the active cloned voice changes.
pub const EV_ACTIVE_VOICE: &str = "assistant://active-voice";

/// `ActiveVoice` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveVoiceDto {
    pub id: String,
    pub name: String,
}

/// Session-scoped active cloned voice store, held in [`AppState`].
#[derive(Default)]
pub struct ActiveVoiceStore(Mutex<Option<ActiveVoiceDto>>);

impl ActiveVoiceStore {
    pub fn get(&self) -> Option<ActiveVoiceDto> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, next: Option<ActiveVoiceDto>) -> bool {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *g == next {
            return false;
        }
        *g = next;
        true
    }

    pub fn clear_if(&self, id: &str) -> bool {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_some_and(|v| v.id == id) {
            *g = None;
            return true;
        }
        false
    }

    pub fn rename_if(&self, id: &str, name: String) -> Option<ActiveVoiceDto> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = g.as_mut().filter(|v| v.id == id) {
            v.name = name;
            return Some(v.clone());
        }
        None
    }
}

/// Whether `voice` is a cloned voice (recorded, imported from a video, or
/// imported from a file / voice note), as opposed to a ready-made voice
/// shipped with the app or a model preset/designed voice.
pub fn is_cloned_voice(voice: &VoiceMeta) -> bool {
    !matches!(
        voice.source,
        Some(
            ReferenceSource::Default(_) | ReferenceSource::Preset(_) | ReferenceSource::Designed(_)
        )
    )
}

/// Finds the cloned voice named `target` among `voices` (exact normalised name
/// first, then loose speech-to-text match). If several models exist for the
/// same name and none was named, picks the most recently cloned one.
pub fn find_cloned_voice<'a>(
    lang: Lang,
    voices: &'a [VoiceMeta],
    target: &str,
) -> Option<&'a VoiceMeta> {
    let cloned: Vec<&VoiceMeta> = voices.iter().filter(|v| is_cloned_voice(v)).collect();
    if cloned.is_empty() {
        return None;
    }
    let latest_overall = cloned
        .iter()
        .copied()
        .max_by_key(|v| v.created_unix)
        .map(|v| v.id.as_str());
    match voice_names::resolve(
        lang,
        &cloned,
        |v| v.name.as_str(),
        |v| v.model,
        target,
        target,
        |v| latest_overall == Some(v.id.as_str()),
    ) {
        NameMatch::One(v) => Some(*v),
        NameMatch::Models(vs) => vs.into_iter().copied().max_by_key(|v| v.created_unix),
        NameMatch::None => None,
    }
}

fn broadcast(app: &AppHandle, current: Option<ActiveVoiceDto>) {
    emit(app, EV_ACTIVE_VOICE, current.clone());
    crate::stage::set_active_voice(app, current.map(|v| v.name));
}

/// Applies a spoken or interpreted active-voice command and returns the
/// localised reply to speak aloud (with the assistant's own normal voice).
pub async fn apply_command(app: &AppHandle, cmd: ActiveVoiceCommand, lang: Lang) -> String {
    let state = app.state::<AppState>();
    match cmd {
        ActiveVoiceCommand::Use(target) => {
            let voices = state.engine.list_voices().await;
            match find_cloned_voice(lang, &voices, &target) {
                Some(voice) => {
                    let dto = ActiveVoiceDto {
                        id: voice.id.clone(),
                        name: voice.name.clone(),
                    };
                    state.active_voice.set(Some(dto.clone()));
                    broadcast(app, Some(dto));
                    log::info!("active voice: selected {}", voice.id);
                    cs_lang::tr!(lang, voice_commands::ACTIVE_VOICE_USING, name = voice.name)
                }
                None => {
                    log::info!("active voice: no cloned voice matched");
                    cs_lang::tr!(lang, voice_commands::ACTIVE_VOICE_NOT_FOUND, name = target)
                }
            }
        }
        ActiveVoiceCommand::Clear => {
            state.active_voice.set(None);
            broadcast(app, None);
            log::info!("active voice: cleared");
            cs_lang::tr!(lang, voice_commands::ACTIVE_VOICE_CLEARED)
        }
    }
}

/// Clears the active voice when dismissed from the stage banner.
pub fn clear_from_stage(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.active_voice.set(None) {
        log::info!("active voice: cleared from stage");
        broadcast(app, None);
    }
}

/// Clears the active voice if the voice just deleted was the active one.
pub fn on_voice_deleted(app: &AppHandle, id: &str) {
    let state = app.state::<AppState>();
    if state.active_voice.clear_if(id) {
        log::info!("active voice: cleared because voice {id} was deleted");
        broadcast(app, None);
    }
}

/// Updates the displayed name if the active voice was renamed.
pub fn on_voice_renamed(app: &AppHandle, id: &str, name: &str) {
    let state = app.state::<AppState>();
    if let Some(updated) = state.active_voice.rename_if(id, name.to_string()) {
        broadcast(app, Some(updated));
    }
}

#[tauri::command]
pub async fn get_active_voice(state: State<'_, AppState>) -> Result<Option<ActiveVoiceDto>> {
    Ok(state.active_voice.get())
}

#[tauri::command]
pub async fn clear_active_voice(app: AppHandle, state: State<'_, AppState>) -> Result<()> {
    if state.active_voice.set(None) {
        log::info!("active voice: cleared from window");
        broadcast(&app, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::{DefaultSource, ModelId, PresetSource, RefTextSource};

    fn meta(id: &str, name: &str, created_unix: u64, source: Option<ReferenceSource>) -> VoiceMeta {
        VoiceMeta {
            id: id.into(),
            name: name.into(),
            language: "fr".into(),
            model: ModelId::Zonos3Mini,
            ref_text: String::new(),
            ref_text_source: RefTextSource::Script,
            created_unix,
            engine: "test".into(),
            source,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            clone_secs: None,
            original_dropped: false,
            original: None,
        }
    }

    #[test]
    fn finds_only_cloned_voices_and_prefers_latest() {
        let default_v = meta(
            "v-def",
            "John",
            100,
            Some(ReferenceSource::Default(DefaultSource {
                id: "default-fr-m".into(),
                language: "fr".into(),
                gender: "male".into(),
                licence: "CC0".into(),
                licence_url: String::new(),
                attribution: String::new(),
                url: String::new(),
            })),
        );
        let preset_v = meta(
            "v-pre",
            "John",
            200,
            Some(ReferenceSource::Preset(PresetSource {
                model: "kokoro".into(),
                preset: "ff_siwis".into(),
                preset_name: "John".into(),
            })),
        );
        // Only ready-made voices named John: never matched as a cloned voice.
        assert!(
            find_cloned_voice(Lang::French, &[default_v.clone(), preset_v.clone()], "John")
                .is_none()
        );

        let cloned_old = meta("v-john-1", "John", 300, None);
        let mut cloned_new = meta("v-john-2", "John", 400, None);
        cloned_new.model = ModelId::Omnivoice;
        let voices = vec![default_v, preset_v, cloned_old, cloned_new];
        let found = find_cloned_voice(Lang::French, &voices, "John").expect("found cloned John");
        assert_eq!(found.id, "v-john-2");
        // Missing voice returns None.
        assert!(find_cloned_voice(Lang::French, &voices, "Marie").is_none());
    }

    #[test]
    fn numbered_cloned_voices_pick_requested_number_including_spoken_words() {
        let bw1 = meta("v-bw-1", "Bruce Willis", 100, None);
        let bw2 = meta("v-bw-2", "Bruce Willis 2", 200, None);
        let bw3 = meta("v-bw-3", "Bruce Willis 3", 300, None);
        let voices = vec![bw1, bw2, bw3];

        assert_eq!(
            find_cloned_voice(Lang::French, &voices, "Bruce Willis 3").map(|v| v.id.as_str()),
            Some("v-bw-3")
        );
        assert_eq!(
            find_cloned_voice(Lang::French, &voices, "Bruce Willis trois").map(|v| v.id.as_str()),
            Some("v-bw-3")
        );
        assert_eq!(
            find_cloned_voice(Lang::French, &voices, "Bruce Willis deux").map(|v| v.id.as_str()),
            Some("v-bw-2")
        );
        assert_eq!(
            find_cloned_voice(Lang::French, &voices, "Bruce Willis").map(|v| v.id.as_str()),
            Some("v-bw-1")
        );
        assert!(find_cloned_voice(Lang::French, &voices, "Bruce Willis 4").is_none());
    }
}
