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

//! A discussion near the name as heard ([`super::Discussion::Near`]): no
//! listed discussion matched, one is close (a short name heard as a common word).
//! It is never opened on a guess: the step that asked whose discussion
//! shows it first among the page's rows, its title in the name field, and
//! asks; "yes" (or a click on its row, or the field submitted) opens it,
//! "no" clears the field. One helper for every step that asks a discussion.

use cs_lang::{Lang, tr};

use super::params::{ConfirmField, ConfirmReply};

/// The action "no" alone gives while a guess is asked.
pub const NO: &str = "near-no";

/// The guessed title first among `rows` (once), and the line that asks.
pub fn offer(lang: Lang, title: &str, rows: &mut Vec<String>) -> String {
    rows.retain(|r| r != title);
    rows.insert(0, title.to_string());
    tr!(lang, clone_voice::discussion::NEAR, name = title)
}

/// What an utterance means while a guess is asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// "Yes": the guessed title is the one.
    Take(String),
    /// "No" alone: the guess is dropped, the field cleared.
    Drop,
    /// Another name ("no, Bob", or just "Bob"): tried as said.
    Other(String),
}

/// `said` while `guess` is asked: the confirmation words of every
/// pre-filled field (`params::ConfirmField`). `None`: not an answer to it
/// (a cancel, nothing).
pub fn reply(lang: Lang, said: &str, guess: &str) -> Option<Reply> {
    Some(match ConfirmField::parse_spoken(lang, said, true)? {
        ConfirmReply::Yes => Reply::Take(guess.to_string()),
        ConfirmReply::No(None) => Reply::Drop,
        ConfirmReply::No(Some(v)) | ConfirmReply::Value(v) => Reply::Other(v),
    })
}

/// The `Input` a reply gives on a step whose name field takes text.
pub fn input(r: Reply) -> super::Input {
    match r {
        Reply::Take(t) | Reply::Other(t) => super::Input::Text(t),
        Reply::Drop => super::Input::Action(NO.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yes_takes_the_guess_no_drops_it_and_a_name_is_tried() {
        let fr = Lang::French;
        let en = Lang::English;
        assert_eq!(reply(fr, "oui", "Ana"), Some(Reply::Take("Ana".into())));
        assert_eq!(reply(en, "yes", "Ana"), Some(Reply::Take("Ana".into())));
        assert_eq!(reply(fr, "non", "Ana"), Some(Reply::Drop));
        assert_eq!(
            reply(en, "no, Bob", "Ana"),
            Some(Reply::Other("Bob".into()))
        );
        assert_eq!(reply(fr, "Bob", "Ana"), Some(Reply::Other("Bob".into())));
        let mut rows = vec!["Bob".to_string(), "Ana".to_string()];
        let line = offer(en, "Ana", &mut rows);
        assert_eq!(rows, ["Ana", "Bob"]);
        assert!(line.contains("Ana"));
    }
}
