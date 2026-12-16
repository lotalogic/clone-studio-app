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

//! Spoken edits, read in code (fr/en): "enlève les 2 dernières secondes de
//! la voix 2", "coupe la fin", "enlève la première seconde", "garde de 3 à
//! 9 secondes", "supprime entre 4 et 5,5 secondes", "une demi-seconde",
//! "défais", "rétablis l'original", "modifie la voix 2". Exact numbers: the
//! amount the user said is the amount cut; nothing is guessed. Anything
//! else is not an edit (`None`): it goes on to the step's other rules or to
//! the model.

use cs_engine::edit::EditOp;

/// What an utterance asks of a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EditWords {
    /// A complete edit.
    Op(EditOp),
    /// "Coupe la fin" with no amount: the end after the selection, or a
    /// question.
    CutEnd,
    /// "Coupe le début" with no amount.
    CutStart,
    /// "Enlève tout à partir de 8 secondes": everything after `secs`.
    CutFrom(f64),
    /// The last edit undone ("défais", "annule la dernière modification";
    /// a bare "annule" is the step's cancel, which the editing steps turn
    /// into this).
    Undo,
    /// Every edit dropped ("rétablis l'original").
    Restore,
    /// "Modifie la voix 2": open that voice's editor (a voice is required).
    Focus,
}

/// An edit and the voice it names, if any ("… de la voix 2").
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Said {
    pub what: EditWords,
    pub voice: Option<u32>,
}

use cs_lang::lex::edit_words as c;
use cs_lang::{Lang, Lexicon, tr};

/// The words of an utterance: lower case, no accents or punctuation, a
/// decimal comma or point kept inside its number ("1,5" → "1.5"), a unit
/// glued to its number split off ("2s" → "2 s").
pub fn words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut pre = String::with_capacity(text.len());
    for (i, c) in chars.iter().enumerate() {
        let digit = |j: Option<&char>| j.is_some_and(|c| c.is_ascii_digit());
        if (*c == ',' || *c == '.') && i > 0 && digit(chars.get(i - 1)) && digit(chars.get(i + 1)) {
            // A letter the normaliser keeps inside the token.
            pre.push('d');
        } else {
            pre.push(*c);
        }
    }
    let n = super::voice::normalise(&pre);
    let mut out = Vec::new();
    for w in n.split(' ').filter(|w| !w.is_empty()) {
        let split = w
            .char_indices()
            .find(|(_, c)| c.is_ascii_alphabetic() && *c != 'd')
            .map(|(i, _)| i);
        match split {
            Some(i)
                if i > 0
                    && w.starts_with(|c: char| c.is_ascii_digit())
                    && w[..i].chars().all(|c| c.is_ascii_digit() || c == 'd') =>
            {
                out.push(w[..i].to_string());
                out.push(w[i..].to_string());
            }
            _ => out.push(w.to_string()),
        }
    }
    out
}

fn digits(w: &str) -> Option<f64> {
    if w.is_empty() || !w.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    w.replace('d', ".").parse::<f64>().ok()
}

fn is(lex: &Lexicon, concept: cs_lang::Concept, w: &[String], i: usize) -> bool {
    w.get(i).is_some_and(|x| lex.word(concept, x))
}

/// A number at `w[i]`: digits ("1.5"), words with tens ("vingt cinq",
/// "soixante et onze"), "une demi" / "demi" / "half a" (0.5), "a second"
/// (1). Returns it and the words it took.
fn number_at(lex: &Lexicon, w: &[String], i: usize) -> Option<(f64, usize)> {
    let toks: Vec<&str> = w.iter().map(String::as_str).collect();
    let first = *toks.get(i)?;
    if let Some(v) = digits(first) {
        return Some((v, 1));
    }
    // "une demi", "a half".
    let one = lex
        .number_at(&toks, i)
        .is_some_and(|(v, n)| v == 1 && n == 1)
        || is(lex, c::ARTICLE, w, i);
    if one && let Some(h) = lex.half_at(&toks, i + 1) {
        return Some((0.5, 1 + h));
    }
    if let Some(h) = lex.half_at(&toks, i) {
        // "half a second".
        let a = usize::from(is(lex, c::ARTICLE, w, i + h));
        return Some((0.5, h + a));
    }
    if is(lex, c::ARTICLE, w, i) && unit_at(lex, w, i + 1).is_some() {
        return Some((1.0, 1));
    }
    lex.number_at(&toks, i).map(|(v, n)| (v as f64, n))
}

/// "et demie", "and a half" at `w[i]`: the words it takes.
fn half_at(lex: &Lexicon, w: &[String], i: usize) -> usize {
    let toks: Vec<&str> = w.iter().map(String::as_str).collect();
    if !toks.get(i).is_some_and(|x| lex.is_and(x)) {
        return 0;
    }
    let a = usize::from(is(lex, c::ARTICLE, w, i + 1));
    lex.half_at(&toks, i + 1 + a).map_or(0, |h| 1 + a + h)
}

fn unit_at(lex: &Lexicon, w: &[String], i: usize) -> Option<f64> {
    use cs_lang::lex::edit_words::units as u;
    let x = w.get(i)?;
    [
        (u::SECONDS, 1.0),
        (u::MILLISECONDS, 0.001),
        (u::MINUTES, 60.0),
    ]
    .iter()
    .find(|(k, _)| lex.word(*k, x))
    .map(|(_, m)| *m)
}

/// An amount at `w[i]`: a number, "and a half", a unit, "et demie" —
/// "deux secondes et demie", "one and a half seconds", "500 ms". Returns
/// the seconds (unit: seconds when none is said), the words taken, and
/// whether a unit was said.
fn amount_at(lex: &Lexicon, w: &[String], i: usize) -> Option<(f64, usize, bool)> {
    let (mut v, mut k) = number_at(lex, w, i)?;
    k += i;
    let h = half_at(lex, w, k);
    if h > 0 {
        v += 0.5;
        k += h;
    }
    let mut unit = false;
    if let Some(m) = unit_at(lex, w, k) {
        v *= m;
        k += 1;
        unit = true;
        let h = half_at(lex, w, k);
        if h > 0 {
            v += 0.5 * m;
            k += h;
        }
    }
    Some((v, k - i, unit))
}

/// "voix 2", "voix numéro deux", "la deuxième voix", "voice two": the voice
/// named, its words removed.
fn take_voice(lex: &Lexicon, w: &mut Vec<String>) -> Option<u32> {
    for i in 0..w.len() {
        if !is(lex, c::VOICE, w, i) {
            continue;
        }
        let mut k = i + 1;
        if is(lex, c::NUMBER, w, k) {
            k += 1;
        }
        if let Some((n, used)) = number_at(lex, w, k)
            && n >= 1.0
            && n.fract() == 0.0
            && n <= 99.0
        {
            w.drain(i..k + used);
            return Some(n as u32);
        }
        if i > 0
            && let Some(n) = lex.ordinal(&w[i - 1])
        {
            w.drain(i - 1..=i);
            return Some(n as u32);
        }
    }
    None
}

/// "de A à B", "entre A et B", "from A to B", "between A and B" in `w`.
fn range_in(lex: &Lexicon, w: &[String]) -> Option<(f64, f64)> {
    for i in 0..w.len() {
        if !is(lex, c::RANGE_FROM, w, i) {
            continue;
        }
        let Some((a, ua, unit_a)) = amount_at(lex, w, i + 1) else {
            continue;
        };
        let j = i + 1 + ua;
        if !is(lex, c::RANGE_TO, w, j) {
            continue;
        }
        let Some((b, _, unit_b)) = amount_at(lex, w, j + 1) else {
            continue;
        };
        // "de 3 à 9 secondes": the unit said once is both's.
        let a = if !unit_a && unit_b {
            let m =
                unit_at(lex, w, j + 1 + number_at(lex, w, j + 1).map_or(0, |x| x.1)).unwrap_or(1.0);
            a * m
        } else {
            a
        };
        return Some((a, b));
    }
    None
}

/// Reads an utterance as an edit, or `None`.
pub fn parse(lang: Lang, text: &str) -> Option<Said> {
    let lex = cs_lang::lexicon(lang);
    let lex = &*lex;
    let mut w = words(text);
    if w.is_empty() || w.len() > 18 {
        return None;
    }
    if w.iter().any(|x| lex.word(c::NEGATIONS, x)) {
        return None;
    }
    let voice = take_voice(lex, &mut w);
    let s = w.join(" ");
    let said = |what| Some(Said { what, voice });
    if lex.has(c::RESTORE, &s) {
        return said(EditWords::Restore);
    }
    if lex.is(c::UNDO, &s) || lex.has(c::UNDO_ANYWHERE, &s) {
        return said(EditWords::Undo);
    }
    if voice.is_some() && w.len() <= 3 && w.iter().any(|x| lex.word(c::FOCUS, x)) {
        return said(EditWords::Focus);
    }
    let verb = w
        .iter()
        .position(|x| lex.word(c::CUT, x) || lex.word(c::KEEP, x))?;
    let keep = lex.word(c::KEEP, &w[verb]);
    let rest = &w[verb + 1..];
    if let Some((a, b)) = range_in(lex, rest) {
        return said(EditWords::Op(if keep {
            EditOp::Keep { start: a, end: b }
        } else {
            EditOp::Remove { start: a, end: b }
        }));
    }
    if keep {
        return None;
    }
    // "Enlève tout à partir de 8 secondes", "remove everything after 8 seconds".
    for f in lex.forms(c::CUT_FROM) {
        let n = f.split(' ').count();
        for i in 0..rest.len() {
            if rest[i..].len() >= n
                && rest[i..i + n].join(" ") == *f
                && let Some((v, _, _)) = amount_at(lex, rest, i + n)
            {
                return said(EditWords::CutFrom(v));
            }
        }
    }
    let last = rest.iter().any(|x| lex.word(c::END, x));
    let first = rest.iter().any(|x| lex.word(c::START, x));
    if last == first {
        return None;
    }
    let amount = (0..rest.len()).find_map(|i| {
        // Ordinals are markers here, never amounts ("la première seconde").
        if lex.word(c::END, &rest[i]) || lex.word(c::START, &rest[i]) {
            return None;
        }
        amount_at(lex, rest, i).map(|(v, _, _)| v)
    });
    let singular = |one: cs_lang::Concept| {
        rest.windows(2)
            .any(|p| lex.word(one, &p[0]) && lex.word(c::SECOND_WORD, &p[1]))
    };
    let amount =
        amount.or_else(|| (singular(c::LAST_ONE) || singular(c::FIRST_ONE)).then_some(1.0));
    let what = match (amount, last) {
        (Some(v), true) => EditWords::Op(EditOp::TrimEnd { secs: v }),
        (Some(v), false) => EditWords::Op(EditOp::TrimStart { secs: v }),
        (None, true) => EditWords::CutEnd,
        (None, false) => EditWords::CutStart,
    };
    said(what)
}

/// A language named in an utterance ("transcris en anglais"): its code.
/// Its names in every language's files are read.
pub fn language_named(text: &str) -> Option<&'static str> {
    use cs_lang::lex::slots::languages as l;
    const LANGS: &[(cs_lang::Concept, &str)] = &[
        (l::FR, "fr"),
        (l::EN, "en"),
        (l::ES, "es"),
        (l::DE, "de"),
        (l::IT, "it"),
        (l::PT, "pt"),
        (l::NL, "nl"),
        (l::JA, "ja"),
        (l::ZH, "zh"),
        (l::KO, "ko"),
        (l::AR, "ar"),
        (l::HE, "he"),
    ];
    let all = cs_lang::universal();
    let w = words(text);
    w.iter()
        .find_map(|x| LANGS.iter().find(|(k, _)| all.word(*k, x)).map(|(_, c)| *c))
}

/// Seconds as said back: "9,4 s" / "9.4 s".
pub fn secs_text(secs: f64, lang: Lang) -> String {
    let n = cs_lang::decimal(lang, (secs * 10.0).round() / 10.0, 1);
    tr!(lang, edit_words::SECS_SHORT, n = n)
}

/// Seconds said in a sentence: "9,4 secondes", "1 seconde".
pub fn secs_words(secs: f64, lang: Lang) -> String {
    let v = (secs * 10.0).round() / 10.0;
    let n = if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        cs_lang::decimal(lang, v, 1)
    };
    cs_lang::plural_f(lang, cs_lang::texts::edit_words::SECS_WORDS, v, &n, &[])
}

/// Why an edit was not made, in one sentence.
pub fn edit_error(e: &cs_engine::edit::EditError, lang: Lang) -> String {
    use cs_engine::edit::EditError as E;
    match e {
        E::Empty { secs } => tr!(lang, edit_words::EMPTY, clip = secs_text(*secs, lang)),
        E::PastEnd { at, secs } => tr!(
            lang,
            edit_words::PAST_END,
            at = secs_text(*at, lang),
            clip = secs_text(*secs, lang)
        ),
        E::BadRange { .. } => tr!(lang, edit_words::BAD_RANGE),
        E::NoAmount { .. } => tr!(lang, edit_words::NO_AMOUNT),
        E::NothingToUndo => tr!(lang, edit_words::NOTHING_TO_UNDO),
        E::Silent => tr!(lang, edit_words::SILENT),
        E::SameAsSource => tr!(lang, edit_words::SAME_AS_SOURCE),
        E::Gone => tr!(lang, edit_words::GONE),
    }
}

/// The cloning-time length rule, said with the figures and the way
/// forward: the edit is kept.
pub fn too_short_to_clone(secs: f64, lang: Lang) -> String {
    let min = format!("{:.0}", crate::reference::MIN_SPEECH_SECS);
    tr!(
        lang,
        edit_words::TOO_SHORT_TO_CLONE,
        clip = secs_text(secs, lang),
        min = min
    )
}

/// The discreet mark of a clip too short to clone.
pub fn too_short_mark(secs: f64, lang: Lang) -> String {
    let min = format!("{:.0}", crate::reference::MIN_SPEECH_SECS);
    tr!(
        lang,
        edit_words::TOO_SHORT_MARK,
        clip = secs_text(secs, lang),
        min = min
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use EditWords::*;

    fn op(text: &str) -> Option<EditWords> {
        parse(Lang::French, text).map(|s| s.what)
    }

    #[test]
    fn amounts_and_units() {
        let end = |s: f64| Some(Op(EditOp::TrimEnd { secs: s }));
        let start = |s: f64| Some(Op(EditOp::TrimStart { secs: s }));
        let table: &[(&str, Option<EditWords>)] = &[
            ("enlève les 2 dernières secondes", end(2.0)),
            ("Enlève les deux dernières secondes.", end(2.0)),
            ("coupe les trois dernières secondes", end(3.0)),
            ("supprime la dernière seconde", end(1.0)),
            ("enlève 1,5 seconde à la fin", end(1.5)),
            ("enlève 1.5 s à la fin", end(1.5)),
            ("retire une demi-seconde à la fin", end(0.5)),
            ("enlève deux secondes et demie à la fin", end(2.5)),
            ("enlève une seconde et demie à la fin", end(1.5)),
            ("enlève 500 millisecondes à la fin", end(0.5)),
            ("enlève 2s à la fin", end(2.0)),
            ("enlève vingt-cinq secondes à la fin", end(25.0)),
            ("enlève la première seconde", start(1.0)),
            ("enlève les 3 premières secondes", start(3.0)),
            ("coupe 2 secondes au début", start(2.0)),
            ("remove the last 2 seconds", end(2.0)),
            ("cut the last second", end(1.0)),
            ("trim one and a half seconds from the end", end(1.5)),
            ("remove half a second at the start", start(0.5)),
            ("remove the first three seconds", start(3.0)),
            ("coupe la fin", Some(CutEnd)),
            ("coupe le début", Some(CutStart)),
            ("enlève tout à partir de 8 secondes", Some(CutFrom(8.0))),
            (
                "garde de 3 à 9 secondes",
                Some(Op(EditOp::Keep {
                    start: 3.0,
                    end: 9.0,
                })),
            ),
            (
                "garde entre 3 et 9,5 secondes",
                Some(Op(EditOp::Keep {
                    start: 3.0,
                    end: 9.5,
                })),
            ),
            (
                "supprime de 4 à 5 secondes",
                Some(Op(EditOp::Remove {
                    start: 4.0,
                    end: 5.0,
                })),
            ),
            (
                "keep from 3 to 9 seconds",
                Some(Op(EditOp::Keep {
                    start: 3.0,
                    end: 9.0,
                })),
            ),
            (
                "remove between one and two minutes",
                Some(Op(EditOp::Remove {
                    start: 60.0,
                    end: 120.0,
                })),
            ),
            ("défais", Some(Undo)),
            ("annule la dernière modification", Some(Undo)),
            ("undo", Some(Undo)),
            ("rétablis l'original", Some(Restore)),
            ("restore the original", Some(Restore)),
            // Near misses: not edits.
            ("ne coupe pas la fin", None),
            ("don't cut the last second", None),
            ("enlève la musique", None),
            ("garde la voix", None),
            ("écoute la fin", None),
            ("annule", None),
            ("bonjour", None),
            ("coupe le début et la fin", None),
        ];
        for (text, want) in table {
            assert_eq!(op(text), *want, "{text}");
        }
    }

    #[test]
    fn the_voice_named() {
        let s = parse(Lang::French, "enlève les 2 dernières secondes de la voix 2").unwrap();
        assert_eq!(s.voice, Some(2));
        assert_eq!(s.what, Op(EditOp::TrimEnd { secs: 2.0 }));
        let s = parse(
            Lang::French,
            "enlève la première seconde de la voix numéro trois",
        )
        .unwrap();
        assert_eq!(
            (s.voice, s.what),
            (Some(3), Op(EditOp::TrimStart { secs: 1.0 }))
        );
        let s = parse(Lang::French, "coupe la fin de la deuxième voix").unwrap();
        assert_eq!((s.voice, s.what), (Some(2), CutEnd));
        let s = parse(Lang::French, "remove the last second of voice two").unwrap();
        assert_eq!(
            (s.voice, s.what),
            (Some(2), Op(EditOp::TrimEnd { secs: 1.0 }))
        );
        assert_eq!(
            parse(Lang::French, "modifie la voix 2").unwrap().what,
            Focus
        );
        assert_eq!(parse(Lang::French, "edit voice 1").unwrap().voice, Some(1));
        // A focus needs a voice.
        assert_eq!(parse(Lang::French, "modifie"), None);
        assert_eq!(
            parse(Lang::French, "enlève les 2 dernières secondes")
                .unwrap()
                .voice,
            None
        );
    }

    #[test]
    fn languages_and_said_back() {
        assert_eq!(language_named("transcris en anglais"), Some("en"));
        assert_eq!(language_named("transcribe it in French"), Some("fr"));
        assert_eq!(language_named("transcris"), None);
        assert_eq!(secs_text(9.44, Lang::French), "9,4 s");
        assert_eq!(secs_words(9.44, Lang::French), "9,4 secondes");
        assert_eq!(secs_words(1.0, Lang::French), "1 seconde");
        assert_eq!(secs_words(0.5, Lang::French), "0,5 seconde");
        assert_eq!(secs_words(2.0, Lang::English), "2 seconds");
        assert_eq!(secs_words(1.0, Lang::English), "1 second");
        assert_eq!(words("1,5s"), vec!["1d5", "s"]);
    }
}
