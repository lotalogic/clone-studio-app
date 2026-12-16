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

//! Shown, not read. Once a tool has put content on the stage in a turn, the
//! display is the answer: the rest of the turn's text is kept in the history
//! and shown, and only its first sentence is said, when it is short ("Voilà les
//! modèles disponibles."). Enforced here, like the speak-once rule, with the
//! prompt saying the same.
//!
//! Not muted: what was said before the display (it cannot be unsaid),
//! workflow prompts and `ui_ask` questions (the app's words driving the
//! dialogue), a turn whose request asks to read ("lis-les-moi"), and a turn
//! nobody can see the stage for (the host's `SpeechPlan::display_mutes`).

use std::sync::atomic::{AtomicBool, Ordering};

/// The tools that put content on the stage.
pub const DISPLAY_TOOLS: [&str; 5] = [
    "ui_show",
    "ui_patch",
    "show_sources",
    "show_view",
    cs_server::PASTE_TOOL,
];

/// The one sentence said after a display is at most this long.
pub const ACK_MAX_CHARS: usize = 60;

/// The request asks for the items to be read aloud ("lis-les-moi", "read
/// them to me"), in any language (`display.toml`).
pub fn asks_to_read(user_text: &str) -> bool {
    cs_lang::universal().has(cs_lang::lex::display::READ_IT, user_text)
}

/// The turn's state of the rule.
#[derive(Debug, Default)]
pub struct Shown {
    enabled: bool,
    active: AtomicBool,
    ack_open: AtomicBool,
}

impl Shown {
    /// `enabled`: the stage is seen and the request did not ask to read.
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            active: AtomicBool::new(false),
            ack_open: AtomicBool::new(false),
        }
    }

    /// For a turn: `display_mutes` from the host, `user_text` the request.
    pub fn for_turn(display_mutes: bool, user_text: &str) -> Self {
        Self::new(display_mutes && !asks_to_read(user_text))
    }

    /// Tool `name` finished (`ok`: it succeeded).
    pub fn on_tool(&self, name: &str, ok: bool) {
        if self.enabled && ok && DISPLAY_TOOLS.contains(&name) {
            self.active.store(true, Ordering::SeqCst);
            self.ack_open.store(true, Ordering::SeqCst);
        }
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// What of `chunk`, the next text of the turn to speak (a sentence,
    /// or short ones joined), is said: all of it before a display; after
    /// one, its first sentence when short, once; else nothing.
    pub fn keep(&self, chunk: &str) -> Option<String> {
        if !self.active() {
            return Some(chunk.to_string());
        }
        if !self.ack_open.swap(false, Ordering::SeqCst) {
            return None;
        }
        let first = first_sentence(chunk);
        (!first.is_empty() && first.chars().count() <= ACK_MAX_CHARS).then(|| first.to_string())
    }

    /// What of a whole text is said (a slow voice reads the answer at the
    /// end), by the same rule.
    pub fn filter_text(&self, text: &str) -> Option<String> {
        self.keep(text)
    }
}

/// The text up to its first sentence end (". ", "! ", "? ", "…").
fn first_sentence(text: &str) -> &str {
    let t = text.trim();
    let mut it = t.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if matches!(c, '.' | '!' | '?' | '…') && it.peek().is_none_or(|(_, n)| n.is_whitespace())
        {
            return &t[..i + c.len_utf8()];
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_requests_are_recognised() {
        for t in [
            "Montre mes voix et lis-les-moi",
            "Affiche les modèles, dis-moi lesquels sont installés",
            "Show my voices and read them to me",
            "Lis à voix haute la liste",
        ] {
            assert!(asks_to_read(t), "{t}");
        }
        for t in [
            "Montre mes voix",
            "Affiche les modèles",
            "Show the sources",
            "Qui a lissé le texte ?",
        ] {
            assert!(!asks_to_read(t), "{t}");
        }
    }

    #[test]
    fn after_a_display_only_a_short_first_sentence() {
        let s = Shown::new(true);
        let says = |s: &Shown, t: &str| s.keep(t).is_some();
        assert!(says(&s, "Avant l'affichage, tout est dit."));
        s.on_tool("list_voices", true);
        assert!(says(&s, "Encore dit."));
        s.on_tool("ui_show", false);
        assert!(says(&s, "Un affichage raté ne coupe rien."));
        s.on_tool("ui_show", true);
        assert!(says(&s, "Voilà les modèles disponibles."));
        assert!(!says(&s, "Le premier est OmniVoice."));
        let s = Shown::new(true);
        s.on_tool("show_sources", true);
        assert!(!says(
            &s,
            "Voici les sources que j'ai consultées pour répondre à ta question sur la météo."
        ));
        assert!(!says(&s, "Court."));
        // Off (stage unseen or "lis-les-moi"): everything is said.
        let s = Shown::for_turn(true, "montre mes voix et lis-les-moi");
        s.on_tool("ui_show", true);
        assert!(says(&s, "Tout."));
        assert!(says(&s, "Est lu."));
        let s = Shown::for_turn(false, "montre mes voix");
        s.on_tool("ui_show", true);
        assert!(says(&s, "Tout est lu."));
        // A whole answer.
        let s = Shown::new(true);
        s.on_tool("show_view", true);
        assert_eq!(
            s.filter_text("Voilà. Il y a trois voix : Ana, Léo et Max."),
            Some("Voilà.".into())
        );
        assert_eq!(s.filter_text("Encore ?"), None);
    }
}
