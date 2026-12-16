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

//! The one normalisation every comparison of words goes through, for every
//! language: lower case, accents and other marks off (French accents,
//! Arabic short vowels and tatweel, Hebrew points), full-width forms to
//! their ASCII letters, anything that is not a letter or a digit a
//! separator. Chinese and Japanese characters are tokens of their own, so a
//! phrase of those scripts is matched character by character, whether
//! speech to text wrote spaces or not; Korean, Arabic and Hebrew words are
//! separated by spaces like Latin ones.

/// One word of a text: its folded form and where it is in the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub folded: String,
    /// Byte range in the original text.
    pub start: usize,
    pub end: usize,
}

/// A mark that belongs to the letter before it and is dropped.
fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F            // combining diacritics
        | 0x0591..=0x05BD | 0x05BF | 0x05C1 | 0x05C2 | 0x05C4 | 0x05C5 | 0x05C7 // Hebrew points
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 // Arabic marks
        | 0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7 | 0x06E8 | 0x06EA..=0x06ED
        | 0x0640                    // tatweel
        | 0x200B..=0x200D | 0xFEFF  // zero-width characters
        | 0x3099 | 0x309A           // combining kana voicing
    )
}

/// A character written without spaces between words: a token by itself.
pub fn is_unspaced(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x309F             // Hiragana
        | 0x30A0..=0x30FF | 0x31F0..=0x31FF // Katakana
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF // Han
        | 0x20000..=0x2FFFF
        | 0xFF66..=0xFF9F           // half-width Katakana
    )
}

/// The base letter(s) of an accented Latin letter (already lower case).
fn unaccent(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ĥ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
        'ĵ' => "j",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
        'ŕ' | 'ŗ' | 'ř' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' => "s",
        'ţ' | 'ť' | 'ŧ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'œ' => "oe",
        'æ' => "ae",
        'ß' => "ss",
        // Arabic: the alef's hamza and madda, ta marbuta, alef maqsura, as
        // speech to text writes them either way.
        'أ' | 'إ' | 'آ' | 'ٱ' => "ا",
        'ة' => "ه",
        'ى' => "ي",
        // Hebrew final letters.
        'ך' => "כ",
        'ם' => "מ",
        'ן' => "נ",
        'ף' => "פ",
        'ץ' => "צ",
        _ => return None,
    })
}

/// Full-width ASCII forms to ASCII, Arabic-Indic digits to ASCII digits;
/// the ideographic space to a space.
fn narrow(c: char) -> char {
    match c as u32 {
        0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        0x0660..=0x0669 => char::from_u32(c as u32 - 0x0660 + 0x30).unwrap_or(c),
        0x06F0..=0x06F9 => char::from_u32(c as u32 - 0x06F0 + 0x30).unwrap_or(c),
        0x3000 => ' ',
        _ => c,
    }
}

/// The words of `text`, folded, with their place in it.
pub fn tokens(text: &str) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    let mut cur: Option<Token> = None;
    for (i, raw) in text.char_indices() {
        let end = i + raw.len_utf8();
        let c = narrow(raw);
        if is_mark(c) {
            if let Some(t) = cur.as_mut() {
                t.end = end;
            }
            continue;
        }
        if is_unspaced(c) {
            if let Some(t) = cur.take() {
                out.push(t);
            }
            out.push(Token {
                folded: c.to_string(),
                start: i,
                end,
            });
            continue;
        }
        if c.is_alphanumeric() {
            let t = cur.get_or_insert_with(|| Token {
                folded: String::new(),
                start: i,
                end,
            });
            t.end = end;
            for l in c.to_lowercase() {
                match unaccent(l) {
                    Some(s) => t.folded.push_str(s),
                    None if is_mark(l) => {}
                    None => t.folded.push(l),
                }
            }
        } else if let Some(t) = cur.take() {
            out.push(t);
        }
    }
    if let Some(t) = cur.take() {
        out.push(t);
    }
    out
}

/// `text` folded: its words, one space between them. Idempotent.
pub fn fold(text: &str) -> String {
    let t = tokens(text);
    let mut out = String::with_capacity(text.len());
    for (i, w) in t.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&w.folded);
    }
    out
}

/// Sentence punctuation and quotes a speech-to-text model puts around what
/// was heard, in any script: full stops, commas, question and exclamation
/// marks (and their inverted, full-width, Arabic and CJK forms), ellipses,
/// colons and semicolons, and every kind of quotation mark.
fn is_heard_punctuation(c: char) -> bool {
    matches!(c as u32,
        0x21 | 0x22 | 0x27 | 0x2C | 0x2E | 0x3A | 0x3B | 0x3F | 0x60 // ! " ' , . : ; ? `
        | 0xA1 | 0xAB | 0xBB | 0xBF          // inverted marks, guillemets
        | 0x2018..=0x201F                    // curly quotes
        | 0x2026 | 0x2039 | 0x203A | 0x203C | 0x2047..=0x2049 // ellipsis, single guillemets, doubled marks
        | 0x060C | 0x061B | 0x061F | 0x06D4  // Arabic comma, semicolon, question mark, full stop
        | 0x0589 | 0x05C3                    // Armenian full stop, Hebrew sof pasuq
        | 0x3001 | 0x3002 | 0x300C..=0x300F  // CJK comma, full stop, corner brackets
        | 0x301D..=0x301F                    // CJK double primes
        | 0xFF01 | 0xFF02 | 0xFF07 | 0xFF0C | 0xFF0E | 0xFF1A | 0xFF1B | 0xFF1F // full-width forms
        | 0xFF61 | 0xFF62 | 0xFF63 | 0xFF64  // half-width CJK
    )
}

/// A value heard by speech to text, for a one-line field (a person's name,
/// a discussion, a voice): the sentence punctuation and quotes the model
/// adds around it taken off both ends, with the spaces. Inside the value
/// nothing changes ("O'Brien", "Jean-Luc", "St. John" keep theirs).
pub fn trim_heard(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || is_heard_punctuation(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_values_lose_the_punctuation_around_them() {
        for (heard, want) in [
            ("Alice.", "Alice"),
            ("  Alice Taylor ! ", "Alice Taylor"),
            ("\u{ab} Alice \u{bb}", "Alice"),
            ("\u{201c}Alice\u{201d}...", "Alice"),
            ("Alice\u{2026}", "Alice"),
            ("\u{bf}Alice?", "Alice"),
            ("Alice\u{3002}", "Alice"),
            ("\u{300c}Alice\u{300d}", "Alice"),
            ("Alice\u{061f}", "Alice"),
            ("Alice\u{ff01}", "Alice"),
            ("O'Brien.", "O'Brien"),
            ("Jean-Luc,", "Jean-Luc"),
            ("St. John.", "St. John"),
            ("...", ""),
        ] {
            assert_eq!(trim_heard(heard), want, "{heard:?}");
        }
    }

    #[test]
    fn latin_scripts_lose_case_accents_and_punctuation() {
        assert_eq!(
            fold("Sous-titrage Société Radio-Canada."),
            "sous titrage societe radio canada"
        );
        assert_eq!(fold("J'annule, s’il te plaît !"), "j annule s il te plait");
        assert_eq!(fold("  Œuvre  ÉCRAN "), "oeuvre ecran");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold(fold("Écoute-la").as_str()), fold("Écoute-la"));
    }

    #[test]
    fn unspaced_scripts_are_matched_character_by_character() {
        assert_eq!(fold("取消。"), "取 消");
        assert_eq!(fold("取 消"), "取 消");
        assert_eq!(fold("ＯＫ、キャンセル"), "ok キ ャ ン セ ル");
        assert_eq!(fold("打开YouTube"), "打 开 youtube");
        // Korean keeps its words.
        assert_eq!(fold("취소해 주세요."), "취소해 주세요");
    }

    #[test]
    fn arabic_and_hebrew_marks_are_dropped_inside_words() {
        // Short vowels and tatweel.
        assert_eq!(fold("إِلْغَاء"), "الغاء");
        assert_eq!(fold("الغـــاء"), "الغاء");
        assert_eq!(fold("رسالة صوتية"), "رساله صوتيه");
        assert_eq!(fold("٢١ ۳"), "21 3");
        // Niqqud, final letters.
        assert_eq!(fold("בִּטּוּל"), "בטול");
        assert_eq!(fold("שלום"), "שלומ");
        let t = tokens("قل: إِلْغَاء");
        assert_eq!(t.len(), 2);
        assert_eq!(&"قل: إِلْغَاء"[t[1].start..t[1].end], "إِلْغَاء");
    }
}
