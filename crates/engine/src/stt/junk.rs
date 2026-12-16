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

//! Telling a real utterance from what speech-to-text makes of silence and
//! noise, before anything acts on it (the assistant must not answer a
//! cough; the trials showed noise once triggered a real action).
//!
//! Measured on this app's own takes: Whisper writes "Sous-titrage Société
//! Radio-Canada" (and other subtitle credits, "Merci.", "Merci d'avoir
//! regardé…") on silence or a click; Parakeet returns nothing. The lists are
//! kept small on purpose: each entry is a phrase seen in the wild, not a
//! guess, and a phrase a person might really say to the assistant ("Merci")
//! is only rejected without evidence of speech.

/// What the transcript of an utterance is worth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Utterance {
    /// Worth acting on; the text as transcribed, trimmed.
    Usable(String),
    /// Rejected, and why.
    Junk(Junk),
}

/// `HandsFreeRejection` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Junk {
    /// Nothing, punctuation, an annotation ("[BLANK_AUDIO]"), or a single
    /// letter or digit.
    Empty,
    /// Only hesitation sounds ("euh", "hmm").
    Filler,
    /// A phrase speech-to-text produces on silence or noise.
    Hallucination,
}

/// Voiced audio (seconds) under which a two-letter answer ("No", "OK") or a
/// phrase from [`WEAK`] is not believed. "Oui" or "Merci" said for real is
/// 0.3 to 0.5 s of voice; a click or a breath scores far less with Silero.
pub const MIN_VOICED_FOR_SHORT_SECS: f32 = 0.25;

// The credits, weak phrases and fillers are words: they are in the
// language files (`files/<code>/speech.toml`), every language's at once,
// since what speech to text invents does not depend on the language the
// user chose.
use cs_lang::lex::speech as w;

/// The transcript with nothing but words: `[BLANK_AUDIO]`, `(silence)` and
/// the like make a transcript empty; words around an annotation keep the
/// whole text. Trimmed.
pub fn usable_transcript(raw: &str) -> String {
    let text = raw.trim();
    let mut depth = 0usize;
    let has_words = text.chars().any(|c| {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && c.is_alphanumeric()
    });
    if has_words {
        text.to_string()
    } else {
        String::new()
    }
}

/// Lower case, accents off, everything but letters and digits a single
/// space: "Sous-titrage Société Radio-Canada." → "sous titrage societe radio canada".
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = fold_accent(c);
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim_end().to_string()
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ÿ' => 'y',
        c => c,
    }
}

/// Judges the transcript of one utterance. `voiced_secs` is the voice the
/// detector heard in it (`None` when no detector ran, as in push to talk,
/// where the user said when they spoke: short answers are then believed).
pub fn judge(raw: &str, voiced_secs: Option<f32>) -> Utterance {
    let text = usable_transcript(raw);
    let norm = normalise(&text);
    let chars = norm.chars().filter(|c| !c.is_whitespace()).count();
    let heard = voiced_secs.is_none_or(|v| v >= MIN_VOICED_FOR_SHORT_SECS);
    if chars == 0 || chars == 1 {
        return Utterance::Junk(Junk::Empty);
    }
    let lex = cs_lang::universal();
    if lex
        .forms(w::CREDITS)
        .iter()
        .any(|p| norm.starts_with(p.as_str()))
        || lex
            .forms(w::CREDIT_MARKS)
            .iter()
            .any(|p| norm.contains(p.as_str()))
    {
        return Utterance::Junk(Junk::Hallucination);
    }
    if norm.split(' ').all(|x| lex.word(w::FILLERS, x)) {
        return Utterance::Junk(Junk::Filler);
    }
    if !heard && (chars == 2 || lex.is(w::WEAK, &norm)) {
        return Utterance::Junk(if chars == 2 {
            Junk::Empty
        } else {
            Junk::Hallucination
        });
    }
    Utterance::Usable(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usable(raw: &str, voiced: Option<f32>) -> bool {
        matches!(judge(raw, voiced), Utterance::Usable(_))
    }

    #[test]
    fn annotations_and_punctuation_are_empty() {
        for nothing in [
            "",
            "   ",
            "\n\t",
            "...",
            " … ",
            "?!",
            "- -",
            "[BLANK_AUDIO]",
            " (silence) ",
            "[Musique] ...",
            "a",
            "7.",
        ] {
            assert_eq!(
                judge(nothing, Some(2.0)),
                Utterance::Junk(Junk::Empty),
                "{nothing:?}"
            );
        }
        assert_eq!(usable_transcript("  Bonjour.  "), "Bonjour.");
        assert_eq!(
            usable_transcript("[rires] Bon, on y va."),
            "[rires] Bon, on y va."
        );
    }

    #[test]
    fn subtitle_credits_are_always_rejected() {
        for h in [
            "Sous-titrage Société Radio-Canada",
            "Sous-titrage ST' 501",
            "Sous-titres réalisés par la communauté d'Amara.org",
            "Merci d'avoir regardé cette vidéo !",
            "Thanks for watching!",
            "Thank you for watching.",
            "Subtitles by the Amara.org community",
        ] {
            assert_eq!(
                judge(h, Some(3.0)),
                Utterance::Junk(Junk::Hallucination),
                "{h}"
            );
            assert_eq!(judge(h, None), Utterance::Junk(Junk::Hallucination));
        }
        // The words alone, inside a real request, are fine.
        assert!(usable("Mets Radio-Canada.", Some(1.0)));
        assert!(usable("Dis merci à Paul de ma part.", Some(1.0)));
    }

    #[test]
    fn short_real_answers_survive_with_voice() {
        for a in ["Oui", "Non.", "Oui !", "No.", "OK", "Si.", "Ja", "Stop."] {
            assert!(usable(a, Some(0.3)), "{a}");
            assert!(usable(a, None), "{a} in push to talk");
        }
        // Two letters with no voice behind them: a click transcribed.
        assert_eq!(judge("No.", Some(0.06)), Utterance::Junk(Junk::Empty));
        // Three letters are words even then ("Oui" is never a hallucination).
        assert!(usable("Oui", Some(0.1)));
    }

    #[test]
    fn weak_phrases_need_voice() {
        for w in ["Merci.", "Merci beaucoup !", "Thank you.", "you", "Bye."] {
            assert_eq!(
                judge(w, Some(0.1)),
                Utterance::Junk(Junk::Hallucination),
                "{w}"
            );
            assert!(usable(w, Some(0.5)), "{w}");
        }
    }

    #[test]
    fn fillers_are_rejected() {
        for f in ["Euh...", "Hmm.", "Hum, euh", "Ah !", "Mmh"] {
            assert_eq!(judge(f, Some(1.0)), Utterance::Junk(Junk::Filler), "{f}");
        }
        assert!(usable("Euh, quelle heure est-il ?", Some(1.0)));
    }

    #[test]
    fn normalisation() {
        assert_eq!(
            normalise("Sous-titrage Société Radio-Canada."),
            "sous titrage societe radio canada"
        );
        assert_eq!(normalise("  Ça va ?  "), "ca va");
        assert_eq!(normalise("日本語"), "日本語");
    }

    #[test]
    fn rejection_shape_matches_api_ts() {
        let v: Vec<_> = [Junk::Empty, Junk::Filler, Junk::Hallucination]
            .iter()
            .map(|j| serde_json::to_value(j).unwrap())
            .collect();
        assert_eq!(v, ["empty", "filler", "hallucination"]);
    }
}
