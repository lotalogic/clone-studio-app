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

//! Whole utterances only; percentages are absolute targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Show,
    Ask,
    Set(u8),
    Invalid,
}

// The words are in `files/<code>/volume.toml` and the numbers of each
// language file; the assistant's language and English are read.
use cs_lang::Lang;
use cs_lang::lex::volume as w;

/// The forms of `c`, longest first.
fn longest_first(lex: &cs_lang::Lexicon, c: cs_lang::Concept) -> Vec<String> {
    let mut f = lex.forms(c).to_vec();
    f.sort_by_key(|x| std::cmp::Reverse(x.len()));
    f
}

/// `s` after the phrase `p` and a space (`Some("")` when it is `p`).
fn after<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    if s == p {
        return Some("");
    }
    s.strip_prefix(p).and_then(|r| r.strip_prefix(' '))
}

fn without_percent_unit<'a>(lex: &cs_lang::Lexicon, s: &'a str) -> Option<&'a str> {
    if let Some(r) = s.strip_suffix('%') {
        return Some(r.trim_end());
    }
    longest_first(lex, w::PERCENT)
        .iter()
        .find_map(|suffix| s.strip_suffix(suffix.as_str()).map(str::trim_end))
}

pub fn percentage(lang: Lang, s: &str) -> Option<u8> {
    percentage_in(&cs_lang::lexicon(lang), s)
}

fn percentage_in(lex: &cs_lang::Lexicon, s: &str) -> Option<u8> {
    let s = s.trim();
    let n = without_percent_unit(lex, s).unwrap_or(s);
    if n.bytes().all(|b| b.is_ascii_digit()) {
        return n.parse().ok().filter(|v| *v <= 100);
    }
    lex.number(n)
        .filter(|v| *v <= 100)
        .and_then(|v| u8::try_from(v).ok())
}

pub fn request(lang: Lang, phrase: &str, pending: bool) -> Option<Request> {
    let lex = cs_lang::lexicon(lang);
    let percentage = |t: &str| percentage_in(&lex, t);
    if lex.is(w::SHOW, phrase) {
        return Some(Request::Show);
    }
    // Dictation often renders the infinitive and imperative alike. Parse the
    // request, verb and object separately so either spelling works after a preamble.
    let command = longest_first(&lex, w::PREAMBLES)
        .iter()
        .find_map(|p| after(phrase, p).filter(|r| !r.is_empty()))
        .unwrap_or(phrase);
    if let Some((verb, rest)) = command.split_once(' ')
        && lex.word(w::VERBS, verb)
    {
        for object in longest_first(&lex, w::OBJECTS) {
            if rest == object {
                return Some(Request::Ask);
            }
            if let Some(tail) = after(rest, &object)
                && let Some(target) = lex
                    .forms(w::TO)
                    .iter()
                    .find_map(|t| after(tail, t).filter(|r| !r.is_empty()))
            {
                return Some(percentage(target).map_or(Request::Invalid, Request::Set));
            }
        }
    }
    // Whisper can transcribe “mets” as “mais”. Only interpret this
    // homophone when the object and the absolute level are explicit.
    if let Some(target) = lex
        .forms(w::HOMOPHONES)
        .iter()
        .find_map(|p| after(command, p).filter(|r| !r.is_empty()))
    {
        return Some(percentage(target).map_or(Request::Invalid, Request::Set));
    }
    for prefix in lex.forms(w::SET_PHRASES) {
        if phrase == prefix {
            return Some(Request::Ask);
        }
        if let Some(tail) = after(phrase, prefix)
            && let Some(target) = lex
                .forms(w::SET_TO)
                .iter()
                .find_map(|t| after(tail, t).filter(|r| !r.is_empty()))
        {
            return Some(percentage(target).map_or(Request::Invalid, Request::Set));
        }
    }
    let target = lex
        .forms(w::DIRECT)
        .iter()
        .find_map(|p| after(phrase, p).filter(|r| !r.is_empty()));
    if let Some(n) = target {
        return Some(percentage(n).map_or(Request::Invalid, Request::Set));
    }
    if pending {
        let n = longest_first(&lex, w::FOLLOW_UP)
            .iter()
            .find_map(|p| after(phrase, p).filter(|r| !r.is_empty()))
            .unwrap_or(phrase);
        if let Some(v) = percentage(n) {
            return Some(Request::Set(v));
        }
        if n.starts_with(|c: char| c.is_ascii_digit())
            || lex
                .forms(w::PERCENT)
                .iter()
                .any(|p| n.ends_with(&format!(" {p}")))
        {
            return Some(Request::Invalid);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn french_volume_requests_through_the_voice_entry_point() {
        use crate::voice_commands::{NameMatcher, volume_request};
        let name = NameMatcher::new("Nova", &[]);
        for text in [
            "je voudrais modifie le volume",
            "Je voudrais modifier le volume.",
            "Est-ce que tu peux modifier le volume du son ?",
            "Nova, pourrais-tu ajuster le son, s’il te plaît ?",
        ] {
            assert_eq!(
                volume_request(text, &name, false),
                Some(Request::Ask),
                "{text}"
            );
        }
        assert_eq!(
            volume_request(
                "J’aimerais régler le volume à trente pour cent.",
                &name,
                false
            ),
            Some(Request::Set(30))
        );
        assert_eq!(
            volume_request("Mais le volume a 50 pourcent.", &name, false),
            Some(Request::Set(50))
        );
        assert_eq!(
            volume_request("Mais le à 50 pour cent.", &name, true),
            Some(Request::Set(50))
        );
        assert_eq!(
            crate::voice_commands::volume_request_in_context(
                "Mais le à 5 ans. Non, mais le 50 pourcent.",
                &name,
                false,
                true
            ),
            Some(Request::Set(50))
        );
        assert_ne!(
            volume_request("Mais le à 5 ans.", &name, true),
            Some(Request::Set(5))
        );
        assert_eq!(volume_request("40 %", &name, true), Some(Request::Set(40)));
        for text in [
            "Je ne veux pas modifier le volume",
            "Je voudrais modifier le volume de la vidéo",
        ] {
            assert_eq!(volume_request(text, &name, false), None);
        }
    }

    #[test]
    fn percentage_replies_with_or_without_the_unit() {
        use crate::voice_commands::{NameMatcher, volume_request_in_context};
        let name = NameMatcher::new("Nova", &[]);
        for text in [
            "33%",
            "33 %.",
            "33 %",
            "33 pour cent",
            "33pourcent",
            "33 pour 100",
            "trente-trois pour cent",
        ] {
            for pending in [true, false] {
                assert_eq!(
                    volume_request_in_context(text, &name, pending, true),
                    Some(Request::Set(33)),
                    "{text}"
                );
            }
            assert_eq!(volume_request_in_context(text, &name, false, false), None);
        }
        for text in ["63", "soixante-trois", "Non, j’ai dit 63 %.", "Non, 63."] {
            assert_eq!(
                volume_request_in_context(text, &name, false, true),
                Some(Request::Set(63))
            );
            assert_eq!(volume_request_in_context(text, &name, false, false), None);
        }
        assert_eq!(
            volume_request_in_context("33", &name, true, true),
            Some(Request::Set(33))
        );
        assert_eq!(
            volume_request_in_context("La batterie est à 33 %", &name, false, true),
            None
        );
    }

    #[test]
    fn targets_and_followups() {
        assert_eq!(
            request(Lang::French, "augmente le son", false),
            Some(Request::Ask)
        );
        assert_eq!(
            request(
                Lang::French,
                "augmente le son a quatre vingt onze pour cent",
                false
            ),
            Some(Request::Set(91))
        );
        assert_eq!(
            request(Lang::French, "soixante et onze", true),
            Some(Request::Set(71))
        );
        assert_eq!(request(Lang::French, "40", false), None);
        assert_eq!(request(Lang::French, "40", true), Some(Request::Set(40)));
        assert_eq!(
            request(Lang::French, "101 pour cent", true),
            Some(Request::Invalid)
        );
        assert_eq!(
            request(Lang::French, "baisse le son de la video", false),
            None
        );
    }
}
