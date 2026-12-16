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

//! The speech-to-text models recommended for each interface language, in
//! order: catalogue data outside the code (`stt-models/recommended.toml`,
//! compiled in; its rules in the README beside it). The first-run wizard
//! offers them, and the Models list puts them first for that language.

use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

use super::registry::{STT_MODELS, SttModel, stt_model};

/// The shipped file.
pub const RECOMMENDED_TOML: &str = include_str!("../../stt-models/recommended.toml");

/// At most this many models per language.
pub const MAX_PER_LANGUAGE: usize = 4;

/// One recommendation: a registry id with the fact that puts it there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recommendation {
    pub id: String,
    /// For maintainers, English: the upstream fact behind the choice.
    pub why: String,
    /// The card or page that states it.
    pub source: String,
}

type Table = HashMap<String, Vec<Recommendation>>;

fn parse(text: &str) -> Result<Table, String> {
    let table: Table = toml::from_str(text).map_err(|e| e.to_string())?;
    for (lang, list) in &table {
        if list.is_empty() || list.len() > MAX_PER_LANGUAGE {
            return Err(format!(
                "{lang}: {} models (1 to {MAX_PER_LANGUAGE})",
                list.len()
            ));
        }
        for r in list {
            let m = stt_model(&r.id).ok_or_else(|| format!("{lang}: unknown model {}", r.id))?;
            if !covers(m, lang) {
                return Err(format!("{lang}: {} does not list it", r.id));
            }
            if r.why.trim().is_empty() || !r.source.starts_with("https://") {
                return Err(format!("{lang}: {} needs why and an https source", r.id));
            }
        }
        let mut ids: Vec<&str> = list.iter().map(|r| r.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() != list.len() {
            return Err(format!("{lang}: a model is listed twice"));
        }
    }
    Ok(table)
}

/// The model lists the language (or is not limited to a list).
fn covers(m: &SttModel, lang: &str) -> bool {
    m.languages.is_none_or(|l| l.contains(&lang))
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        parse(RECOMMENDED_TOML).unwrap_or_else(|e| {
            // The tests parse the shipped file: this cannot happen in a
            // tested build; an empty table only loses the order.
            log::error!("speech-to-text recommendations ignored: {e}");
            Table::new()
        })
    })
}

/// The recommendations for `lang` (an ISO 639-1 code, a region ignored:
/// "pt-BR" is "pt"), in order; empty for a language the file lacks.
pub fn recommendations(lang: &str) -> &'static [Recommendation] {
    let code = lang
        .split(['-', '_'])
        .next()
        .unwrap_or(lang)
        .to_ascii_lowercase();
    table().get(&code).map_or(&[], Vec::as_slice)
}

/// The recommended registry models for `lang`, in order.
pub fn recommended_stt(lang: &str) -> Vec<&'static SttModel> {
    recommendations(lang)
        .iter()
        .filter_map(|r| STT_MODELS.iter().find(|m| m.id == r.id))
        .collect()
}

/// The rank of model `id` among `lang`'s recommendations.
pub fn rank(lang: &str, id: &str) -> Option<usize> {
    recommendations(lang).iter().position(|r| r.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt::DEFAULT_STT_MODEL;

    #[test]
    fn the_shipped_file_is_valid_and_covers_every_interface_language() {
        let t = parse(RECOMMENDED_TOML).unwrap();
        for lang in cs_lang::Lang::all() {
            let list = t
                .get(lang.code())
                .unwrap_or_else(|| panic!("no recommendation for {}", lang.code()));
            assert!((1..=MAX_PER_LANGUAGE).contains(&list.len()));
            for r in list {
                let m = stt_model(&r.id).unwrap();
                assert!(covers(m, lang.code()), "{} for {}", r.id, lang.code());
                assert!(!r.why.trim().is_empty() && r.source.starts_with("https://"));
            }
            // The default first wherever it lists the language.
            let default = stt_model(DEFAULT_STT_MODEL).unwrap();
            assert_eq!(
                list[0].id == DEFAULT_STT_MODEL,
                covers(default, lang.code()),
                "{}",
                lang.code()
            );
        }
        assert_eq!(t.len(), cs_lang::Lang::all().count());
    }

    #[test]
    fn hebrew_gets_only_models_that_list_it() {
        for m in recommended_stt("he") {
            assert!(covers(m, "he"), "{}", m.id);
            assert_ne!(m.id, DEFAULT_STT_MODEL);
        }
        assert!(!recommended_stt("he").is_empty());
    }

    #[test]
    fn a_model_that_declares_a_caution_is_not_recommended() {
        assert!(STT_MODELS.iter().any(|m| !m.cautions.is_empty()));
        for lang in cs_lang::Lang::all() {
            for m in recommended_stt(lang.code()) {
                assert!(m.cautions.is_empty(), "{}: {}", lang.code(), m.id);
            }
        }
    }

    #[test]
    fn french_follows_family_order_and_regions_fold() {
        let ids: Vec<_> = recommended_stt("fr").iter().map(|m| m.id).collect();
        assert_eq!(
            ids,
            [
                DEFAULT_STT_MODEL,
                "qwen3-asr-0.6b-q8_0",
                "parakeet-tdt-0.6b-v3-q8_0",
                "whisper-large-v3-french-q5_0",
            ]
        );
        assert_eq!(stt_model(ids[3]).unwrap().optimised_for, ["fr"]);
        assert_eq!(recommendations("pt-BR"), recommendations("pt"));
        assert_eq!(rank("fr", DEFAULT_STT_MODEL), Some(0));
        assert!(recommendations("xx").is_empty());
    }

    #[test]
    fn bad_files_are_refused() {
        let unknown = "[[fr]]\nid = \"nope\"\nwhy = \"x\"\nsource = \"https://example.org\"\n";
        assert!(parse(unknown).unwrap_err().contains("unknown"));
        let uncovered = "[[ja]]\nid = \"parakeet-tdt-0.6b-v3-q8_0\"\nwhy = \"x\"\n\
                         source = \"https://example.org\"\n";
        assert!(parse(uncovered).unwrap_err().contains("does not list"));
        let no_source = "[[fr]]\nid = \"whisper-base\"\nwhy = \"x\"\nsource = \"\"\n";
        assert!(parse(no_source).is_err());
        let too_many =
            "[[en]]\nid = \"whisper-base\"\nwhy = \"x\"\nsource = \"https://example.org\"\n"
                .repeat(MAX_PER_LANGUAGE + 1);
        assert!(parse(&too_many).is_err());
    }
}
