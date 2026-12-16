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

//! Recognition: what a concept, a number or a pattern looks like in one
//! language's words (and English's, always accepted too). Every comparison
//! is on folded tokens ([`crate::fold`]): case, accents and punctuation do
//! not count, Chinese and Japanese characters are tokens of their own, and
//! a language's clitics (`[matching] prefixes`, `suffixes`) may stick to a
//! word ("والميكروفون" is "ميكروفون" with "و" and "ال").

use std::collections::HashMap;

use crate::fold::{Token, fold, tokens};
use crate::{Concept, Lang, LangData, Pattern};

/// One form: its folded tokens.
type Form = Vec<String>;

#[derive(Debug, Clone)]
pub(crate) enum Piece {
    Word(String),
    /// A named slot: one word or more.
    Slot(String),
    /// `{_}`: any words, or none.
    Any,
}

/// The lexicon of one language, English's forms after its own.
#[derive(Debug)]
pub struct Lexicon {
    lang: Lang,
    prefixes: Vec<String>,
    suffixes: Vec<String>,
    forms: HashMap<String, Vec<Form>>,
    folded: HashMap<String, Vec<String>>,
    patterns: HashMap<String, Vec<Vec<Piece>>>,
    numbers: Vec<(u64, Form)>,
    ordinals: Vec<(u64, Form)>,
    last: Vec<Form>,
    half: Vec<Form>,
    and: Vec<String>,
    inner_and: Vec<String>,
    ten: Vec<String>,
}

/// What a pattern's slots took, from the original text (its case and
/// accents kept), by slot name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Captures {
    pub slots: Vec<(String, String)>,
}

impl Captures {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.slots
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

fn form(s: &str) -> Form {
    tokens(s).into_iter().map(|t| t.folded).collect()
}

/// A pattern's pieces, or why it does not compile.
pub(crate) fn compile(p: &str) -> Result<Vec<Piece>, String> {
    let mut out = Vec::new();
    let mut rest = p;
    while let Some(i) = rest.find('{') {
        out.extend(form(&rest[..i]).into_iter().map(Piece::Word));
        let after = &rest[i + 1..];
        let close = after
            .find('}')
            .ok_or_else(|| format!("{p:?}: a {{ without }}"))?;
        let name = &after[..close];
        if name == "_" {
            out.push(Piece::Any);
        } else if !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            out.push(Piece::Slot(name.to_string()));
        } else {
            return Err(format!("{p:?}: {{{name}}} is not a slot name"));
        }
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        return Err(format!("{p:?}: a }} without {{"));
    }
    out.extend(form(rest).into_iter().map(Piece::Word));
    if out.is_empty() {
        return Err(format!("{p:?}: empty"));
    }
    for w in out.windows(2) {
        if matches!(
            w,
            [Piece::Slot(_) | Piece::Any, Piece::Slot(_) | Piece::Any]
        ) {
            return Err(format!(
                "{p:?}: two slots side by side cannot be told apart"
            ));
        }
    }
    Ok(out)
}

impl Lexicon {
    pub(crate) fn build(lang: Lang, own: &LangData, en: &LangData) -> Self {
        let sources: Vec<&LangData> = if lang == Lang::English {
            vec![own]
        } else {
            vec![own, en]
        };
        Self::from_sources(lang, own, &sources)
    }

    /// Every language's forms at once, no clitics: for what is the same
    /// whatever the language spoken (polite words at the ends of an
    /// utterance, what speech to text invents on silence).
    pub(crate) fn universal(all: &[LangData]) -> Self {
        let sources: Vec<&LangData> = all.iter().collect();
        Self::from_sources(Lang::English, &LangData::default(), &sources)
    }

    fn from_sources(lang: Lang, own: &LangData, sources: &[&LangData]) -> Self {
        let mut forms: HashMap<String, Vec<Form>> = HashMap::new();
        let mut folded: HashMap<String, Vec<String>> = HashMap::new();
        let mut patterns: HashMap<String, Vec<Vec<Piece>>> = HashMap::new();
        let mut numbers = Vec::new();
        let mut ordinals = Vec::new();
        let (mut last, mut half) = (Vec::new(), Vec::new());
        let (mut and, mut inner_and, mut ten) = (Vec::new(), Vec::new(), Vec::new());
        for d in sources {
            for (k, list) in &d.lexicon {
                let f = forms.entry(k.clone()).or_default();
                let s = folded.entry(k.clone()).or_default();
                for raw in list {
                    let x = form(raw);
                    if !x.is_empty() && !f.contains(&x) {
                        s.push(x.join(" "));
                        f.push(x);
                    }
                }
            }
            for (k, list) in &d.patterns {
                let p = patterns.entry(k.clone()).or_default();
                // Checked by the checker; a bad one is left out here.
                p.extend(list.iter().filter_map(|x| compile(x).ok()));
            }
            let n = &d.numbers;
            for (v, fs) in &n.words {
                numbers.extend(fs.iter().map(|f| (*v, form(f))));
            }
            for (v, fs) in &n.ordinals {
                ordinals.extend(fs.iter().map(|f| (*v, form(f))));
            }
            last.extend(n.last.iter().map(|f| form(f)));
            half.extend(n.half.iter().map(|f| form(f)));
            and.extend(n.and.iter().map(|f| fold(f)));
            inner_and.extend(n.inner_and.iter().map(|f| fold(f)));
            ten.extend(n.ten.iter().map(|f| fold(f)));
        }
        // Longest forms first: "quatre vingt" before "quatre".
        numbers.sort_by_key(|(_, f)| std::cmp::Reverse(f.len()));
        ordinals.sort_by_key(|(_, f)| std::cmp::Reverse(f.len()));
        Self {
            lang,
            prefixes: own.matching.prefixes.iter().map(|p| fold(p)).collect(),
            suffixes: own.matching.suffixes.iter().map(|p| fold(p)).collect(),
            forms,
            folded,
            patterns,
            numbers,
            ordinals,
            last,
            half,
            and,
            inner_and,
            ten,
        }
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// The folded forms of `c`: its language's, then English's.
    pub fn forms(&self, c: Concept) -> &[String] {
        self.folded.get(c.0).map(Vec::as_slice).unwrap_or(&[])
    }

    fn token_forms(&self, c: Concept) -> &[Form] {
        self.forms.get(c.0).map(Vec::as_slice).unwrap_or(&[])
    }

    /// One token of the text is the word `w` of a form, clitics aside.
    pub fn word_eq(&self, t: &str, w: &str) -> bool {
        if t == w {
            return true;
        }
        self.prefixes
            .iter()
            .any(|p| t.strip_prefix(p.as_str()) == Some(w))
            || self
                .suffixes
                .iter()
                .any(|s| t.strip_suffix(s.as_str()) == Some(w))
            || self.prefixes.iter().any(|p| {
                t.strip_prefix(p.as_str()).is_some_and(|r| {
                    self.suffixes
                        .iter()
                        .any(|s| r.strip_suffix(s.as_str()) == Some(w))
                })
            })
    }

    fn seq_at(&self, toks: &[&str], i: usize, f: &[String]) -> bool {
        f.len() <= toks.len().saturating_sub(i)
            && f.iter().zip(&toks[i..]).all(|(w, t)| self.word_eq(t, w))
    }

    /// The longest form of `c` at `toks[i]` (folded words): how many words
    /// it takes.
    pub fn starts_at(&self, c: Concept, toks: &[&str], i: usize) -> Option<usize> {
        self.token_forms(c)
            .iter()
            .filter(|f| self.seq_at(toks, i, f))
            .map(Vec::len)
            .max()
    }

    /// The whole text is a form of `c`.
    pub fn is(&self, c: Concept, text: &str) -> bool {
        let t = fold(text);
        let toks: Vec<&str> = t.split_whitespace().collect();
        self.token_forms(c)
            .iter()
            .any(|f| f.len() == toks.len() && self.seq_at(&toks, 0, f))
    }

    /// A form of `c` appears in the text, as whole words.
    pub fn has(&self, c: Concept, text: &str) -> bool {
        self.find(c, text).is_some()
    }

    /// Where the longest form of `c` first appears in the text: its range
    /// of tokens (the text's folded words).
    pub fn find(&self, c: Concept, text: &str) -> Option<(usize, usize)> {
        let t = fold(text);
        let toks: Vec<&str> = t.split_whitespace().collect();
        let mut best: Option<(usize, usize)> = None;
        for f in self.token_forms(c) {
            if let Some(i) = (0..toks.len()).find(|i| self.seq_at(&toks, *i, f)) {
                let better = match best {
                    None => true,
                    Some((s, e)) => f.len() > e - s || (f.len() == e - s && i < s),
                };
                if better {
                    best = Some((i, i + f.len()));
                }
            }
        }
        best
    }

    /// The single word `w` (folded) is a one-word form of `c`.
    pub fn word(&self, c: Concept, w: &str) -> bool {
        self.token_forms(c)
            .iter()
            .any(|f| f.len() == 1 && self.word_eq(w, &f[0]))
    }

    /// One of the text's words is a one-word form of `c`.
    pub fn any_word(&self, c: Concept, text: &str) -> bool {
        fold(text).split_whitespace().any(|w| self.word(c, w))
    }

    /// The text without a form of `c` at its start (folded), if it starts
    /// with one; the longest form is taken.
    pub fn strip_start(&self, c: Concept, text: &str) -> Option<String> {
        let t = fold(text);
        let toks: Vec<&str> = t.split_whitespace().collect();
        let n = self
            .token_forms(c)
            .iter()
            .filter(|f| self.seq_at(&toks, 0, f))
            .map(Vec::len)
            .max()?;
        Some(toks[n..].join(" "))
    }

    /// The text without a form of `c` at its end (folded).
    pub fn strip_end(&self, c: Concept, text: &str) -> Option<String> {
        let t = fold(text);
        let toks: Vec<&str> = t.split_whitespace().collect();
        let n = self
            .token_forms(c)
            .iter()
            .filter(|f| f.len() <= toks.len() && self.seq_at(&toks, toks.len() - f.len(), f))
            .map(Vec::len)
            .max()?;
        Some(toks[..toks.len() - n].join(" "))
    }

    // --------------------------------------------------------- numbers

    /// A number said at `toks[i]` (folded words): digits, a word ("deux",
    /// "quatre vingt"), tens and units with or without the language's "and"
    /// ("vingt et un", "twenty one"), one word units first
    /// ("einundzwanzig"), or ten as a multiplier ("二十一"). Returns it and
    /// the words it took.
    pub fn number_at(&self, toks: &[&str], i: usize) -> Option<(u64, usize)> {
        let first = *toks.get(i)?;
        if first.chars().all(|c| c.is_ascii_digit()) {
            return first.parse().ok().map(|v| (v, 1));
        }
        // Ten as a multiplier: [a] 十 [b].
        if !self.ten.is_empty() {
            let is_ten = |k: usize| toks.get(k).is_some_and(|t| self.ten.iter().any(|x| x == t));
            let unit = |k: usize| self.small_at(toks, k).filter(|(v, n)| *v < 10 && *n == 1);
            let (a, k) = match unit(i) {
                Some((a, _)) if is_ten(i + 1) => (a, i + 1),
                _ if is_ten(i) => (1, i),
                _ => (0, usize::MAX),
            };
            if k != usize::MAX {
                let (b, used) = unit(k + 1).map(|(b, _)| (b, 1)).unwrap_or((0, 0));
                return Some((a * 10 + b, k + 1 + used - i));
            }
        }
        if let Some((v, used)) = self.small_at(toks, i) {
            // Tens followed by units.
            if v >= 20 && v % 10 == 0 && v < 100 {
                let mut k = i + used;
                if toks.get(k).is_some_and(|t| self.and.iter().any(|a| a == t)) {
                    k += 1;
                }
                if let Some((u, n)) = self.small_at(toks, k)
                    && u > 0
                    && u < 20
                    && !toks[k].chars().all(|c| c.is_ascii_digit())
                {
                    return Some((v + u, k + n - i));
                }
            }
            return Some((v, used));
        }
        // Units and tens in one word, at any of its joiners
        // ("eenentwintig": "een" "en" "twintig", not the "en" of "een").
        for j in &self.inner_and {
            for (at, _) in first.match_indices(j.as_str()) {
                let (a, b) = (&first[..at], &first[at + j.len()..]);
                if let (Some((u, 1)), Some((t, 1))) =
                    (self.small_at(&[a], 0), self.small_at(&[b], 0))
                    && u < 10
                    && t >= 20
                    && t % 10 == 0
                {
                    return Some((t + u, 1));
                }
            }
        }
        None
    }

    /// A number word (or words) at `toks[i]`, longest form first.
    fn small_at(&self, toks: &[&str], i: usize) -> Option<(u64, usize)> {
        self.numbers
            .iter()
            .find(|(_, f)| self.seq_at(toks, i, f))
            .map(|(v, f)| (*v, f.len()))
    }

    /// The whole text is a number.
    pub fn number(&self, text: &str) -> Option<u64> {
        let t = fold(text);
        let toks: Vec<&str> = t.split_whitespace().collect();
        self.number_at(&toks, 0)
            .filter(|(_, used)| *used == toks.len())
            .map(|(v, _)| v)
    }

    /// An ordinal at `toks[i]` ("le deuxième" → 2 at "deuxieme", "第二"):
    /// its value (1-based) and the words it took.
    pub fn ordinal_at(&self, toks: &[&str], i: usize) -> Option<(u64, usize)> {
        self.ordinals
            .iter()
            .find(|(_, f)| self.seq_at(toks, i, f))
            .map(|(v, f)| (*v, f.len()))
    }

    /// The word is an ordinal (1-based).
    pub fn ordinal(&self, w: &str) -> Option<u64> {
        self.ordinal_at(&[w], 0)
            .filter(|(_, n)| *n == 1)
            .map(|(v, _)| v)
    }

    /// "last" at `toks[i]`: the words it took.
    pub fn last_at(&self, toks: &[&str], i: usize) -> Option<usize> {
        self.last
            .iter()
            .filter(|f| self.seq_at(toks, i, f))
            .map(Vec::len)
            .max()
    }

    /// The word means "last".
    pub fn is_last(&self, w: &str) -> bool {
        self.last_at(&[w], 0) == Some(1)
    }

    /// "half" at `toks[i]`: the words it took.
    pub fn half_at(&self, toks: &[&str], i: usize) -> Option<usize> {
        self.half
            .iter()
            .filter(|f| self.seq_at(toks, i, f))
            .map(Vec::len)
            .max()
    }

    /// The language's words joining tens and units ("et", "and").
    pub fn is_and(&self, w: &str) -> bool {
        self.and.iter().any(|a| a == w)
    }

    // --------------------------------------------------------- patterns

    /// The first alternative of `p` the whole text fits, and what its slots
    /// took (from the original text).
    pub fn pattern(&self, p: Pattern, text: &str) -> Option<Captures> {
        let toks = tokens(text);
        for alt in self.patterns.get(p.0)? {
            let mut caps = Vec::new();
            if self.fit(alt, &toks, 0, 0, &mut caps) {
                return Some(Captures {
                    slots: caps
                        .into_iter()
                        .map(|(name, s, e)| {
                            let text = if s < e {
                                text[toks[s].start..toks[e - 1].end].to_string()
                            } else {
                                String::new()
                            };
                            (name, text)
                        })
                        .collect(),
                });
            }
        }
        None
    }

    fn fit(
        &self,
        pieces: &[Piece],
        toks: &[Token],
        pi: usize,
        ti: usize,
        caps: &mut Vec<(String, usize, usize)>,
    ) -> bool {
        let Some(piece) = pieces.get(pi) else {
            return ti == toks.len();
        };
        match piece {
            Piece::Word(w) => {
                ti < toks.len()
                    && self.word_eq(&toks[ti].folded, w)
                    && self.fit(pieces, toks, pi + 1, ti + 1, caps)
            }
            Piece::Slot(_) | Piece::Any => {
                let min = usize::from(matches!(piece, Piece::Slot(_)));
                for end in (ti + min)..=toks.len() {
                    let mark = caps.len();
                    if let Piece::Slot(n) = piece {
                        caps.push((n.clone(), ti, end));
                    }
                    if self.fit(pieces, toks, pi + 1, end, caps) {
                        return true;
                    }
                    caps.truncate(mark);
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LangData, Matching, Numbers};
    use std::collections::BTreeMap;

    fn lex(
        lexicon: &[(&str, &[&str])],
        patterns: &[(&str, &[&str])],
        numbers: Numbers,
        matching: Matching,
    ) -> Lexicon {
        let d = LangData {
            lexicon: lexicon
                .iter()
                .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
                .collect(),
            patterns: patterns
                .iter()
                .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
                .collect(),
            numbers,
            matching,
            ..Default::default()
        };
        Lexicon::build(Lang::English, &d, &LangData::default())
    }

    fn nums(words: &[(u64, &[&str])]) -> Numbers {
        Numbers {
            words: words
                .iter()
                .map(|(v, f)| (*v, f.iter().map(|s| s.to_string()).collect()))
                .collect::<BTreeMap<_, _>>(),
            and: vec!["et".into(), "and".into()],
            ..Default::default()
        }
    }

    #[test]
    fn concepts_whole_contained_and_stripped() {
        let l = lex(
            &[
                ("c.cancel", &["annule", "laisse tomber", "取消"]),
                ("c.polite", &["s'il te plaît"]),
            ],
            &[],
            Numbers::default(),
            Matching::default(),
        );
        let c = Concept("c.cancel");
        assert!(l.is(c, "Annule !"));
        assert!(l.is(c, "Laisse tomber."));
        assert!(!l.is(c, "annule la vidéo"));
        assert!(l.has(c, "bon, laisse tomber alors"));
        assert!(!l.has(c, "laisses tomber"));
        assert!(l.is(c, "取消。"));
        assert!(l.has(c, "那就取消吧"));
        assert_eq!(
            l.strip_end(Concept("c.polite"), "Annule, s'il te plaît")
                .as_deref(),
            Some("annule")
        );
        assert_eq!(l.find(c, "oui laisse tomber"), Some((1, 3)));
        assert_eq!(l.starts_at(c, &["oui", "laisse", "tomber"], 1), Some(2));
        assert_eq!(l.starts_at(c, &["oui", "laisse", "tomber"], 0), None);
    }

    #[test]
    fn clitics_stick_to_words() {
        let l = lex(
            &[("c.mic", &["ميكروفون"])],
            &[],
            Numbers::default(),
            Matching {
                prefixes: vec!["و".into(), "ال".into(), "وال".into()],
                suffixes: vec![],
            },
        );
        assert!(l.has(Concept("c.mic"), "غيّر والميكروفون"));
        assert!(l.is(Concept("c.mic"), "الميكروفون"));
        let k = lex(
            &[("c.mic", &["마이크"])],
            &[],
            Numbers::default(),
            Matching {
                prefixes: vec![],
                suffixes: vec!["를".into(), "로".into()],
            },
        );
        assert!(k.has(Concept("c.mic"), "마이크를 바꿔"));
    }

    #[test]
    fn numbers_in_words_and_digits() {
        let l = lex(
            &[],
            &[],
            nums(&[
                (1, &["un", "une"]),
                (2, &["deux"]),
                (4, &["quatre"]),
                (11, &["onze"]),
                (17, &["dix sept"]),
                (20, &["vingt"]),
                (60, &["soixante"]),
                (80, &["quatre vingt", "quatre vingts"]),
            ]),
            Matching::default(),
        );
        assert_eq!(l.number("42"), Some(42));
        assert_eq!(l.number("vingt et un"), Some(21));
        assert_eq!(l.number("vingt deux"), Some(22));
        assert_eq!(l.number("soixante et onze"), Some(71));
        assert_eq!(l.number("quatre-vingt"), Some(80));
        assert_eq!(l.number("quatre vingt dix sept"), Some(97));
        assert_eq!(l.number("dix sept"), Some(17));
        assert_eq!(l.number("vingt chats"), None);
        let mut de = nums(&[(1, &["ein", "eins"]), (2, &["zwei"]), (20, &["zwanzig"])]);
        de.inner_and = vec!["und".into()];
        let de = lex(&[], &[], de, Matching::default());
        assert_eq!(de.number("einundzwanzig"), Some(21));
        assert_eq!(de.number("zwanzig"), Some(20));
        let mut nl = nums(&[(1, &["een"]), (7, &["zeven"]), (20, &["twintig"])]);
        nl.inner_and = vec!["en".into()];
        let nl = lex(&[], &[], nl, Matching::default());
        assert_eq!(nl.number("eenentwintig"), Some(21));
        assert_eq!(nl.number("zevenentwintig"), Some(27));
        let mut zh = nums(&[(1, &["一"]), (2, &["二"]), (3, &["三"])]);
        zh.ten = vec!["十".into()];
        let zh = lex(&[], &[], zh, Matching::default());
        assert_eq!(zh.number("二十一"), Some(21));
        assert_eq!(zh.number("十三"), Some(13));
        assert_eq!(zh.number("三十"), Some(30));
        assert_eq!(zh.number("二"), Some(2));
    }

    #[test]
    fn patterns_take_their_slots_from_the_original_text() {
        let l = lex(
            &[],
            &[(
                "p.name",
                &[
                    "je m'appelle {name}",
                    "mon nom est {name}",
                    "{_} c'est {name}",
                    "我叫{name}",
                ],
            )],
            Numbers::default(),
            Matching::default(),
        );
        let p = Pattern("p.name");
        assert_eq!(
            l.pattern(p, "Je m'appelle Céline Dion.")
                .unwrap()
                .get("name"),
            Some("Céline Dion")
        );
        assert_eq!(
            l.pattern(p, "bon alors c'est Zoé").unwrap().get("name"),
            Some("Zoé")
        );
        assert_eq!(
            l.pattern(p, "我叫张三。").unwrap().get("name"),
            Some("张三")
        );
        assert!(l.pattern(p, "je m'appelle").is_none());
        assert!(compile("{a}{b}").is_err());
        assert!(compile("x {Name}").is_err());
        assert!(compile("x {name").is_err());
    }
}
