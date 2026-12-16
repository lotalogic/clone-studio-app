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

//! What makes a set of language files usable: English and French complete,
//! no key English does not have, placeholders and slots English knows,
//! patterns that compile. Other languages may lack keys (English is used):
//! warnings.

use std::collections::BTreeSet;

use crate::{Lang, LangData, TextValue};

/// Errors make the files unusable; warnings are what a language lacks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    /// Every key a language lacks: (code, key).
    pub missing: Vec<(String, String)>,
}

impl Report {
    pub fn into_result(self) -> Result<(), String> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(self.errors.join("; "))
        }
    }
}

fn names(s: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let _ = crate::render(s, |n| {
        out.insert(n.to_string());
        Some(String::new())
    });
    out
}

fn text_names(v: &TextValue) -> BTreeSet<String> {
    match v {
        TextValue::One(s) => names(s),
        TextValue::Plural(f) => f.values().flat_map(|s| names(s)).collect(),
    }
}

fn slots(p: &str) -> Result<BTreeSet<String>, String> {
    let pieces = crate::lexicon::compile(p)?;
    Ok(pieces
        .into_iter()
        .filter_map(|x| match x {
            crate::lexicon::Piece::Slot(n) => Some(n),
            _ => None,
        })
        .collect())
}

pub(crate) fn check_langs(langs: &[LangData]) -> Report {
    let mut r = Report::default();
    let codes: Vec<Lang> = Lang::all().collect();
    let en = &langs[0];
    let en_slots = |k: &str| -> BTreeSet<String> {
        en.patterns
            .get(k)
            .map(|ps| ps.iter().filter_map(|p| slots(p).ok()).flatten().collect())
            .unwrap_or_default()
    };
    for (i, d) in langs.iter().enumerate() {
        let code = codes.get(i).map(|l| l.code()).unwrap_or("?");
        let strict = code == "en" || code == "fr";
        let mut missing = Vec::new();
        for (k, v) in &en.texts {
            match d.texts.get(k) {
                None => missing.push(format!("texts {k}")),
                Some(x) => {
                    let allowed = {
                        let mut a = text_names(v);
                        if matches!(v, TextValue::Plural(_)) {
                            a.insert("n".into());
                        }
                        a
                    };
                    for n in text_names(x) {
                        if !allowed.contains(&n) {
                            r.errors
                                .push(format!("{code}: texts {k}: unknown value {{{{{n}}}}}"));
                        }
                    }
                    if matches!(v, TextValue::Plural(_)) != matches!(x, TextValue::Plural(_)) {
                        r.errors.push(format!(
                            "{code}: texts {k}: plural forms in one language only"
                        ));
                    }
                }
            }
        }
        for k in en.lexicon.keys() {
            if !d.lexicon.contains_key(k) {
                missing.push(format!("lexicon {k}"));
            }
        }
        for k in en.patterns.keys() {
            if !d.patterns.contains_key(k) {
                missing.push(format!("patterns {k}"));
            }
        }
        for k in d.texts.keys() {
            if !en.texts.contains_key(k) {
                r.errors.push(format!("{code}: unknown text {k}"));
            }
        }
        for k in d.lexicon.keys() {
            if !en.lexicon.contains_key(k) {
                r.errors.push(format!("{code}: unknown concept {k}"));
            }
        }
        for (k, ps) in &d.patterns {
            if !en.patterns.contains_key(k) {
                r.errors.push(format!("{code}: unknown pattern {k}"));
                continue;
            }
            let allowed = en_slots(k);
            for p in ps {
                match slots(p) {
                    Err(e) => r.errors.push(format!("{code}: patterns {k}: {e}")),
                    Ok(s) => {
                        for n in s.difference(&allowed) {
                            r.errors
                                .push(format!("{code}: patterns {k}: unknown slot {{{n}}}"));
                        }
                    }
                }
            }
        }
        r.missing
            .extend(missing.iter().map(|m| (code.to_string(), m.clone())));
        if !missing.is_empty() {
            if strict {
                r.errors
                    .extend(missing.into_iter().map(|m| format!("{code} lacks {m}")));
            } else {
                r.warnings.push(format!(
                    "{code} lacks {} keys (English is used), first: {}",
                    missing.len(),
                    missing[0]
                ));
            }
        }
    }
    r
}
