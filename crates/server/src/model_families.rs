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

//! The model families, one registry for every place that shows them: the
//! stage's models list (its sections, their icons, the chips that switch
//! family) and the window's Models screen (its rail entries, by
//! [`ModelFamily::window`]). Their order is what speaks, what listens,
//! what thinks, then the helpers. A family's words are `models_list`'s
//! `section_*` texts in the language files; the window's are its own i18n
//! (`nav.models*`), kept in the same order (a test reads the rail).
use cs_engine::facts::Family;
use cs_lang::{Lang, tr};

/// One family as every view shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFamily {
    pub family: Family,
    /// The argument's name (`models_list {family}`, the facts' `family`).
    pub key: &'static str,
    /// The icon (`scene::ICONS`, the window's `Icon`).
    pub icon: &'static str,
    /// The window's Models section (`ModelsSection` in `Rail.tsx`).
    pub window: &'static str,
}

/// Every family, in the order they are shown.
pub const FAMILIES: [ModelFamily; 5] = [
    ModelFamily {
        family: Family::Voice,
        key: "voice",
        icon: "mouth",
        window: "tts",
    },
    ModelFamily {
        family: Family::SpeechToText,
        key: "speech_to_text",
        icon: "ear",
        window: "stt",
    },
    ModelFamily {
        family: Family::Language,
        key: "language",
        icon: "brain",
        window: "brain",
    },
    ModelFamily {
        family: Family::Cleaner,
        key: "cleaner",
        icon: "sparkle",
        window: "cleaning",
    },
    ModelFamily {
        family: Family::VoiceDetector,
        key: "voice_detector",
        icon: "wave",
        window: "voiceDetection",
    },
];

/// The registry's entry of `f`.
pub fn of(f: Family) -> &'static ModelFamily {
    // Every `Family` has its entry (tested): the fallback is never taken.
    FAMILIES
        .iter()
        .find(|m| m.family == f)
        .unwrap_or(&FAMILIES[0])
}

/// Where `f` comes in the order (after every family for none).
pub fn rank(f: Family) -> usize {
    FAMILIES
        .iter()
        .position(|m| m.family == f)
        .unwrap_or(FAMILIES.len())
}

/// A family as an argument names it (its key, or a common alias).
pub fn named(s: &str) -> Option<Family> {
    let s = s.trim();
    if let Some(m) = FAMILIES.iter().find(|m| m.key == s) {
        return Some(m.family);
    }
    Some(match s {
        "tts" | "text_to_speech" => Family::Voice,
        "stt" | "speech-to-text" | "transcription" => Family::SpeechToText,
        "llm" => Family::Language,
        "cleaners" => Family::Cleaner,
        "vad" => Family::VoiceDetector,
        _ => return None,
    })
}

/// The family's name as a section title ("Speech synthesis").
pub fn label(lang: Lang, f: Family) -> String {
    match f {
        Family::Voice => tr!(lang, models_list::SECTION_VOICE),
        Family::SpeechToText => tr!(lang, models_list::SECTION_SPEECH_TO_TEXT),
        Family::Language => tr!(lang, models_list::SECTION_LANGUAGE),
        Family::Cleaner => tr!(lang, models_list::SECTION_CLEANER),
        Family::VoiceDetector => tr!(lang, models_list::SECTION_VOICE_DETECTOR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_has_one_entry_and_its_key_names_it() {
        for f in [
            Family::Voice,
            Family::SpeechToText,
            Family::Language,
            Family::Cleaner,
            Family::VoiceDetector,
        ] {
            assert_eq!(FAMILIES.iter().filter(|m| m.family == f).count(), 1);
            assert_eq!(named(of(f).key), Some(f));
        }
    }

    /// The window's rail lists the same sections in the same order, with
    /// the same icons.
    #[test]
    fn the_window_rail_follows_the_registry() {
        let rail = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/components/Rail.tsx"),
        )
        .expect("Rail.tsx");
        let mut at = 0;
        for m in FAMILIES {
            let entry = format!("{{id: '{}', icon: '{}'", m.window, m.icon);
            let pos = rail[at..]
                .find(&entry)
                .unwrap_or_else(|| panic!("rail entry {entry} in order"));
            at += pos + entry.len();
        }
        assert!(rail.contains(&format!(
            "export type ModelsSection = {};",
            FAMILIES
                .iter()
                .map(|m| format!("'{}'", m.window))
                .collect::<Vec<_>>()
                .join(" | ")
        )));
    }
}
