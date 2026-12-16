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

//! Which plural form a count takes, per language: the CLDR cardinal rules
//! for whole numbers (the UI uses `Intl.PluralRules` for the same). A text
//! with plural forms lists the categories its language uses; "other" is
//! always there and is used when a category is missing.

/// The CLDR category of `n` in the language `code`.
pub fn category(code: &str, n: u64) -> &'static str {
    match code {
        // 0 and 1 are singular.
        "fr" | "pt" => {
            if n <= 1 {
                "one"
            } else {
                "other"
            }
        }
        // No plural.
        "zh" | "ja" | "ko" => "other",
        "ar" => match (n, n % 100) {
            (0, _) => "zero",
            (1, _) => "one",
            (2, _) => "two",
            (_, 3..=10) => "few",
            (_, 11..=99) => "many",
            _ => "other",
        },
        "he" => match n {
            1 => "one",
            2 => "two",
            _ => "other",
        },
        // en, de, nl, it, es and the default.
        _ => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
    }
}

/// The CLDR category of a number with decimals (`x` as shown: "1,5"):
/// whole numbers as [`category`]; with a fraction, French and Portuguese
/// keep the singular under 2 ("1,5 seconde"), every other language here
/// takes "other".
pub fn category_f(code: &str, x: f64) -> &'static str {
    if x.fract() == 0.0 && x >= 0.0 {
        return category(code, x as u64);
    }
    match code {
        "fr" | "pt" if x.abs() < 2.0 => "one",
        _ => "other",
    }
}

/// The categories a language uses, for the checker.
pub fn categories(code: &str) -> &'static [&'static str] {
    match code {
        "zh" | "ja" | "ko" => &["other"],
        "ar" => &["zero", "one", "two", "few", "many", "other"],
        "he" => &["one", "two", "other"],
        _ => &["one", "other"],
    }
}

#[cfg(test)]
mod tests {
    use super::{category, category_f};

    #[test]
    fn the_rules_of_each_family() {
        assert_eq!(category("fr", 0), "one");
        assert_eq!(category("en", 0), "other");
        assert_eq!(category("en", 1), "one");
        assert_eq!(category("de", 2), "other");
        assert_eq!(category("ja", 1), "other");
        let ar: Vec<_> = [0, 1, 2, 3, 10, 11, 99, 100, 103, 111]
            .iter()
            .map(|n| category("ar", *n))
            .collect();
        assert_eq!(
            ar,
            [
                "zero", "one", "two", "few", "few", "many", "many", "other", "few", "many"
            ]
        );
        assert_eq!(category("he", 2), "two");
        assert_eq!(category("he", 3), "other");
        assert_eq!(category_f("fr", 1.5), "one");
        assert_eq!(category_f("fr", 2.0), "other");
        assert_eq!(category_f("en", 1.0), "one");
        assert_eq!(category_f("en", 0.5), "other");
    }
}
