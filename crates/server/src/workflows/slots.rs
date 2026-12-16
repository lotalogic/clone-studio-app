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

//! Slot values in an utterance, read in code: what `clone_voice` gathers
//! (mode, name, language, model) may be said at any step and in any order,
//! several at once ("John en français, en lisant le texte").
//!
//! Every word of the utterance must be explained, or nothing is read and
//! the utterance goes to the model: a slot phrase (a mode's words, a
//! language, a model's name), a filler ("euh", "je voudrais", "la voix"),
//! a name marker and the name after it ("elle s'appelle Marie", "call it
//! Bob", "la voix de Paul"), or a bare name of one to three words, taken
//! only where it cannot be something else: while the name is asked, or
//! right before a language ("John en français"). A phrase right after a
//! negation ("pas en anglais", "not the video") is not read. A word common
//! enough to be part of a sentence is never a name.
//!
//! With a ready-made voice (mode `designed`, said now or before), the words
//! that describe a voice ("une femme âgée", "a deep male voice") are read
//! too, as the value `voice` (attribute ids, comma-separated), and "écoute"
//! is a filler.

use cs_lang::lex::slots as w;
use cs_lang::{Concept, Lang, Lexicon};
use serde_json::{Map, Value};

use super::voice::normalise;

/// What the reader needs to know about the workflow now.
pub struct ReadCtx<'a> {
    /// The assistant's language (its words and English's are read).
    pub lang: Lang,
    /// The name is being asked (the details step is shown).
    pub asks_name: bool,
    /// The details step is shown: "oui", "continue" accept what it shows.
    pub at_details: bool,
    /// What the shown fields hold, for that acceptance.
    pub shown_name: &'a str,
    pub shown_language: &'a str,
    /// Installed models: id and the words that name it.
    pub models: Vec<(&'a str, Vec<String>)>,
    /// The mode is a ready-made voice: descriptions of a voice are values.
    pub designed: bool,
}

/// The language ids a voice may be cloned in, and their names (in every
/// language's file: "français", "French", "deutsch").
const LANGUAGES: &[(&str, Concept)] = &[
    ("fr", w::languages::FR),
    ("en", w::languages::EN),
    ("de", w::languages::DE),
    ("es", w::languages::ES),
    ("it", w::languages::IT),
    ("pt", w::languages::PT),
    ("nl", w::languages::NL),
];

/// The id of a language word or name ("français", "English", "fr").
pub fn language_id(word: &str) -> Option<&'static str> {
    let w = normalise(word);
    let all = cs_lang::universal();
    LANGUAGES
        .iter()
        .find(|(id, c)| *id == w || all.is(*c, &w))
        .map(|(id, _)| *id)
}

/// The slot lexicon's names of the language `id` in every language
/// (folded), empty for a language the slots do not read.
pub fn language_forms(id: &str) -> Vec<String> {
    let all = cs_lang::universal();
    LANGUAGES
        .iter()
        .filter(|(x, _)| *x == id)
        .flat_map(|(_, c)| all.forms(*c).to_vec())
        .collect()
}

const MODES: &[(&str, Concept)] = &[
    ("script", w::modes::SCRIPT),
    ("free", w::modes::FREE),
    ("video", w::modes::VIDEO),
    ("designed", w::modes::DESIGNED),
    ("file", w::modes::FILE),
];

/// The attributes of a ready-made voice (`voice`), by id
/// (`cs_engine::design`: gender, age, pitch).
const LOOKS: &[(&str, Concept)] = &[
    ("female", w::look::FEMALE),
    ("male", w::look::MALE),
    ("young-adult", w::look::YOUNG_ADULT),
    ("middle-aged", w::look::MIDDLE_AGED),
    ("elderly", w::look::ELDERLY),
    ("low", w::look::LOW),
    ("high", w::look::HIGH),
];

/// An attribute id of a ready-made voice's look.
pub fn is_look_id(id: &str) -> bool {
    LOOKS.iter().any(|(x, _)| *x == id)
}

struct Tok {
    folded: String,
    start: usize,
    end: usize,
    used: bool,
}

/// The utterance's words (cs_lang's: a hyphen or an apostrophe separates),
/// polite words alone left out as if unsaid.
fn tokens(text: &str) -> Vec<Tok> {
    let all = cs_lang::universal();
    cs_lang::tokens(text)
        .into_iter()
        .filter(|t| !all.is(cs_lang::lex::voice::POLITE, &t.folded))
        .map(|t| Tok {
            folded: t.folded,
            start: t.start,
            end: t.end,
            used: false,
        })
        .collect()
}

/// Positions where `phrase` (normalised words) starts among unused tokens.
fn find(toks: &[Tok], phrase: &str) -> Vec<usize> {
    let ws: Vec<&str> = phrase.split(' ').collect();
    (0..toks.len())
        .filter(|&i| {
            i + ws.len() <= toks.len()
                && ws
                    .iter()
                    .enumerate()
                    .all(|(k, w)| !toks[i + k].used && toks[i + k].folded == *w)
        })
        .collect()
}

fn negated(lex: &Lexicon, toks: &[Tok], at: usize) -> bool {
    toks[at.saturating_sub(2)..at]
        .iter()
        .any(|t| lex.word(w::NEGATIONS, &t.folded))
}

/// Marks every occurrence of the phrases of each id; returns the ids found
/// (`None` if one was negated: the utterance is the model's).
fn take(
    lex: &Lexicon,
    toks: &mut [Tok],
    table: &[(&str, Vec<String>)],
) -> Option<Vec<(String, usize)>> {
    let mut all: Vec<(usize, &str, &str)> = table
        .iter()
        .flat_map(|(id, ps)| {
            ps.iter()
                .map(move |p| (p.split(' ').count(), *id, p.as_str()))
        })
        .collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut found = Vec::new();
    for (n, id, p) in all {
        for at in find(toks, p) {
            if toks[at..at + n].iter().any(|t| t.used) {
                continue;
            }
            if negated(lex, toks, at) {
                return None;
            }
            toks[at..at + n].iter_mut().for_each(|t| t.used = true);
            found.push((id.to_string(), at));
        }
    }
    Some(found)
}

fn mark_all(toks: &mut [Tok], phrases: &[String]) {
    let mut ps: Vec<&String> = phrases.iter().collect();
    ps.sort_by_key(|p| std::cmp::Reverse(p.split(' ').count()));
    for p in ps {
        let n = p.split(' ').count();
        for at in find(toks, p) {
            if toks[at..at + n].iter().all(|t| !t.used) {
                toks[at..at + n].iter_mut().for_each(|t| t.used = true);
            }
        }
    }
}

fn one(found: &[(String, usize)]) -> Option<Option<String>> {
    let mut ids: Vec<&String> = found.iter().map(|f| &f.0).collect();
    ids.dedup();
    ids.sort();
    ids.dedup();
    match ids.as_slice() {
        [] => Some(None),
        [id] => Some(Some((*id).clone())),
        _ => None,
    }
}

/// The name the tokens spell, from the original text (its hyphens and
/// accents kept), each word capitalised unless it has capitals already.
fn name_of(lex: &Lexicon, text: &str, toks: &[Tok]) -> Option<String> {
    if toks.is_empty()
        || toks.len() > 3
        || toks.iter().any(|t| lex.word(w::COMMON, &t.folded))
        || toks
            .iter()
            .any(|t| t.folded.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let mut out = String::new();
    let mut at = toks[0].start;
    for t in toks {
        // What separates two words: as written ("-"), else one space.
        let between = &text[at..t.start];
        if !out.is_empty() {
            out.push_str(if between.contains('-') { "-" } else { " " });
        }
        let word = &text[t.start..t.end];
        if word.chars().any(char::is_uppercase) {
            out.push_str(word);
        } else {
            let mut c = word.chars();
            if let Some(f) = c.next() {
                out.extend(f.to_uppercase());
                out.push_str(c.as_str());
            }
        }
        at = t.end;
    }
    Some(out)
}

fn table(lex: &Lexicon, ids: &[(&'static str, Concept)]) -> Vec<(&'static str, Vec<String>)> {
    ids.iter()
        .map(|(id, c)| (*id, lex.forms(*c).to_vec()))
        .collect()
}

/// The slot values an utterance gives, or `None` when code cannot explain
/// every word of it (the model then reads it, with the step in context).
pub fn read(text: &str, ctx: &ReadCtx<'_>) -> Option<Map<String, Value>> {
    let lex = cs_lang::lexicon(ctx.lang);
    let mut toks = tokens(text);
    if toks.is_empty() {
        return None;
    }
    let whole = normalise(text);
    if ctx.at_details && lex.is(w::ACCEPT, &whole) {
        let mut m = Map::new();
        m.insert("name".into(), ctx.shown_name.into());
        m.insert("language".into(), ctx.shown_language.into());
        return Some(m);
    }
    let all = cs_lang::universal();
    let langs: Vec<(&str, Vec<String>)> = LANGUAGES
        .iter()
        .map(|(id, c)| {
            (
                *id,
                all.forms(*c)
                    .iter()
                    .flat_map(|n| {
                        lex.forms(w::IN_LANGUAGE)
                            .iter()
                            .map(move |p| format!("{p} {n}"))
                            .chain([n.clone()])
                    })
                    .collect(),
            )
        })
        .collect();
    let modes = table(&lex, MODES);
    let lang_found = take(&lex, &mut toks, &langs)?;
    let mode_found = take(&lex, &mut toks, &modes)?;
    let model_found = take(&lex, &mut toks, &ctx.models)?;
    let language = one(&lang_found)?;
    let mode = one(&mode_found)?;
    let model = one(&model_found)?;
    // A description of a voice, before the names: "la voix de femme âgée".
    let mut look: Vec<String> = Vec::new();
    if ctx.designed || mode.as_deref() == Some("designed") {
        let looks = table(&lex, LOOKS);
        let mut found = take(&lex, &mut toks, &looks)?;
        found.sort_by_key(|f| f.1);
        for (id, _) in found {
            if !look.contains(&id) {
                look.push(id);
            }
        }
        mark_all(&mut toks, lex.forms(w::LISTEN));
    }
    // A name after a marker runs to the next word already explained.
    let mut name: Option<String> = None;
    let mut markers: Vec<&String> = lex.forms(w::NAME_MARKERS).iter().collect();
    markers.sort_by_key(|p| std::cmp::Reverse(p.split(' ').count()));
    'm: for m in markers {
        let n = m.split(' ').count();
        for at in find(&toks, m) {
            let from = at + n;
            let mut to = from;
            while to < toks.len() && !toks[to].used && !lex.is(w::FILLERS, &toks[to].folded) {
                to += 1;
            }
            if let Some(nm) = name_of(&lex, text, &toks[from..to]) {
                toks[at..to].iter_mut().for_each(|t| t.used = true);
                name = Some(nm);
                break 'm;
            }
        }
    }
    mark_all(&mut toks, lex.forms(w::FILLERS));
    let left: Vec<usize> = (0..toks.len()).filter(|&i| !toks[i].used).collect();
    if !left.is_empty() {
        if name.is_some() {
            return None;
        }
        let (first, last) = (left[0], left[left.len() - 1]);
        if last - first + 1 != left.len() {
            return None;
        }
        // Right before a language: "John en français".
        let before_language = lang_found.iter().any(|(_, at)| *at == last + 1)
            || (last + 2 < toks.len()
                && lex.word(w::IN_LANGUAGE, &toks[last + 1].folded)
                && lang_found
                    .iter()
                    .any(|(_, at)| *at == last + 1 || *at == last + 2));
        if !(ctx.asks_name || before_language) {
            return None;
        }
        name = Some(name_of(&lex, text, &toks[first..=last])?);
    }
    let mut out = Map::new();
    if let Some(m) = mode {
        out.insert("mode".into(), m.into());
    }
    if let Some(n) = name {
        out.insert("name".into(), n.into());
    }
    if let Some(l) = language {
        out.insert("language".into(), l.into());
    }
    if let Some(m) = model {
        out.insert("model".into(), m.into());
    }
    if !look.is_empty() {
        out.insert("voice".into(), look.join(",").into());
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ctx(asks_name: bool) -> ReadCtx<'static> {
        ReadCtx {
            lang: Lang::French,
            asks_name,
            at_details: asks_name,
            shown_name: "Voix 3",
            shown_language: "fr",
            models: vec![
                (
                    "omnivoice",
                    vec!["omnivoice".into(), "omni voice".into(), "omni".into()],
                ),
                (
                    "zonos3-mini",
                    vec!["zonos".into(), "zonos mini".into(), "zonos 3 mini".into()],
                ),
            ],
            designed: false,
        }
    }

    fn r(text: &str, asks_name: bool) -> Option<Value> {
        read(text, &ctx(asks_name)).map(Value::Object)
    }

    #[test]
    fn positives() {
        let cases: &[(&str, bool, Value)] = &[
            (
                "John en français",
                false,
                json!({"name": "John", "language": "fr"}),
            ),
            (
                "John en français.",
                true,
                json!({"name": "John", "language": "fr"}),
            ),
            ("john", true, json!({"name": "John"})),
            ("Elle s'appelle Marie", false, json!({"name": "Marie"})),
            (
                "elle s'appelle Marie, en anglais",
                false,
                json!({"name": "Marie", "language": "en"}),
            ),
            ("français", false, json!({"language": "fr"})),
            ("in English", false, json!({"language": "en"})),
            ("non, en anglais", false, json!({"language": "en"})),
            ("en lisant le texte", false, json!({"mode": "script"})),
            (
                "Lire le texte, s'il te plaît",
                false,
                json!({"mode": "script"}),
            ),
            (
                "John, en français, en lisant le texte",
                false,
                json!({"name": "John", "language": "fr", "mode": "script"}),
            ),
            (
                "clone ma voix, John, en français, en lisant le texte",
                false,
                json!({"name": "John", "language": "fr", "mode": "script"}),
            ),
            ("depuis une vidéo YouTube", false, json!({"mode": "video"})),
            ("avec Zonos", false, json!({"model": "zonos3-mini"})),
            (
                "call it Bob, in German",
                false,
                json!({"name": "Bob", "language": "de"}),
            ),
            (
                "la voix de Jean-Pierre",
                false,
                json!({"name": "Jean-Pierre"}),
            ),
            ("oui", true, json!({"name": "Voix 3", "language": "fr"})),
            (
                "Marie Curie en espagnol",
                false,
                json!({"name": "Marie Curie", "language": "es"}),
            ),
        ];
        for (said, asks, want) in cases {
            assert_eq!(r(said, *asks).as_ref(), Some(want), "{said}");
        }
    }

    #[test]
    fn ready_made_voices() {
        let cases: &[(&str, Value)] = &[
            ("une voix toute prête", json!({"mode": "designed"})),
            (
                "une voix de femme toute prête, appelle-la Clara",
                json!({"mode": "designed", "voice": "female", "name": "Clara"}),
            ),
            ("Choisir une voix toute prête", json!({"mode": "designed"})),
            (
                "a ready-made voice, a deep male voice",
                json!({"mode": "designed", "voice": "low,male"}),
            ),
            (
                "les voix par défaut en anglais",
                json!({"mode": "designed", "language": "en"}),
            ),
        ];
        for (said, want) in cases {
            assert_eq!(r(said, false).as_ref(), Some(want), "{said}");
        }
        // Once the mode is designed, descriptions alone are values.
        let mut c = ctx(false);
        c.designed = true;
        let rd = |t: &str| read(t, &c).map(Value::Object);
        assert_eq!(
            rd("la femme jeune"),
            Some(json!({"voice": "female,young-adult"}))
        );
        assert_eq!(
            rd("écoute l'homme âgé"),
            Some(json!({"voice": "male,elderly"}))
        );
        assert_eq!(
            rd("la voix de femme âgée"),
            Some(json!({"voice": "female,elderly"})),
            "a description is not a name"
        );
        assert_eq!(
            rd("une voix d'homme grave"),
            Some(json!({"voice": "male,low"}))
        );
        assert_eq!(rd("pas la femme"), None, "negated");
        assert_eq!(rd("la deuxième"), None, "ordinals are the step's");
        // Without the mode, a description is a sentence for the model.
        assert_eq!(r("la femme jeune", false), None);
    }

    #[test]
    fn near_misses_go_to_the_model() {
        let cases: &[(&str, bool)] = &[
            // A bare name where the name is not asked.
            ("John", false),
            ("lire le texte Nova", false),
            // Negations.
            ("pas en anglais", false),
            ("pas la vidéo", false),
            // Two readings.
            ("en français ou en anglais", false),
            ("vidéo ou fichier", false),
            // Sentences.
            ("je ne sais pas trop, qu'est-ce que tu conseilles", true),
            ("comment ça marche", true),
            ("c'est quoi la différence", false),
            ("attends", true),
            ("oui", false),
            ("", true),
        ];
        for (said, asks) in cases {
            assert_eq!(r(said, *asks), None, "{said}");
        }
    }
}
