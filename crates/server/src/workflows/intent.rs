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

//! The pending request of the current task, read in code from the user's
//! own words ("clone Alice's voice with OmniVoice", "send this file to John
//! on WhatsApp"), kept until the workflow it asks for starts, possibly
//! several requests later (a messaging site to open, sign in, the
//! discussion, the download): its utterances are the
//! [`Source::Request`](super::params::Source::Request) of that workflow's
//! parameters, read by each parameter type's parser. No model reads them:
//! they come from what was said.
//!
//! It lives in [`super::Workflows`] (one per app session), begins with an
//! utterance that asks to clone or to send, takes the next utterances
//! ("non, appelle-la Alicia", "plutôt avec ZONOS": a later value replaces
//! an earlier one), and ends when a workflow serving its intent starts
//! (consumed), when the user cancels ("annule"), when a new request with
//! such an intent begins, or after [`INTENT_TTL`].

use cs_engine::ModelInfo;
use std::time::{Duration, Instant};

use cs_lang::Lang;
use cs_lang::lex::intent as w;

use super::{browser::edit_distance, slots, voice};

/// An intent nobody used for this long is forgotten.
pub const INTENT_TTL: Duration = Duration::from_secs(15 * 60);
/// Utterances kept after the request (corrections).
const KEPT: usize = 10;

#[derive(Debug, Clone)]
pub struct Pending {
    /// What the request asks.
    pub intent: super::route::Intent,
    pub said: Vec<String>,
    pub at: Instant,
}

impl Pending {
    pub fn fresh(&self) -> bool {
        self.at.elapsed() < INTENT_TTL
    }
}

/// The utterance asks to clone a voice ("clone", "cloner", "clonage").
pub fn is_clone_request(lang: Lang, text: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let prefixes = lex.forms(w::CLONE_PREFIXES);
    // A clone word that only describes a voice in a request for something
    // else ("envoie-le avec ma voix clonée") is not a clone request.
    let other =
        super::route::classify(lang, text).is_some_and(|i| i != super::route::Intent::Clone);
    !other
        && voice::normalise(&super::route::without_names(text))
            .split(' ')
            .any(|x| prefixes.iter().any(|p| x.starts_with(p.as_str())))
}

/// The pending request after `said`: a new one for a request that clones
/// or sends, the same one with one more utterance otherwise, none after a
/// cancel.
pub fn next(lang: Lang, intent: Option<Pending>, said: &str) -> Option<Pending> {
    use super::route::{Intent, classify};
    if voice::is_cancel(lang, said) {
        return None;
    }
    let asked = if is_clone_request(lang, said) {
        Some(Intent::Clone)
    } else {
        classify(lang, said).filter(|i| *i == Intent::Send)
    };
    if let Some(intent) = asked {
        return Some(Pending {
            intent,
            said: vec![said.to_string()],
            at: Instant::now(),
        });
    }
    let mut i = intent.filter(Pending::fresh)?;
    i.said.push(said.to_string());
    if i.said.len() > KEPT {
        i.said.remove(1);
    }
    Some(i)
}

fn name_after(lex: &cs_lang::Lexicon, words: &[&str], i: usize) -> Option<String> {
    let x = words.get(i)?;
    if lex.word(w::NOT_NAMES, x) || x.chars().count() < 2 || x.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut c = x.chars();
    let first = c.next()?;
    Some(first.to_uppercase().chain(c).collect())
}

/// The voice's name in one utterance: "la voix d'Alice", "la voix de
/// Paul", "Alice's voice", "the voice of Alice", "appelle-la Alicia", "call it
/// Alicia". The last one said wins.
pub fn read_name(lang: Lang, text: &str) -> Option<String> {
    let lex = cs_lang::lexicon(lang);
    let n = voice::normalise(text);
    let words: Vec<&str> = n.split(' ').filter(|x| !x.is_empty()).collect();
    let at = |i: usize, form: &str| {
        let f: Vec<&str> = form.split(' ').collect();
        words.get(i..i + f.len()) == Some(&f[..])
    };
    let mut found = None;
    for i in 0..words.len() {
        let mut next = None;
        for f in lex.forms(w::NAME_BEFORE) {
            if at(i, f) {
                next = next.or_else(|| name_after(&lex, &words, i + f.split(' ').count()));
            }
        }
        for f in lex.forms(w::NAME_AFTER) {
            if at(i + 1, f) {
                next = next.or_else(|| name_after(&lex, &words, i));
            }
        }
        if next.is_some() {
            found = next;
        }
    }
    found
}

/// Lower case, accents off, small number words as digits (a model's name
/// is said "ZONOS trois mini", written `zonos3-mini`), one space between.
fn spoken_form(lex: &cs_lang::Lexicon, text: &str) -> Vec<String> {
    voice::normalise(text)
        .split(' ')
        .filter(|x| !x.is_empty())
        .map(|x| match lex.number_at(&[x], 0) {
            Some((n, 1)) if (1..=5).contains(&n) && !x.chars().all(|c| c.is_ascii_digit()) => {
                n.to_string()
            }
            _ => x.to_string(),
        })
        .collect()
}

/// The forms a model is said by, without spaces: its id ("zonos3mini"),
/// its id's first part ("zonos3"), its name ("omnivoice"), and that name's
/// first word.
fn model_forms(lex: &cs_lang::Lexicon, id: &str, name: &str) -> Vec<String> {
    let compact = |s: &str| spoken_form(lex, &s.replace(['-', '_', '.'], " ")).concat();
    let first = |s: &str| {
        spoken_form(lex, &s.replace(['-', '_', '.'], " "))
            .into_iter()
            .next()
            .unwrap_or_default()
    };
    let mut out = vec![compact(id), first(id), compact(name), first(name)];
    out.retain(|f| f.chars().count() >= 4);
    out.sort();
    out.dedup();
    out
}

/// The utterance names this model: a run of one to three of its words,
/// joined, is one of the model's forms within one letter (two for a form
/// of 8 letters or more). "Zones trois mini" and "Zonas trois" name
/// ZONOS3-Mini, "Omni voice" and "Ommnivoice" OmniVoice.
pub fn says_model(lang: Lang, text: &str, id: &str, name: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let words = spoken_form(&lex, text);
    let forms = model_forms(&lex, id, name);
    for n in 1..=3 {
        for w in words.windows(n) {
            let joined = w.concat();
            if joined.chars().count() < 4 {
                continue;
            }
            for f in &forms {
                let tol = if f.chars().count() >= 8 { 2 } else { 1 };
                if edit_distance(&joined, f) <= tol {
                    return true;
                }
            }
        }
    }
    false
}

/// The words a name or an id is said by: lower case, accents and
/// separators off, letters and digits apart where they meet
/// ("large-v3-turbo" → large v 3 turbo, "Q8_0" → q 8 0), small number
/// words as digits ("v trois" → v 3).
fn said_tokens(lex: &cs_lang::Lexicon, s: &str) -> Vec<String> {
    let mut spaced = String::new();
    let mut prev: Option<char> = None;
    for c in cs_lang::fold(s).chars() {
        let c = if c.is_alphanumeric() { c } else { ' ' };
        if let Some(p) = prev
            && c != ' '
            && p != ' '
            && p.is_ascii_digit() != c.is_ascii_digit()
        {
            spaced.push(' ');
        }
        spaced.push(c);
        prev = Some(c);
    }
    spaced
        .split(' ')
        .filter(|x| !x.is_empty())
        .map(|x| match lex.number_at(&[x], 0) {
            Some((n, 1)) if (0..=9).contains(&n) && !x.chars().all(|c| c.is_ascii_digit()) => {
                n.to_string()
            }
            _ => x.to_string(),
        })
        .collect()
}

/// The letters a spelling may differ by: none for a short word, one up to
/// seven letters, two beyond (speech to text's spellings of a name).
fn allowance(a: &str, b: &str) -> usize {
    match a.chars().count().max(b.chars().count()) {
        0..=3 => 0,
        4..=7 => 1,
        _ => 2,
    }
}

/// The letters speech to text may lose at the start or the end of a name
/// word (an unstressed first syllable: "xtral" for "voxtral"), at most, and
/// the share of the word they may be.
const CLIPPED_LETTERS: usize = 3;
const CLIPPED_SHARE: f64 = 0.4;
/// What a clipped word costs: more than any spelling within [`allowance`],
/// so a word heard whole or misspelt wins over one heard clipped.
const CLIPPED_COST: usize = 3;

/// `said` is `piece` with its start or its end lost (at least 4 letters
/// heard, at most [`CLIPPED_LETTERS`] and [`CLIPPED_SHARE`] of it lost).
fn clipped(said: &str, piece: &str) -> bool {
    let (s, p) = (said.chars().count(), piece.chars().count());
    if s < 4 || s >= p {
        return false;
    }
    let lost = p - s;
    lost <= CLIPPED_LETTERS
        && (lost as f64) <= CLIPPED_SHARE * p as f64
        && (piece.ends_with(said) || piece.starts_with(said))
}

/// What it costs to read the words `said` as part of `piece` (a word of the
/// name, or a few of them joined): 0 the same or its start, else the
/// distance of the written or the sound forms within [`allowance`], else
/// [`CLIPPED_COST`] for the word with its start or end lost ([`clipped`]).
/// `joined`: `said` is several words said as one ("para kit"): written
/// forms only, or the sound key's folding would swallow a word the name
/// lacks ("parakeet tdt" read as "parakeet").
fn piece_cost(said: &str, piece: &str, joined: bool) -> Option<usize> {
    if said == piece || (said.chars().count() >= 3 && piece.starts_with(said)) {
        return Some(0);
    }
    let allowed = allowance(said, piece);
    // A number is said exactly or not at all: "v4" is not "v3".
    let digits = |x: &str| x.chars().filter(char::is_ascii_digit).collect::<String>();
    if digits(said) != digits(piece) {
        return None;
    }
    let spelt = (allowed > 0).then(|| spelling_cost(said, piece, joined, allowed));
    match spelt.flatten() {
        Some(d) => Some(d),
        None => (!joined && clipped(said, piece)).then_some(CLIPPED_COST),
    }
}

/// The distance of the written or the sound forms, within `allowed`.
fn spelling_cost(said: &str, piece: &str, joined: bool, allowed: usize) -> Option<usize> {
    let (a, b) = (
        crate::page_sense::sound_key(said),
        crate::page_sense::sound_key(piece),
    );
    // Folding can leave a two- or three-letter key. Apply the same short
    // word limit to that key so a single edit cannot match an unrelated
    // abbreviation in another model's name.
    let mut d = edit_distance(said, piece);
    if !joined && !a.is_empty() && !b.is_empty() {
        let phonetic = edit_distance(&a, &b);
        if phonetic <= allowance(&a, &b) {
            d = d.min(phonetic);
        }
    }
    (d <= allowed).then_some(d)
}

/// How far the words the user named a model by (`said`, after the verb:
/// "parakit ultra", "whisper large v three turbo") are from the model's name
/// or id, as speech to text spells them: every word said must be read in
/// the name (a word, or two or three said as one, or one said in two:
/// "para kit"), within [`allowance`]; the words not said (a quantisation,
/// a size) are not needed. `None`: it does not name the model. The lower,
/// the closer (0: the words as written).
pub fn model_name_cost(lang: Lang, said: &str, name: &str, id: &str) -> Option<usize> {
    let lex = cs_lang::lexicon(lang);
    let asked = said_tokens(&lex, said);
    if asked.concat().chars().count() < 3 {
        return None;
    }
    // Runs of one to three consecutive words of the name, and of the id.
    let mut pieces: Vec<String> = Vec::new();
    for source in [name, id] {
        let t = said_tokens(&lex, source);
        for n in 1..=3 {
            for w in t.windows(n) {
                pieces.push(w.concat());
            }
        }
    }
    let mut cost = 0;
    let mut i = 0;
    'words: while i < asked.len() {
        // The longest run of words said that reads as one piece.
        for n in (1..=3.min(asked.len() - i)).rev() {
            let joined = asked[i..i + n].concat();
            if let Some(c) = pieces
                .iter()
                .filter_map(|p| piece_cost(&joined, p, n > 1))
                .min()
            {
                cost += c;
                i += n;
                continue 'words;
            }
        }
        return None;
    }
    Some(cost)
}

/// Words of an utterance read together as a model's name, at most: "pocket
/// t t s" (a name word and its letters spelt out).
const HEARD_RUN: usize = 5;

/// How closely a whole utterance (`text`: "with Pocket please", "poquette
/// tts", "nivoice") names the model `id` / `name`: the best
/// [`model_name_cost`] of any run of up to [`HEARD_RUN`] of its words (of
/// four letters at least, joined) against the name, the id and the entry's
/// `spoken_names`; the words around it (a verb, "please") are not needed.
/// [`says_model`]'s looser forms count as a clipped word. `None`: the
/// utterance does not name it. The one matcher of model names as heard:
/// the model step's spoken answers, the said-by-user guard and the clone
/// request's model.
pub fn heard_model_cost(lang: Lang, text: &str, id: &str, name: &str) -> Option<usize> {
    let words: Vec<String> = voice::normalise(text)
        .split(' ')
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect();
    let mut forms: Vec<String> = vec![name.to_string()];
    if let Some(e) = id
        .parse::<cs_engine::ModelId>()
        .ok()
        .and_then(cs_engine::ModelId::entry)
    {
        forms.extend(e.spoken_names.iter().cloned());
    }
    let mut best: Option<usize> = None;
    for start in 0..words.len() {
        for n in 1..=HEARD_RUN.min(words.len() - start) {
            let run = &words[start..start + n];
            if run.concat().chars().count() < 4 {
                continue;
            }
            let said = run.join(" ");
            for f in &forms {
                if !starts_like(lang, run, f, id) {
                    continue;
                }
                if let Some(c) = model_name_cost(lang, &said, f, id) {
                    best = Some(best.map_or(c, |b| b.min(c)));
                }
            }
        }
    }
    best.or_else(|| says_model(lang, text, id, name).then_some(CLIPPED_COST))
}

/// The run's first words read as the name's (or the id's) first word: a
/// later word of a name alone ("tts", "mini", "voice", and "voix", whose
/// sound is "voice"'s) is too common to name a model in a sentence.
fn starts_like(lang: Lang, run: &[String], name: &str, id: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let firsts: Vec<String> = [name, id]
        .iter()
        .filter_map(|s| said_tokens(&lex, s).into_iter().next())
        .collect();
    (1..=run.len().min(3)).any(|n| {
        let head = run[..n].join(" ");
        firsts
            .iter()
            .any(|f| model_name_cost(lang, &head, f, f).is_some())
    })
}

/// The option (`(id, name)`, by index) a whole utterance names: the one
/// closest by [`heard_model_cost`], when no other is as close.
pub fn pick_model(lang: Lang, text: &str, options: &[(&str, &str)]) -> Option<usize> {
    let costs: Vec<(usize, usize)> = options
        .iter()
        .enumerate()
        .filter_map(|(i, (id, name))| heard_model_cost(lang, text, id, name).map(|c| (i, c)))
        .collect();
    let best = costs.iter().map(|(_, c)| *c).min()?;
    match costs
        .iter()
        .filter(|(_, c)| *c == best)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [(i, _)] => Some(*i),
        _ => None,
    }
}

/// The voice model the utterance names, among `models` (speech-to-text's
/// spellings: "Omnivoice", "Omni voice", "Ommnivoice", "zonos trois mini").
pub fn read_model(lang: Lang, text: &str, models: &[ModelInfo]) -> Option<cs_engine::ModelId> {
    let cloning: Vec<&ModelInfo> = models.iter().filter(|m| m.clones).collect();
    let options: Vec<(&str, &str)> = cloning
        .iter()
        .map(|m| (m.id.as_str(), m.name.as_str()))
        .collect();
    pick_model(lang, text, &options).map(|i| cloning[i].id)
}

/// The voice models an utterance names together, among `models` (those
/// that clone): every one named ("with OmniVoice and ZONOS"), or all of
/// them ("with all of them"). Fewer than two named: empty (one model is
/// [`read_model`]'s).
pub fn read_models(lang: Lang, text: &str, models: &[ModelInfo]) -> Vec<cs_engine::ModelId> {
    let cloning: Vec<&ModelInfo> = models.iter().filter(|m| m.clones).collect();
    if cs_lang::lexicon(lang).has(cs_lang::lex::clone_voice::ALL_MODELS, text) {
        return cloning.iter().map(|m| m.id).collect();
    }
    let named: Vec<cs_engine::ModelId> = cloning
        .iter()
        .filter(|m| heard_model_cost(lang, text, m.id.as_str(), &m.name).is_some())
        .map(|m| m.id)
        .collect();
    if named.len() >= 2 { named } else { Vec::new() }
}

/// The language the voice speaks: "en français", "in English".
pub fn read_language(lang: Lang, text: &str) -> Option<&'static str> {
    let lex = cs_lang::lexicon(lang);
    let n = voice::normalise(text);
    let words: Vec<&str> = n.split(' ').collect();
    words
        .windows(2)
        .filter(|p| lex.word(w::IN_LANGUAGE, p[0]))
        .find_map(|p| slots::language_id(p[1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::ModelId;

    fn models() -> Vec<ModelInfo> {
        vec![
            ModelInfo::new(ModelId::Omnivoice, true),
            ModelInfo::new(ModelId::Zonos3Mini, true),
        ]
    }

    #[test]
    fn a_model_named_as_speech_to_text_spells_it() {
        let ultra = ("Parakeet Ultra Q8_0", "parakeet-ultra-q8_0");
        let turbo = ("Whisper large-v3-turbo q5_0", "whisper-large-v3-turbo-q5_0");
        let cost = |l, said, (name, id): (&str, &str)| model_name_cost(l, said, name, id);
        for said in [
            "parakeet ultra",
            "paraquet ultra",
            "parakit ultra",
            "para kit ultra",
            "parrakeet ultra q8",
            "ultra",
        ] {
            assert!(cost(Lang::French, said, ultra).is_some(), "{said}");
        }
        assert_eq!(cost(Lang::French, "parakeet ultra", ultra), Some(0));
        for said in [
            "whisper large v3 turbo",
            "whisper large v trois turbo",
            "whisper large v three turbo",
            "wisper large v3 turbo",
            "whisper largev3 turbo",
        ] {
            assert!(cost(Lang::French, said, turbo).is_some(), "{said}");
        }
        // Words the name does not have.
        for said in [
            "parakeet tdt",
            "francais",
            "whisper medium",
            "ultra violet",
            "pa",
            "",
        ] {
            assert_eq!(cost(Lang::French, said, ultra), None, "{said}");
        }
        assert_eq!(cost(Lang::English, "whisper large v4 turbo", turbo), None);
    }

    /// A name word with its first or last letters lost by speech to text
    /// (at least 4 heard, at most 3 and 40 % lost) still names the model,
    /// at a cost above any misspelling; more lost does not.
    #[test]
    fn a_name_word_heard_clipped_still_names_the_model() {
        let voxtral = ("Voxtral Mini 3B 2507 Q4_K_M", "voxtral-mini-3b-2507-q4_k_m");
        let ultra = ("Parakeet Ultra Q8_0", "parakeet-ultra-q8_0");
        let cost = |said, (name, id): (&str, &str)| model_name_cost(Lang::French, said, name, id);
        for said in ["xtral", "oxtral", "voxtra", "xtral mini"] {
            let c = cost(said, voxtral);
            assert!(c.is_some(), "{said}");
        }
        assert_eq!(cost("xtral", voxtral), Some(CLIPPED_COST));
        assert!(cost("voxtrall", voxtral).unwrap() < CLIPPED_COST);
        // Too much lost: 4 of 8, 3 of 7 (over 40 %), or under 4 heard
        // ("akeet", 3 of 8, is within both bounds).
        for said in ["keet", "tral", "trl", "xtr"] {
            assert_eq!(cost(said, ultra), None, "{said}");
            assert_eq!(cost(said, voxtral), None, "{said}");
        }
        assert_eq!(cost("keet ultra", ultra), None);
    }

    /// No word of a model's name, heard whole or clipped as speech to text
    /// may clip it, names another model better or as well: over every
    /// speech-to-text entry and every voice model of the catalogue.
    #[test]
    fn a_clipped_name_word_never_names_another_model() {
        let mut models: Vec<(String, String)> = cs_engine::stt::STT_MODELS
            .iter()
            .map(|m| (m.name.to_string(), m.id.to_string()))
            .collect();
        models.extend(
            ModelId::all()
                .into_iter()
                .map(|m| (m.display_name().to_string(), m.as_str().to_string())),
        );
        let lex = cs_lang::lexicon(Lang::English);
        let words_of = |name: &str| -> Vec<String> {
            said_tokens(&lex, name)
                .into_iter()
                .filter(|w| w.chars().count() >= 4 && w.chars().all(char::is_alphabetic))
                .collect()
        };
        for (k, (name, _)) in models.iter().enumerate() {
            for word in words_of(name) {
                // Distinctive: no other model's name has that word.
                if models
                    .iter()
                    .enumerate()
                    .any(|(j, (n, _))| j != k && words_of(n).contains(&word))
                {
                    continue;
                }
                let n = word.chars().count();
                let mut variants = vec![word.clone()];
                for lost in 1..=CLIPPED_LETTERS {
                    if n - lost >= 4 && (lost as f64) <= CLIPPED_SHARE * n as f64 {
                        variants.push(word.chars().skip(lost).collect());
                        variants.push(word.chars().take(n - lost).collect());
                    }
                }
                for v in variants {
                    let costs: Vec<(usize, usize)> = models
                        .iter()
                        .enumerate()
                        .filter_map(|(j, (n, id))| {
                            model_name_cost(Lang::English, &v, n, id).map(|c| (j, c))
                        })
                        .collect();
                    let mine = costs.iter().find(|(j, _)| *j == k).map(|(_, c)| *c);
                    let Some(mine) = mine else {
                        panic!("{v:?} (from {word:?}) does not name {name}");
                    };
                    for (j, c) in &costs {
                        assert!(
                            *j == k || *c > mine,
                            "{v:?} (from {word:?} of {name}) names {} as well",
                            models[*j].0
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn names_models_and_languages_are_read_from_what_was_said() {
        assert_eq!(
            read_name(
                Lang::French,
                "je veux cloner la voix de Alice avec OmniVoice"
            )
            .as_deref(),
            Some("Alice")
        );
        assert_eq!(
            read_name(Lang::French, "clone la voix d'Alice depuis WhatsApp").as_deref(),
            Some("Alice")
        );
        assert_eq!(
            read_name(Lang::French, "clone Alice's voice").as_deref(),
            Some("Alice")
        );
        assert_eq!(
            read_name(Lang::French, "non, appelle-la Alicia").as_deref(),
            Some("Alicia")
        );
        assert_eq!(
            read_name(Lang::French, "clone la voix de quelqu'un depuis WhatsApp"),
            None
        );
        assert_eq!(
            read_name(Lang::French, "clone la voix de cette vidéo"),
            None
        );
        for said in [
            "avec OmniVoice",
            "avec Omnivoice",
            "avec omni voice",
            "avec Ommnivoice",
        ] {
            assert_eq!(
                read_model(Lang::French, said, &models()),
                Some(ModelId::Omnivoice),
                "{said}"
            );
        }
        assert_eq!(
            read_model(Lang::French, "plutôt avec zonos trois mini", &models()),
            Some(ModelId::Zonos3Mini)
        );
        assert_eq!(read_model(Lang::French, "depuis WhatsApp", &models()), None);
        assert_eq!(read_language(Lang::French, "en français"), Some("fr"));
        assert_eq!(read_language(Lang::French, "in English"), Some("en"));
    }

    /// The user's transcripts of 2026-11-26 and the usual spellings.
    #[test]
    fn model_names_as_transcribed() {
        for (said, id, name) in [
            ("Zones trois mini.", "zonos3-mini", "ZONOS3-Mini"),
            ("Zonas trois.", "zonos3-mini", "ZONOS3-Mini"),
            ("zonos three mini", "zonos3-mini", "ZONOS3-Mini"),
            ("avec Omni voice", "omnivoice", "OmniVoice"),
            ("Ommnivoice", "omnivoice", "OmniVoice"),
            ("en Kokoro", "kokoro", "Kokoro"),
            ("Kokorro", "kokoro", "Kokoro"),
            (
                "avec Chatterbox",
                "chatterbox-mtl",
                "Chatterbox Multilingual",
            ),
            ("chatter box", "chatterbox-mtl", "Chatterbox Multilingual"),
            (
                "qwen trois",
                "qwen3-tts-audiocpp",
                "Qwen3-TTS 0.6B (audio.cpp)",
            ),
            ("Kwen 3", "qwen3-tts-audiocpp", "Qwen3-TTS 0.6B (audio.cpp)"),
        ] {
            assert!(says_model(Lang::French, said, id, name), "{said} -> {id}");
        }
        for (said, id, name) in [
            ("depuis WhatsApp", "zonos3-mini", "ZONOS3-Mini"),
            ("une voix douce", "omnivoice", "OmniVoice"),
            ("Kokoro", "omnivoice", "OmniVoice"),
        ] {
            assert!(!says_model(Lang::French, said, id, name), "{said} -> {id}");
        }
    }

    /// A whole utterance names a model by a run of its words; a later word
    /// of a name alone, or a word two names share, names none.
    #[test]
    fn a_model_is_picked_from_a_whole_utterance() {
        let opts = [
            ("zonos3-mini", "ZONOS3-Mini"),
            ("omnivoice", "OmniVoice"),
            ("pocket-tts", "Pocket TTS"),
            ("qwen3-tts-audiocpp", "Qwen3-TTS 0.6B (audio.cpp)"),
        ];
        for (said, want) in [
            ("avec poquette tts s'il vous plaît", Some(2)),
            ("pocket t t s", Some(2)),
            ("zone os", Some(0)),
            ("nivoice", Some(1)),
            ("je veux cloner une voix", None),
            ("tts", None),
            ("la mini", None),
        ] {
            assert_eq!(pick_model(Lang::French, said, &opts), want, "{said}");
        }
    }

    use serde_json::{Map, Value};

    /// What the pending request gives a clone, as the parameters read it.
    fn values(lang: Lang, p: &Pending, models: &[ModelInfo]) -> Map<String, Value> {
        use crate::workflows::params::{Known, Ty, parse};
        let mut out = Map::new();
        for said in &p.said {
            for (k, ty) in [
                ("name", Ty::VoiceName),
                ("model", Ty::VoiceModel),
                ("language", Ty::Language),
            ] {
                let known = Known {
                    models,
                    voices: &[],
                };
                if let Some(v) = parse(lang, ty, said, known) {
                    out.insert(k.into(), v);
                }
            }
        }
        out
    }

    #[test]
    fn the_intent_starts_takes_corrections_and_ends() {
        let i = next(
            Lang::French,
            None,
            "je veux cloner la voix de Alice avec Omnivoice",
        );
        let i = next(Lang::French, i, "c'est fait, je suis connecté");
        let v = values(Lang::French, i.as_ref().unwrap(), &models());
        assert_eq!(v["name"], "Alice");
        assert_eq!(v["model"], "omnivoice");
        let i = next(Lang::French, i, "plutôt avec ZONOS, et appelle-la Alicia");
        let v = values(Lang::French, i.as_ref().unwrap(), &models());
        assert_eq!(v["model"], "zonos3-mini");
        assert_eq!(v["name"], "Alicia");
        // A cancel ends it; a new request starts afresh.
        assert!(next(Lang::French, i.clone(), "annule").is_none());
        let j = next(Lang::French, i, "clone ma voix");
        assert!(values(Lang::French, j.as_ref().unwrap(), &models()).is_empty());
        // Nothing to continue without a request.
        assert!(next(Lang::French, None, "bonjour").is_none());
        // A send request is pending too, until its workflow starts.
        let s = next(Lang::French, None, "envoie ce fichier à John").unwrap();
        assert_eq!(s.intent, crate::workflows::route::Intent::Send);
        // Too old: forgotten.
        let old = Pending {
            intent: crate::workflows::route::Intent::Clone,
            said: vec!["clone la voix de Paul".into()],
            at: Instant::now() - INTENT_TTL,
        };
        assert!(!old.fresh());
        assert!(next(Lang::French, Some(old), "oui").is_none());
        // A model not installed is not prefilled.
        let only = vec![ModelInfo::new(ModelId::Omnivoice, false)];
        let k = next(Lang::French, None, "clone la voix de Paul avec OmniVoice").unwrap();
        assert!(values(Lang::French, &k, &only).get("model").is_none());
    }
}
