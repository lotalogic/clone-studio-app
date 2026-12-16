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

//! Dictation fields: a step whose text field the user may fill by voice
//! (`Step::dictation`). What is said is written into the field in code,
//! with no model turn; the step is not submitted: the user reads it, then
//! says or clicks Continue. Editing by voice: a further utterance is
//! appended; "clear" (`lex::dictation::clear`) empties it; "replace with
//! ..." (`pat::dictation::replace`) replaces it. A name field
//! (`Step::name_field`) takes each utterance whole instead, without the
//! punctuation speech to text puts around it.

use cs_lang::Lang;

use super::{Expect, Step};

/// The text the step's field shows now (as built).
pub fn value_of(step: &Step) -> String {
    match &step.expects {
        Expect::Text { value, .. } => value.clone(),
        Expect::Form { fields, .. } => fields
            .iter()
            .find(|f| f.kind == "text")
            .and_then(|f| f.value.clone())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// The step with `text` in its field.
pub fn put(step: &mut Step, text: &str) {
    match &mut step.expects {
        Expect::Text { value, .. } => *value = text.to_string(),
        Expect::Form { fields, .. } => {
            if let Some(f) = fields.iter_mut().find(|f| f.kind == "text") {
                f.value = Some(text.to_string());
            }
        }
        _ => {}
    }
}

/// The step with `text` in its text field `key` (as typed on the page).
/// False when the step has no such field.
pub fn put_typed(step: &mut Step, key: &str, text: &str) -> bool {
    match &mut step.expects {
        Expect::Text { value, .. } if key == "text" => {
            *value = text.to_string();
            true
        }
        Expect::Form { fields, .. } => {
            match fields.iter_mut().find(|f| f.id == key && f.kind == "text") {
                Some(f) => {
                    f.value = Some(text.to_string());
                    true
                }
                None => false,
            }
        }
        _ => false,
    }
}

/// The field after `said`: cleared, replaced, or the words appended (a
/// name field, `name`: replaced by the name heard).
pub fn apply(lang: Lang, current: &str, said: &str, name: bool) -> String {
    let lex = cs_lang::lexicon(lang);
    let n = super::voice::normalise(said);
    if lex.is(cs_lang::lex::dictation::CLEAR, &n) {
        return String::new();
    }
    let clean = |t: &str| {
        if name {
            cs_lang::trim_heard(t).to_string()
        } else {
            t.trim().to_string()
        }
    };
    if let Some(c) = lex.pattern(cs_lang::pat::dictation::REPLACE, said)
        && let Some(t) = c.get("text")
    {
        return clean(t);
    }
    if name {
        return clean(said);
    }
    let piece = said.trim();
    if current.trim().is_empty() {
        return piece.to_string();
    }
    let sep = if current.trim_end().ends_with(['.', '!', '?', '…']) {
        " "
    } else {
        ", "
    };
    format!("{}{sep}{piece}", current.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictation_appends_clears_and_replaces() {
        let l = Lang::French;
        let a = apply(l, "", "Salut, je serai en retard.", false);
        assert_eq!(a, "Salut, je serai en retard.");
        let b = apply(l, &a, "Garde-moi une place", false);
        assert_eq!(b, "Salut, je serai en retard. Garde-moi une place");
        assert_eq!(apply(l, &b, "efface tout", false), "");
        assert_eq!(apply(l, &b, "remplace par Bonne nuit", false), "Bonne nuit");
        assert_eq!(apply(Lang::English, "Hi", "clear", false), "");
        assert_eq!(
            apply(Lang::English, "Hi", "replace it with see you", false),
            "see you"
        );
    }

    #[test]
    fn a_name_field_takes_the_name_heard_without_its_punctuation() {
        let l = Lang::French;
        assert_eq!(apply(l, "", "Alice.", true), "Alice");
        assert_eq!(apply(l, "Alice", "Alice Taylor !", true), "Alice Taylor");
        assert_eq!(apply(l, "Alice", "\u{ab} Bob \u{bb}", true), "Bob");
        assert_eq!(apply(l, "Alice", "remplace par Carol.", true), "Carol");
        assert_eq!(apply(l, "Alice", "efface tout", true), "");
        assert_eq!(apply(Lang::English, "", "Alice?", true), "Alice");
    }
}
