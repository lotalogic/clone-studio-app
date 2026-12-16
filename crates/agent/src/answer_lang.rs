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

//! The language of what the assistant is about to say. Pure and small: scripts
//! for zh, ja, ko, ar, he; stop words for the Latin-script languages (fr, en,
//! de, es, it, pt, nl). No crate, no model, no network.
//!
//! [`AnswerLanguage`] decides once per answer, on its first sentences
//! long enough, and keeps the previous answer's language for what is too
//! short to tell ("OK.", a name, a number): the voice never flips mid
//! answer, and a French sentence quoting an English title stays French
//! (the stop words of the sentence as a whole decide).

/// The languages told apart (the app's twelve).
pub const LANGUAGES: [&str; 12] = [
    "fr", "en", "de", "es", "it", "pt", "nl", "zh", "ja", "ko", "ar", "he",
];

// The small words that tell the Latin-script languages apart are in each
// language's `answer_language.toml` (compared in lower case, accents kept).

/// The language of `text` and how sure: `None` when nothing can tell (too
/// short, no known word, digits and names).
pub fn detect(text: &str) -> Option<(&'static str, f32)> {
    let (mut han, mut kana, mut hangul, mut arabic, mut hebrew, mut letters) = (0, 0, 0, 0, 0, 0);
    for c in text.chars() {
        match c as u32 {
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            0x3040..=0x30FF => kana += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF => hangul += 1,
            0x0600..=0x06FF => arabic += 1,
            0x0590..=0x05FF => hebrew += 1,
            _ if c.is_alphabetic() => letters += 1,
            _ => {}
        }
    }
    let script = [
        ("ja", kana + if kana > 0 { han } else { 0 }),
        ("zh", if kana == 0 { han } else { 0 }),
        ("ko", hangul),
        ("ar", arabic),
        ("he", hebrew),
    ];
    if let Some((l, n)) = script.iter().max_by_key(|(_, n)| *n)
        && *n >= 4
        && *n * 2 > letters
    {
        return Some((l, 0.95));
    }
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 3 {
        return None;
    }
    let mut best = ("", 0usize);
    let mut second = 0usize;
    for lang in cs_lang::Lang::all() {
        let stop = cs_lang::own_forms(lang, cs_lang::lex::answer_language::MARKERS);
        if stop.is_empty() {
            continue;
        }
        let n = words
            .iter()
            .filter(|w| stop.iter().any(|s| s.to_lowercase() == **w))
            .count();
        let lang = lang.code();
        if n > best.1 {
            second = best.1;
            best = (lang, n);
        } else if n > second {
            second = n;
        }
    }
    if best.1 < 2 || best.1 <= second {
        return None;
    }
    // How far ahead of the runner-up, and how much of the text it covers.
    let margin = (best.1 - second) as f32 / best.1 as f32;
    let cover = best.1 as f32 / words.len() as f32;
    Some((best.0, (0.5 * margin + cover).min(1.0)))
}

/// Confident enough to decide an answer's language.
pub const CONFIDENT: f32 = 0.45;

/// The language of the answers, decided once per answer, sticky between
/// them.
#[derive(Debug, Clone, Default)]
pub struct AnswerLanguage {
    /// The previous answer's language (kept for what cannot be told).
    previous: Option<&'static str>,
    /// This answer's text so far, and its decision once made.
    text: String,
    decided: Option<&'static str>,
    /// The decision came from the text itself (not kept from before).
    confident: bool,
}

impl AnswerLanguage {
    pub fn new(start: Option<&'static str>) -> Self {
        Self {
            previous: start,
            ..Self::default()
        }
    }

    /// A new answer begins.
    pub fn begin(&mut self) {
        if let Some(d) = self.decided {
            self.previous = Some(d);
        }
        self.text.clear();
        self.decided = None;
        self.confident = false;
    }

    /// One more sentence of the answer: its language (decided now if it can
    /// be; until then the previous answer's).
    pub fn sentence(&mut self, s: &str) -> Option<&'static str> {
        if self.decided.is_none() {
            self.text.push(' ');
            self.text.push_str(s);
            if let Some((l, c)) = detect(&self.text)
                && c >= CONFIDENT
            {
                self.decided = Some(l);
                self.confident = true;
            } else if self.text.chars().count() > 160 {
                // Long and still unclear: what it was.
                self.decided = self.previous;
            }
        }
        self.decided.or(self.previous)
    }

    /// The language was told by this answer's own words.
    pub fn confident(&self) -> bool {
        self.confident
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_twelve_languages_are_told_apart() {
        for (want, text) in [
            (
                "fr",
                "Bonjour, je vous écoute. Que voulez-vous faire avec cette voix ?",
            ),
            (
                "en",
                "Hello, I am listening. What would you like to do with this voice?",
            ),
            (
                "de",
                "Hallo, ich höre zu. Was möchten Sie mit der Stimme machen?",
            ),
            (
                "es",
                "Hola, le escucho. ¿Qué quiere hacer con la voz de su amigo?",
            ),
            (
                "it",
                "Ciao, ti ascolto. Che cosa vuoi fare con la voce di questo amico?",
            ),
            (
                "pt",
                "Olá, estou a ouvir. O que você quer fazer com a voz do seu amigo?",
            ),
            (
                "nl",
                "Hallo, ik luister. Wat wil je met de stem van je vriend doen?",
            ),
            ("zh", "你好，我在听。你想用这个声音做什么？"),
            ("ja", "こんにちは、聞いています。この声で何をしますか？"),
            ("ko", "안녕하세요, 듣고 있어요. 이 목소리로 무엇을 할까요?"),
            ("ar", "مرحبا، أنا أستمع. ماذا تريد أن تفعل بهذا الصوت؟"),
            ("he", "שלום, אני מקשיב. מה תרצה לעשות עם הקול הזה?"),
        ] {
            let got = detect(text);
            assert_eq!(got.map(|g| g.0), Some(want), "{text}: {got:?}");
            assert!(got.unwrap().1 >= CONFIDENT, "{text}: {got:?}");
        }
    }

    #[test]
    fn short_or_ambiguous_answers_keep_the_previous_language() {
        for t in ["OK.", "Alice.", "42", "Kokoro, OmniVoice.", "Done!"] {
            assert!(detect(t).is_none_or(|(_, c)| c < CONFIDENT), "{t}");
        }
        let mut a = AnswerLanguage::new(Some("fr"));
        a.begin();
        assert_eq!(a.sentence("OK."), Some("fr"));
        assert!(!a.confident());
        a.begin();
        assert_eq!(
            a.sentence("Sure, here is what I found for you."),
            Some("en")
        );
        assert!(a.confident());
        // Decided once: a French sentence later in the same answer does not
        // flip it.
        assert_eq!(
            a.sentence("C'est la version française du titre."),
            Some("en")
        );
        // The next short answer keeps English.
        a.begin();
        assert_eq!(a.sentence("Yes."), Some("en"));
    }

    #[test]
    fn a_quote_keeps_the_sentences_language() {
        let t = "Je lance « The Dark Side of the Moon » de Pink Floyd pour vous.";
        assert_eq!(detect(t).map(|d| d.0), Some("fr"), "{:?}", detect(t));
    }
}
