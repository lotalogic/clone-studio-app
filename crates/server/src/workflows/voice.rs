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

//! Spoken answers to a workflow step, matched in code (no model): only
//! when the step's answer set is small and closed, and only when exactly
//! one reading fits. Anything else returns `None` and goes to the model,
//! with the step in its context.
//!
//! Rules, on the normalised utterance (lower case, accents and punctuation
//! removed, polite words at the end dropped):
//! 1. **Cancel**, any step: the whole utterance is a cancel phrase
//!    ("annule", "laisse tomber", "cancel", "never mind"…).
//! 2. **Back**, any step that can go back: "retour", "étape précédente",
//!    "go back"…
//! 3. A `user_only` step (consent) matches nothing else, ever.
//! 4. **Choice**: an option whose label or one of its aliases is the
//!    utterance, or appears in it as whole words; if several do, the one
//!    with the longest matching phrase, if that is unique. Failing that, an
//!    ordinal in an utterance of at most five words ("le deuxième",
//!    "the first one", "2") picks the n-th enabled option. A disabled option
//!    is never picked.
//! 5. **Take**: "enregistre", "commence", "vas-y", "start", "record"… in an
//!    utterance of at most four words starts the recorder.
//! 6. Text, form and range steps: nothing (the model maps those).

use super::{Expect, Input, Step};
use cs_lang::lex::voice as w;
use cs_lang::{Lang, Lexicon, tr};

pub enum Spoken {
    Cancel,
    Back,
    Input(Input),
}

/// Folded (lower case, accents and punctuation off), polite words at
/// either end dropped, in any language ("merci", "please", "bitte").
pub fn normalise(text: &str) -> String {
    let lex = cs_lang::universal();
    let mut n = cs_lang::fold(text);
    for _ in 0..2 {
        if let Some(rest) = lex.strip_end(w::POLITE, &n) {
            n = rest;
        }
        if let Some(rest) = lex.strip_start(w::POLITE, &n) {
            n = rest;
        }
    }
    n
}

pub fn has_phrase(u: &str, phrase: &str) -> bool {
    !phrase.is_empty() && format!(" {u} ").contains(&format!(" {phrase} "))
}

/// Rules 1 and 2 alone: the whole utterance cancels, or goes back.
/// The whole utterance is a cancel phrase ("annule", "annulez", "on
/// annule", "cancel it", and speech-to-text's near spellings of them).
pub fn is_cancel(lang: Lang, text: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(text);
    lex.is(w::CANCEL, &u) || said_as_in(&lex, &u, &tr!(lang, voice::CANCEL))
}

/// "Continue in the background", said while a step is at work.
pub fn is_background(lang: Lang, text: &str) -> bool {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(text);
    lex.is(w::BACKGROUND, &u) || said_as_in(&lex, &u, &tr!(lang, voice::BACKGROUND))
}

fn is_back(lex: &Lexicon, u: &str) -> bool {
    lex.is(w::BACK, u) || said_as_in(lex, u, &tr!(lex.lang(), voice::BACK))
}

pub fn command(step: &Step, text: &str, lang: Lang) -> Option<Spoken> {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(text);
    if is_cancel(lang, text) {
        log::debug!("workflow voice: {u:?} → cancel");
        return Some(Spoken::Cancel);
    }
    // "Close" leaves any step, even one without a Cancel button, unless a
    // visible action of the step answers to it (the editor's Fermer).
    if lex.is(w::CLOSE, &u) && match_action(step, text, lang).is_none() {
        log::debug!("workflow voice: {u:?} → close");
        return Some(Spoken::Cancel);
    }
    if step.can_back && is_back(&lex, &u) {
        log::debug!("workflow voice: {u:?} → back");
        return Some(Spoken::Back);
    }
    None
}

// ---------------------------------------------------------------- actions

/// The group of spoken forms whose member starts a label (normalised): a
/// French label is an infinitive ("Annuler"), said as an imperative
/// ("annule", "annulez"), with "on …", "j'…"; English labels as they are,
/// with a few common additions (`[lexicon.verbs]`).
fn verb_forms<'a>(lex: &'a Lexicon, first: &str) -> Option<&'a [String]> {
    w::verbs::ALL
        .iter()
        .map(|c| lex.forms(*c))
        .find(|forms| forms.iter().any(|f| f == first))
}

/// The forms an action labelled `label` is pressed by when said whole:
/// the label, and for a label that starts with a known verb, its spoken
/// forms with the rest of the label, and alone.
pub fn action_forms(lang: Lang, label: &str) -> Vec<String> {
    forms_in(&cs_lang::lexicon(lang), label)
}

fn forms_in(lex: &Lexicon, label: &str) -> Vec<String> {
    let n = normalise(label);
    let mut out = vec![n.clone()];
    let (first, rest) = match n.split_once(' ') {
        Some((f, r)) => (f, r),
        None => (n.as_str(), ""),
    };
    if let Some(forms) = verb_forms(lex, first) {
        for f in forms {
            if !rest.is_empty() {
                out.push(format!("{f} {rest}"));
            }
            out.push(f.clone());
        }
        if !rest.is_empty() {
            out.push(first.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push(
                (prev[j] + usize::from(ca != *cb))
                    .min(prev[j + 1] + 1)
                    .min(cur[j] + 1),
            );
        }
        prev = cur;
    }
    prev[b.len()]
}

/// `u` (normalised) says the action labelled `label`: one of its forms, or
/// a one-word form of five letters or more within one letter (speech to
/// text spells a short word its own way: "annulé", "annulez", "anule").
pub fn said_as(lang: Lang, u: &str, label: &str) -> bool {
    said_as_in(&cs_lang::lexicon(lang), u, label)
}

fn said_as_in(lex: &Lexicon, u: &str, label: &str) -> bool {
    if u.is_empty() {
        return false;
    }
    if normalise(label) == u {
        return true;
    }
    if lex.any_word(w::ACTION_NEGATIONS, u) {
        return false;
    }
    forms_in(lex, label).iter().any(|f| {
        f == u
            || (!u.contains(' ')
                && !f.contains(' ')
                && f.chars().count() >= 5
                && u.chars().count() >= 4
                && levenshtein(u, f) <= 1)
    })
}

/// What a visible action of a step does when said.
#[derive(Debug, Clone)]
enum Target {
    Cancel,
    Back,
    Input(fn(&Step, &str) -> Input, String),
}

/// The actions the step shows, by label: its options, its own buttons
/// (`act-*` and list item actions), its form's submit (the values shown),
/// its range's Use button, its OK (`can_finish`), Back and Cancel.
fn step_actions(step: &Step, lang: Lang) -> Vec<(String, Target)> {
    let mut out = Vec::new();
    if step.user_only() {
        return out;
    }
    fn disabled(v: &serde_json::Value) -> bool {
        v.get("disabled")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false)
    }
    fn walk(n: &crate::stage::protocol::Node, out: &mut Vec<(String, Target)>) {
        if n.kind == "button"
            && let Some(id) = n.id.strip_prefix("act-")
            && !n
                .props
                .get("disabled")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false)
            && let Some(l) = n.props.get("label").and_then(serde_json::Value::as_str)
        {
            out.push((
                l.to_string(),
                Target::Input(|_, id| Input::Action(id.to_string()), id.to_string()),
            ));
        }
        if n.id.starts_with("act-")
            && let Some(items) = n.props.get("items").and_then(serde_json::Value::as_array)
        {
            for it in items {
                let Some(item) = it.get("id").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                if disabled(it) {
                    continue;
                }
                for a in it
                    .get("actions")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let Some(action) = a.get("id").and_then(serde_json::Value::as_str) else {
                        continue;
                    };
                    if disabled(a) {
                        continue;
                    }
                    if let Some(l) = a.get("label").and_then(serde_json::Value::as_str) {
                        out.push((
                            l.to_string(),
                            Target::Input(
                                |_, id| Input::Action(id.to_string()),
                                format!("{action}-{item}"),
                            ),
                        ));
                    }
                }
            }
        }
        for c in &n.children {
            walk(c, out);
        }
    }
    // A mirrored program's controls press its keys: a click only, never
    // an utterance (Back and Cancel stay).
    if !step.mirror {
        for n in step.body.iter().chain(step.after.iter()) {
            walk(n, &mut out);
        }
    }
    match &step.expects {
        Expect::Form { .. } if step.mirror => {}
        Expect::Choice { options } => {
            for o in options.iter().filter(|o| o.disabled.is_none()) {
                out.push((
                    o.label.clone(),
                    Target::Input(|_, id| Input::Choice(id.to_string()), o.id.clone()),
                ));
            }
        }
        Expect::Form { submit, .. } => {
            out.push((
                submit.clone(),
                Target::Input(
                    |step, _| {
                        let mut m = serde_json::Map::new();
                        if let Expect::Form { fields, .. } = &step.expects {
                            for f in fields {
                                if let Some(v) = &f.value {
                                    m.insert(f.id.clone(), v.clone().into());
                                }
                            }
                        }
                        Input::Form(m)
                    },
                    String::new(),
                ),
            ));
        }
        // Its Continue, with the text shown (nothing to submit while empty).
        Expect::Text { value, .. } if !value.trim().is_empty() => {
            out.push((
                tr!(lang, workflow::CONTINUE),
                Target::Input(
                    |step, _| match &step.expects {
                        Expect::Text { value, .. } => Input::Text(value.clone()),
                        _ => Input::Text(String::new()),
                    },
                    String::new(),
                ),
            ));
        }
        Expect::Range { use_label, .. } if !use_label.trim().is_empty() => {
            out.push((
                use_label.clone(),
                Target::Input(
                    |step, _| match &step.expects {
                        Expect::Range { start, end, .. } => Input::Range(*start, *end),
                        _ => Input::Range(0.0, 0.0),
                    },
                    "use".into(),
                ),
            ));
        }
        _ => {}
    }
    if step.can_finish {
        out.push((
            tr!(lang, voice::OK),
            Target::Input(
                |_, _| Input::Action(super::DONE_ACTION.into()),
                super::DONE_ACTION.into(),
            ),
        ));
    }
    if step.can_back {
        out.push((tr!(lang, voice::BACK), Target::Back));
    }
    if step.can_cancel && !matches!(step.expects, Expect::Progress { .. }) {
        out.push((tr!(lang, voice::CANCEL), Target::Cancel));
    }
    out
}

/// Rule 0: the whole utterance says one visible action of the step (its
/// label or a spoken form of it, in either language's verb table): that
/// action, as a click would. Several actions said alike: none (the model
/// or a longer phrase decides).
pub fn match_action(step: &Step, text: &str, lang: Lang) -> Option<Spoken> {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(text);
    let hits: Vec<(String, Target)> = step_actions(step, lang)
        .into_iter()
        .filter(|(label, _)| said_as_in(&lex, &u, label))
        .collect();
    let first = hits.first()?;
    let same = |a: &Target, b: &Target| match (a, b) {
        (Target::Cancel, Target::Cancel) | (Target::Back, Target::Back) => true,
        (Target::Input(_, x), Target::Input(_, y)) => x == y,
        _ => false,
    };
    if !hits.iter().all(|(_, t)| same(t, &first.1)) {
        log::debug!("workflow voice: {u:?} → several actions; none pressed");
        return None;
    }
    log::debug!("workflow voice: {u:?} → action {:?}", first.0);
    Some(match &first.1 {
        Target::Cancel => Spoken::Cancel,
        Target::Back => Spoken::Back,
        Target::Input(make, id) => Spoken::Input(make(step, id)),
    })
}

/// The option of a closed set an utterance names (rule 4 without the
/// ordinals): its id, or `None` when none or several fit.
pub fn named_option(lang: Lang, options: &[super::Opt], text: &str) -> Option<String> {
    let step = Step::new(
        "x",
        "",
        "",
        Expect::Choice {
            options: options.to_vec(),
        },
    );
    let lex = cs_lang::lexicon(lang);
    let u = normalise(text);
    if !positions(&lex, &u, options.len()).is_empty() {
        return None;
    }
    match match_spoken(&step, text, lang)? {
        Spoken::Input(Input::Choice(id)) => Some(id),
        _ => None,
    }
}

/// A word naming a position: an ordinal of the language ("deuxième"), or
/// digits ("2").
fn ordinal_word(lex: &Lexicon, x: &str) -> Option<usize> {
    let toks: Vec<&str> = x.split(' ').filter(|t| !t.is_empty()).collect();
    lex.ordinal_at(&toks, 0)
        .filter(|(_, used)| *used == toks.len())
        .map(|(n, _)| n as usize)
        .or_else(|| x.parse::<usize>().ok().filter(|n| (1..=99).contains(n)))
}

/// Every position the words name, in order: ordinals of one word or more
/// ("deuxième", "第二个", "두 번째"), digits, "last" (`count`).
fn positions(lex: &Lexicon, u: &str, count: usize) -> Vec<usize> {
    let toks: Vec<&str> = u.split(' ').filter(|t| !t.is_empty()).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if let Some((n, used)) = lex.ordinal_at(&toks, i) {
            out.push(n as usize);
            i += used;
        } else if let Some(used) = lex.last_at(&toks, i) {
            out.push(count);
            i += used;
        } else {
            if let Some(n) = toks[i]
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=99).contains(n))
            {
                out.push(n);
            }
            i += 1;
        }
    }
    out
}

fn is_last_phrase(lex: &Lexicon, x: &str) -> bool {
    let toks: Vec<&str> = x.split(' ').filter(|t| !t.is_empty()).collect();
    !toks.is_empty() && lex.last_at(&toks, 0) == Some(toks.len())
}

/// Every position the words name ("the first and the third"), 0-based,
/// in order, those within `count`.
pub fn positions_in(lang: Lang, text: &str, count: usize) -> Vec<usize> {
    let lex = cs_lang::lexicon(lang);
    positions(&lex, &normalise(text), count)
        .into_iter()
        .filter_map(|n| n.checked_sub(1).filter(|&i| i < count))
        .collect()
}

/// An ordinal that is the entire answer (a provider switch changes where text goes).
pub fn ordinal(lang: Lang, text: &str, count: usize) -> Option<usize> {
    let lex = cs_lang::lexicon(lang);
    let normalized = normalise(text);
    let word = lex
        .strip_start(w::ORDINAL_ARTICLES, &normalized)
        .unwrap_or(normalized);
    let number =
        ordinal_word(&lex, &word).or_else(|| is_last_phrase(&lex, &word).then_some(count))?;
    number.checked_sub(1).filter(|&i| i < count)
}

/// Longest answer the near pass reads: a short name of an option, not a
/// request that happens to share a word with one.
const NEAR_MAX_WORDS: usize = 6;

/// A label without its parenthesised qualifiers ("Bob (English)" names
/// Bob): `None` when it has none or nothing else.
fn label_core(label: &str) -> Option<String> {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in label.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let core = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!core.is_empty() && core != label.trim()).then_some(core)
}

/// The one option an answer names as heard, when no phrase matched: each
/// option's label, its core and its aliases ranked by
/// [`crate::page_sense::names_label`] (every word said is one of the
/// label's, speech-to-text spellings allowed); the best band and score
/// must belong to one option alone, otherwise none (the step stays and
/// the answer goes on as before). The answer must say at least half of a
/// label's words and one word of three letters or more: an article heard
/// alone names nothing.
fn near_option<'a>(enabled: &[&'a super::Opt], u: &str) -> Option<&'a str> {
    let said = u.split(' ').filter(|w| !w.is_empty()).count();
    if !u.split(' ').any(|w| w.chars().count() >= 3) {
        return None;
    }
    let mut best: Vec<((crate::page_sense::MatchBand, std::cmp::Reverse<u32>), &str)> = Vec::new();
    for o in enabled {
        let core = label_core(&o.label);
        let rank = std::iter::once(o.label.as_str())
            .chain(core.as_deref())
            .chain(o.aliases.iter().map(String::as_str))
            .filter(|p| said * 2 >= normalise(p).split(' ').filter(|w| !w.is_empty()).count())
            .filter_map(|p| crate::page_sense::names_label(u, p))
            .map(|(b, s)| (b, std::cmp::Reverse(s)))
            .min();
        if let Some(r) = rank {
            best.push((r, o.id.as_str()));
        }
    }
    best.sort();
    match best.as_slice() {
        [(r, id), rest @ ..] if rest.first().is_none_or(|(r2, _)| r2 != r) => Some(id),
        _ => None,
    }
}

pub fn match_spoken(step: &Step, text: &str, lang: Lang) -> Option<Spoken> {
    let lex = cs_lang::lexicon(lang);
    let u = normalise(text);
    if u.is_empty() {
        return None;
    }
    if let Some(c) = command(step, text, lang) {
        return Some(c);
    }
    if step.user_only() {
        return None;
    }
    if let Some(a) = match_action(step, text, lang) {
        return Some(a);
    }
    let words = u.split(' ').count();
    match &step.expects {
        Expect::Choice { options } => {
            let enabled: Vec<_> = options.iter().filter(|o| o.disabled.is_none()).collect();
            // (phrase matched, option id), longest phrase per option.
            let mut hits: Vec<(String, &str)> = Vec::new();
            for o in &enabled {
                let core = label_core(&o.label);
                let longest = std::iter::once(o.label.as_str())
                    .chain(core.as_deref())
                    .chain(o.aliases.iter().map(String::as_str))
                    .map(normalise)
                    .filter(|p| u == *p || has_phrase(&u, p))
                    .max_by_key(|p| p.len());
                if let Some(p) = longest {
                    hits.push((p, o.id.as_str()));
                }
            }
            hits.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
            if let Some((top, id)) = hits.first() {
                // A negation turns a match into a question for the model
                // ("pas la vidéo", "annule la vidéo"), unless the negation
                // is the answer itself ("non").
                let negated = lex.any_word(w::CHOICE_NEGATIONS, &u) && u != *top;
                // Several options named: only when the longest contains
                // the others ("lire le texte" over "texte").
                let covers = hits[1..].iter().all(|(p, _)| top.contains(p.as_str()));
                return (!negated && covers).then(|| Spoken::Input(Input::Choice((*id).into())));
            }
            if words <= 5 {
                let ords = positions(&lex, &u, enabled.len());
                if let [n] = ords.as_slice()
                    && let Some(o) = enabled.get(n.wrapping_sub(1))
                {
                    return Some(Spoken::Input(Input::Choice(o.id.clone())));
                }
            }
            if words <= NEAR_MAX_WORDS && !lex.any_word(w::CHOICE_NEGATIONS, &u) {
                return near_option(&enabled, &u)
                    .map(|id| Spoken::Input(Input::Choice(id.to_string())));
            }
            None
        }
        Expect::Take { .. } if words <= 4 && lex.has(w::RECORD, &u) => {
            Some(Spoken::Input(Input::Action("record".into())))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Expect, Opt, Step};
    use super::*;

    fn choice(opts: Vec<Opt>) -> Step {
        Step::new(
            "mode",
            "Comment ?",
            "Comment ?",
            Expect::Choice { options: opts },
        )
    }

    fn picked(s: &Step, text: &str) -> Option<String> {
        match match_spoken(s, text, Lang::French) {
            Some(Spoken::Input(Input::Choice(id))) => Some(id),
            _ => None,
        }
    }

    fn modes() -> Step {
        choice(vec![
            Opt::new("script", "Lire le texte proposé").aliases(&["lire", "le texte", "read"]),
            Opt::new("free", "Parler librement").aliases(&["librement", "freely"]),
            Opt::new("video", "Depuis une vidéo YouTube").aliases(&["video", "youtube"]),
            Opt::new("file", "Depuis un fichier audio").aliases(&["fichier", "file"]),
        ])
    }

    #[test]
    fn options_by_label_alias_and_position() {
        let s = modes();
        assert_eq!(picked(&s, "Parler librement.").as_deref(), Some("free"));
        assert_eq!(
            picked(&s, "je préfère depuis une vidéo YouTube s'il te plaît").as_deref(),
            Some("video")
        );
        assert_eq!(picked(&s, "le fichier").as_deref(), Some("file"));
        assert_eq!(picked(&s, "Le deuxième").as_deref(), Some("free"));
        assert_eq!(picked(&s, "the last one").as_deref(), Some("file"));
        assert_eq!(picked(&s, "2").as_deref(), Some("free"));
        // Two readings of equal weight, or none: the model decides.
        assert_eq!(picked(&s, "vidéo ou fichier"), None);
        assert_eq!(
            picked(&s, "je ne sais pas trop, qu'est-ce que tu conseilles"),
            None
        );
        assert_eq!(picked(&s, "le premier ou le deuxième"), None);
    }

    #[test]
    fn disabled_options_are_never_picked() {
        let s = choice(vec![
            Opt::new("omnivoice", "OmniVoice"),
            Opt::new("zonos3-mini", "ZONOS3-Mini")
                .aliases(&["zonos"])
                .disabled("Non installé"),
        ]);
        assert_eq!(picked(&s, "zonos"), None);
        assert_eq!(picked(&s, "le deuxième"), None);
        assert_eq!(picked(&s, "le premier").as_deref(), Some("omnivoice"));
    }

    #[test]
    fn cancel_back_and_record() {
        let s = modes();
        assert!(matches!(
            match_spoken(&s, "Annule !", Lang::French),
            Some(Spoken::Cancel)
        ));
        assert!(matches!(
            match_spoken(&s, "Retour", Lang::French),
            Some(Spoken::Back)
        ));
        assert!(
            match_spoken(&s, "annule la vidéo", Lang::French).is_none(),
            "a sentence is not a command"
        );
        let take = Step::new(
            "take",
            "t",
            "t",
            Expect::Take {
                max_secs: 30.0,
                auto_end: None,
                expect_secs: None,
            },
        );
        assert!(matches!(
            match_spoken(&take, "vas-y", Lang::French),
            Some(Spoken::Input(Input::Action(_)))
        ));
        assert!(
            match_spoken(
                &take,
                "vas-y mais attends que je trouve mes lunettes",
                Lang::French
            )
            .is_none()
        );
    }

    /// The spoken forms of the usual actions, fr and en, and near misses.
    #[test]
    fn visible_actions_are_pressed_by_their_spoken_forms() {
        for (label, yes, no) in [
            (
                "Annuler",
                &[
                    "annule",
                    "Annulez.",
                    "Annulé !",
                    "annuler ?",
                    "on annule",
                    "j'annule",
                    "annule tout",
                    "annule ça",
                    "Annule, s'il te plaît",
                    "anule",
                ][..],
                &[
                    "annule la deuxième",
                    "ne l'annule pas",
                    "n'annule pas",
                    "annonce",
                ][..],
            ),
            (
                "Retour",
                &[
                    "retour",
                    "reviens",
                    "retourne",
                    "en arrière",
                    "reviens en arrière",
                ][..],
                &["retour à la maison"][..],
            ),
            (
                "Continuer",
                &["continue", "continuez", "on continue", "Continuer."][..],
                &["je ne veux pas continuer", "continue de parler"][..],
            ),
            (
                "Écouter",
                &["écoute", "écoutez", "fais écouter", "fais-moi écouter"][..],
                &["écoute pas"][..],
            ),
            (
                "Passer cette phrase",
                &[
                    "passe cette phrase",
                    "passe",
                    "saute cette phrase",
                    "passer",
                ][..],
                &["passe la deuxième phrase"][..],
            ),
            (
                "Cancel",
                &["cancel", "cancel it", "cancelled"][..],
                &["don't cancel"][..],
            ),
            ("Back", &["back", "go back"][..], &[][..]),
            (
                "Continue",
                &["continue", "go on"][..],
                &["do not continue"][..],
            ),
        ] {
            for y in yes {
                assert!(said_as(Lang::French, &normalise(y), label), "{label}: {y}");
            }
            for n in no {
                assert!(!said_as(Lang::French, &normalise(n), label), "{label}: {n}");
            }
        }
        // A cancel is a cancel whatever speech to text made of it.
        for c in ["Annulez.", "Annulé.", "Annuler ?", "annule", "Cancel it."] {
            assert!(is_cancel(Lang::French, c), "{c}");
        }
        assert!(!is_cancel(Lang::French, "annule la vidéo"));
    }

    /// On a step, an action said whole is pressed: its own buttons, its
    /// options, its form's submit (the values shown), Back and Cancel;
    /// several alike: none.
    #[test]
    fn a_step_exposes_its_actions_to_speech() {
        let mut s = Step::new(
            "x",
            "t",
            "t",
            Expect::Choice {
                options: vec![
                    Opt::new("start", "Commencer"),
                    Opt::new("later", "Plus tard"),
                ],
            },
        );
        s.body.push(
            crate::stage::protocol::Node::trusted("act-listen-0", "button")
                .prop("label", "Écouter la voix 1"),
        );
        s.body.push(
            crate::stage::protocol::Node::trusted("act-listen-1", "button")
                .prop("label", "Écouter la voix 2"),
        );
        let act = |t: &str| match match_action(&s, t, Lang::French) {
            Some(Spoken::Input(Input::Action(a))) => Some(format!("act {a}")),
            Some(Spoken::Input(Input::Choice(c))) => Some(format!("choice {c}")),
            Some(Spoken::Cancel) => Some("cancel".into()),
            Some(Spoken::Back) => Some("back".into()),
            _ => None,
        };
        assert_eq!(act("commence").as_deref(), Some("choice start"));
        assert_eq!(act("Plus tard.").as_deref(), Some("choice later"));
        assert_eq!(act("écoute la voix 2").as_deref(), Some("act listen-1"));
        assert_eq!(act("écoute"), None, "two listen buttons: ambiguous");
        assert_eq!(act("retour").as_deref(), Some("back"));
        assert_eq!(act("annulez").as_deref(), Some("cancel"));
        let f = Step::new(
            "f",
            "t",
            "t",
            Expect::Form {
                fields: vec![super::super::Field::text("name", "Nom").value("Marie")],
                submit: "Continuer".into(),
            },
        );
        assert!(matches!(
            match_action(&f, "continue", Lang::French),
            Some(Spoken::Input(Input::Form(m))) if m["name"] == "Marie"
        ));
    }

    /// Every action label the workflows show (their fixtures): said as it
    /// reads, it is pressed; a French label starting with a verb has its
    /// spoken forms too.
    #[test]
    fn every_visible_label_in_the_fixtures_can_be_said() {
        fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
            if v["type"] == "button"
                && let Some(l) = v["props"]["label"].as_str()
            {
                out.push(l.to_string());
            }
            if v["type"] == "choice"
                && let Some(opts) = v["props"]["options"].as_array()
            {
                for o in opts {
                    if let Some(l) = o["label"].as_str() {
                        out.push(l.to_string());
                    }
                }
            }
            if let Some(c) = v["children"].as_array() {
                for x in c {
                    walk(x, out);
                }
            }
        }
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stage_fixtures/server");
        let mut labels = Vec::new();
        let mut stack = vec![dir];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "json") {
                    let v: serde_json::Value =
                        serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
                    walk(&v["root"], &mut labels);
                }
            }
        }
        assert!(labels.len() > 20, "{labels:?}");
        for l in &labels {
            let n = normalise(l);
            let lex = cs_lang::lexicon(Lang::French);
            if n.is_empty() || lex.any_word(w::ACTION_NEGATIONS, &n) {
                continue;
            }
            assert!(said_as(Lang::French, &n, l), "{l}");
            let first = n.split(' ').next().unwrap_or("");
            if verb_forms(&lex, first).is_some() {
                assert!(action_forms(Lang::French, l).len() > 1, "{l}");
            }
        }
    }

    #[test]
    fn consent_is_never_matched() {
        let s = Step::new(
            "consent",
            "c",
            "c",
            Expect::Confirm {
                title: "t".into(),
                check: "x".into(),
                confirm: "Créer la voix".into(),
                cancel: "Annuler".into(),
                decline: false,
                alt: None,
            },
        );
        for t in [
            "oui",
            "je confirme",
            "créer la voix",
            "j'ai son autorisation",
            "confirm",
            "1",
        ] {
            assert!(match_spoken(&s, t, Lang::French).is_none(), "{t}");
        }
        assert!(
            matches!(
                match_spoken(&s, "annule", Lang::French),
                Some(Spoken::Cancel)
            ),
            "refusing is allowed"
        );
    }

    fn voices() -> Step {
        choice(vec![
            Opt::new("f", "Voix féminine (français)"),
            Opt::new("bob", "Bob"),
            Opt::new("m", "Voix masculine (français)"),
        ])
    }

    #[test]
    fn a_label_is_named_without_its_qualifier() {
        let s = voices();
        assert_eq!(picked(&s, "voix masculine").as_deref(), Some("m"));
        assert_eq!(picked(&s, "Voix masculine.").as_deref(), Some("m"));
        assert_eq!(
            picked(&s, "utilise la voix masculine").as_deref(),
            Some("m")
        );
        assert_eq!(
            picked(&s, "la voix féminine s'il te plaît").as_deref(),
            Some("f")
        );
        assert_eq!(picked(&s, "Bob").as_deref(), Some("bob"));
    }

    #[test]
    fn a_label_is_named_as_heard_when_one_option_alone_is_near() {
        let s = voices();
        // One word of the label, the other options without it.
        assert_eq!(picked(&s, "masculine").as_deref(), Some("m"));
        // Speech-to-text spellings.
        assert_eq!(picked(&s, "voix masculin").as_deref(), Some("m"));
        assert_eq!(
            picked(&s, "Bop").as_deref(),
            None,
            "three letters: no allowance"
        );
        let named = choice(vec![
            Opt::new("a", "Alice Taylor"),
            Opt::new("c", "Carol Miller"),
        ]);
        assert_eq!(picked(&named, "Alyce Taylor").as_deref(), Some("a"));
    }

    #[test]
    fn several_options_as_near_or_none_name_nothing() {
        let s = voices();
        // Both voices hold the word: the step stays.
        assert_eq!(picked(&s, "voix"), None);
        assert_eq!(picked(&s, "la voix"), None);
        // An article alone, a negation, a long request: nothing.
        let modes = modes();
        assert_eq!(picked(&modes, "le"), None);
        assert_eq!(picked(&s, "pas la voix masculine"), None);
        assert_eq!(
            picked(
                &s,
                "je voudrais que tu répondes avec une voix plutôt grave et masculine"
            ),
            None
        );
        assert_eq!(picked(&s, "Carol"), None);
    }

    #[test]
    fn a_confirm_is_never_answered_by_naming_it() {
        let s = Step::new(
            "c",
            "q",
            "q",
            Expect::Confirm {
                title: "t".into(),
                check: "x".into(),
                confirm: "Créer la voix".into(),
                cancel: "Annuler".into(),
                decline: false,
                alt: None,
            },
        );
        assert!(!matches!(
            match_spoken(&s, "créer la voix", Lang::French),
            Some(Spoken::Input(Input::Choice(_)))
        ));
        assert!(!matches!(
            match_spoken(&s, "créer", Lang::French),
            Some(Spoken::Input(Input::Choice(_)))
        ));
    }

    #[test]
    fn visible_controls_ok_range_list_items_and_disabled_buttons() {
        let empty = || Expect::Choice {
            options: Vec::new(),
        };
        // OK (`can_finish`).
        let mut s = Step::new("x", "t", "t", empty());
        s.can_finish = true;
        assert!(matches!(
            match_action(&s, "ok", Lang::French),
            Some(Spoken::Input(Input::Action(a))) if a == super::super::DONE_ACTION
        ));

        // Range `use_label` button.
        let r = Step::new(
            "r",
            "t",
            "t",
            Expect::Range {
                source_id: "src".into(),
                duration_secs: 30.0,
                start: 2.0,
                end: 10.0,
                min_secs: 3.0,
                max_secs: 20.0,
                use_label: "Utiliser cet extrait".into(),
            },
        );
        assert!(matches!(
            match_action(&r, "utiliser cet extrait", Lang::French),
            Some(Spoken::Input(Input::Range(a, b))) if (a - 2.0).abs() < 1e-6 && (b - 10.0).abs() < 1e-6
        ));

        // Disabled `act-*` button is skipped; exact match with negation word passes.
        let mut d = Step::new("d", "t", "t", empty());
        d.after.push(
            crate::stage::protocol::Node::trusted("act-blocked", "button")
                .prop("label", "Valider")
                .prop("disabled", true),
        );
        d.after.push(
            crate::stage::protocol::Node::trusted("act-skip", "button")
                .prop("label", "Ne pas enregistrer"),
        );
        assert!(match_action(&d, "valider", Lang::French).is_none());
        assert!(matches!(
            match_action(&d, "ne pas enregistrer", Lang::French),
            Some(Spoken::Input(Input::Action(a))) if a == "skip"
        ));

        // Unique list item action is pressed; duplicate list action labels stay ambiguous.
        let mut l = Step::new("l", "t", "t", empty());
        l.body.push(
            crate::stage::protocol::Node::trusted("act-items", "list").prop(
                "items",
                serde_json::json!([
                    {"id": "a", "title": "A", "actions": [
                        {"id": "open", "label": "Ouvrir"},
                        {"id": "del", "label": "Supprimer"}
                    ]},
                    {"id": "b", "title": "B", "actions": [
                        {"id": "del", "label": "Supprimer"}
                    ]}
                ]),
            ),
        );
        assert!(matches!(
            match_action(&l, "ouvrir", Lang::French),
            Some(Spoken::Input(Input::Action(a))) if a == "open-a"
        ));
        assert!(match_action(&l, "supprimer", Lang::French).is_none());
    }
}
