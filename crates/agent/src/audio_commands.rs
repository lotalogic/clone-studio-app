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

//! The audio devices asked about or switched by voice, decided in code
//! (fast, and working while the brain is blocked or slow): "quelles sont
//! les entrées et sorties audio", "quel micro utilises-tu", "passe sur les
//! AirPods", "remets la sortie par défaut"... Whole short utterances only;
//! a switch counts only when the rest names a device listed now (the host
//! checks with `cs_server::audio_devices::match_device`), anything else
//! goes to the model, which has the tools.

use cs_server::audio_devices::DeviceKind;

use crate::voice_commands::{NameMatcher, command_core};

/// What was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioCommand {
    /// Both lists, said briefly.
    List,
    /// The device in use for one kind.
    Which(DeviceKind),
    /// The stage's device scene.
    Show,
    /// Switch to the device named by `query` (`kind` when the words said
    /// it: "le micro", "la sortie"; else the host tries outputs, then
    /// inputs).
    Switch {
        kind: Option<DeviceKind>,
        query: String,
    },
}

const MAX_WORDS: usize = 12;

// The phrases are in `files/<code>/audio_commands.toml`, read in the
// language the assistant is called in (`NameMatcher::lang`) and English.
use cs_lang::lex::audio_commands as w;

/// The command `text` is, if any.
pub fn parse(text: &str, name: &NameMatcher) -> Option<AudioCommand> {
    let core = command_core(text, name, MAX_WORDS)?;
    let p = core.as_str();
    let lex = cs_lang::lexicon(name.lang());
    if lex.is(w::LIST, p) {
        return Some(AudioCommand::List);
    }
    if lex.is(w::WHICH_INPUT, p) {
        return Some(AudioCommand::Which(DeviceKind::Input));
    }
    if lex.is(w::WHICH_OUTPUT, p) {
        return Some(AudioCommand::Which(DeviceKind::Output));
    }
    if lex.is(w::SHOW, p) {
        return Some(AudioCommand::Show);
    }
    let mut verbs = lex.forms(w::SWITCH).to_vec();
    verbs.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let rest = verbs.iter().find_map(|v| {
        p.strip_prefix(v.as_str())
            .and_then(|r| r.strip_prefix(' '))
            .filter(|r| !r.trim().is_empty())
    })?;
    let kind = match (
        lex.any_word(w::INPUT_WORDS, rest),
        lex.any_word(w::OUTPUT_WORDS, rest),
    ) {
        (true, false) => Some(DeviceKind::Input),
        (false, true) => Some(DeviceKind::Output),
        _ => None,
    };
    // "Mets le volume à 50" and the like are not about devices: the host
    // switches only when the rest names a listed device.
    Some(AudioCommand::Switch {
        kind,
        query: rest.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use AudioCommand as C;
    use DeviceKind::{Input as I, Output as O};

    #[test]
    fn whole_short_utterances_in_french_and_english() {
        let n = NameMatcher::new("Nova", &[]);
        let p = |t: &str| parse(t, &n);
        assert_eq!(
            p("Quelles sont les entrées et sorties audio ?"),
            Some(C::List)
        );
        assert_eq!(p("Nova, liste les périphériques audio"), Some(C::List));
        assert_eq!(p("List the audio devices, please."), Some(C::List));
        assert_eq!(p("Quel micro utilises-tu ?"), Some(C::Which(I)));
        assert_eq!(p("Which microphone are you using?"), Some(C::Which(I)));
        assert_eq!(p("Sur quelle sortie tu parles ?"), Some(C::Which(O)));
        assert_eq!(p("Montre les périphériques audio"), Some(C::Show));
        let sw = |kind, q: &str| {
            Some(C::Switch {
                kind,
                query: q.into(),
            })
        };
        assert_eq!(p("Passe sur les AirPods."), sw(None, "les airpods"));
        assert_eq!(
            p("Utilise le micro du MacBook"),
            sw(Some(I), "le micro du macbook")
        );
        assert_eq!(
            p("Remets la sortie par défaut"),
            sw(Some(O), "la sortie par defaut")
        );
        assert_eq!(p("Reviens à l'ancien micro"), sw(Some(I), "l ancien micro"));
        assert_eq!(p("Switch to the AirPods"), sw(None, "the airpods"));
        // Not commands: longer sentences, questions about something else.
        assert_eq!(
            p(
                "Est-ce que tu pourrais me dire quel micro serait le mieux pour enregistrer un podcast demain matin ?"
            ),
            None
        );
        assert_eq!(p("Quel temps fait-il ?"), None);
        assert_eq!(p("Utilise"), None);
    }
}
