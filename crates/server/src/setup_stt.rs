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

//! The first-run wizard's speech-to-text choice (`listSetupSttChoices` in
//! api.ts): for the language the wizard is shown in, the catalogue's
//! recommendations (`cs_engine::stt::recommended`, the first preselected),
//! then every other model of the registry, ordered made for that language,
//! general, the others, as the Models list groups them. Each with the size
//! warning of the Models list when it does not fit this computer (never a
//! refusal). Offered only while no speech-to-text model is installed: an
//! installation that has one is never changed.

use cs_engine::facts::{Family, ModelFact, ModelsReport};
use cs_engine::stt::{STT_MODELS, SttModel, recommended};
use serde::Serialize;

use crate::models_tool::too_large;
use crate::workflows::models_list::{LanguageFit, language_fit};

/// It does not fit this computer: what it needs and what the machine has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TooLarge {
    pub need_bytes: u64,
    pub available_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// One model the wizard can install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupSttChoice {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    /// SPDX id of the weights' licence.
    pub licence: String,
    /// The model's page on Hugging Face.
    pub licence_url: String,
    pub attribution: Option<String>,
    /// `None`: not limited to a list (a multilingual Whisper).
    pub languages: Option<Vec<String>>,
    pub optimised_for: Vec<String>,
    pub forces_language: bool,
    /// `made-for`, `general` or `other`, for the wizard's language.
    pub fit: &'static str,
    pub too_large: Option<TooLarge>,
    /// Behaviours measured on it, declared by its entry (`SttCaution` in
    /// api.ts): shown like the size warning.
    pub cautions: Vec<cs_engine::stt::SttCaution>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupSttChoices {
    /// False: a speech-to-text model is installed; setup installs none
    /// and the lists are empty.
    pub offered: bool,
    /// The language they were chosen for.
    pub language: String,
    /// Up to four, in order: the first is preselected.
    pub recommended: Vec<SetupSttChoice>,
    /// The rest of the registry, made for the language first.
    pub others: Vec<SetupSttChoice>,
}

fn fit_key(f: LanguageFit) -> &'static str {
    match f {
        LanguageFit::MadeFor => "made-for",
        LanguageFit::General => "general",
        LanguageFit::Other => "other",
    }
}

fn choice(
    m: &SttModel,
    fact: Option<&ModelFact>,
    language: &str,
    total: Option<u64>,
) -> SetupSttChoice {
    let fit = fact.map_or(LanguageFit::General, |f| language_fit(f, language));
    SetupSttChoice {
        id: m.id.into(),
        name: m.name.into(),
        bytes: m.file.size,
        licence: m.license.into(),
        licence_url: format!("https://huggingface.co/{}", m.repo),
        attribution: m.attribution.map(String::from),
        languages: m
            .languages
            .map(|l| l.iter().map(|s| s.to_string()).collect()),
        optimised_for: m.optimised_for.iter().map(|s| s.to_string()).collect(),
        forces_language: m.forces_language,
        fit: fit_key(fit),
        too_large: fact.and_then(|f| too_large(f, total)).map(
            |(need_bytes, available_bytes, total_bytes)| TooLarge {
                need_bytes,
                available_bytes,
                total_bytes,
            },
        ),
        cautions: m.cautions.to_vec(),
    }
}

/// The choices for `language` (an interface language code) over the
/// engine's report (installed state and memory).
pub fn setup_stt_choices(report: &ModelsReport, language: &str) -> SetupSttChoices {
    let facts: Vec<&ModelFact> = report
        .models
        .iter()
        .filter(|m| m.family == Family::SpeechToText)
        .collect();
    let fact = |id: &str| facts.iter().copied().find(|f| f.id == id);
    let language = language
        .split(['-', '_'])
        .next()
        .unwrap_or(language)
        .to_ascii_lowercase();
    if facts.iter().any(|f| f.installed) {
        return SetupSttChoices {
            offered: false,
            language,
            recommended: Vec::new(),
            others: Vec::new(),
        };
    }
    let total = report.machine.total_bytes;
    let chosen = recommended::recommended_stt(&language);
    let mut recommended: Vec<SetupSttChoice> = chosen
        .iter()
        .map(|m| choice(m, fact(m.id), &language, total))
        .collect();
    // The first is preselected: never one this machine cannot hold while
    // another fits. Stable: the catalogue's order otherwise.
    recommended.sort_by_key(|c| c.too_large.is_some());
    let mut others: Vec<(LanguageFit, SetupSttChoice)> = STT_MODELS
        .iter()
        .filter(|m| !chosen.iter().any(|c| c.id == m.id))
        .map(|m| {
            let f = fact(m.id);
            let fit = f.map_or(LanguageFit::General, |f| language_fit(f, &language));
            (fit, choice(m, f, &language, total))
        })
        .collect();
    // Stable: the registry's order within each group.
    others.sort_by_key(|(fit, _)| *fit);
    SetupSttChoices {
        offered: true,
        language,
        recommended,
        others: others.into_iter().map(|(_, c)| c).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::facts::{ReportInputs, build};

    fn report(installed: Option<&str>, total: Option<u64>) -> ModelsReport {
        let tmp = tempfile::tempdir().unwrap();
        let inputs = ReportInputs {
            models_root: tmp.path().join("models"),
            total_bytes: total,
            available_bytes: total.map(|t| t / 2),
            ..Default::default()
        };
        let mut r = build(&inputs, &|_| None);
        for m in &mut r.models {
            if Some(m.id.as_str()) == installed {
                m.installed = true;
            }
        }
        r
    }

    #[test]
    fn recommended_for_the_language_then_every_other_model_by_fit() {
        let c = setup_stt_choices(&report(None, Some(16_000_000_000)), "fr-FR");
        assert!(c.offered);
        assert_eq!(c.language, "fr");
        let ids: Vec<_> = c.recommended.iter().map(|m| m.id.as_str()).collect();
        let expected: Vec<_> = recommended::recommended_stt("fr")
            .iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, expected);
        assert_eq!(c.recommended.len() + c.others.len(), STT_MODELS.len());
        assert!(c.others.iter().all(|o| !ids.contains(&o.id.as_str())));
        // Made for French, then general, then the others.
        let order: Vec<_> = c.others.iter().map(|o| o.fit).collect();
        let mut sorted = order.clone();
        sorted.sort_by_key(|f| ["made-for", "general", "other"].iter().position(|x| x == f));
        assert_eq!(order, sorted);
        assert_eq!(c.others[0].fit, "made-for");
    }

    #[test]
    fn hebrew_recommends_only_models_that_list_it() {
        let c = setup_stt_choices(&report(None, None), "he");
        assert!(!c.recommended.is_empty());
        for m in &c.recommended {
            assert!(
                m.languages
                    .as_ref()
                    .is_none_or(|l| l.iter().any(|x| x == "he"))
            );
        }
    }

    #[test]
    fn an_installation_with_a_model_is_offered_nothing() {
        let c = setup_stt_choices(&report(Some("whisper-base"), None), "en");
        assert!(!c.offered);
        assert!(c.recommended.is_empty() && c.others.is_empty());
    }

    #[test]
    fn a_model_that_does_not_fit_is_marked_not_removed() {
        let c = setup_stt_choices(&report(None, Some(2_000_000_000)), "en");
        let all: Vec<_> = c.recommended.iter().chain(&c.others).collect();
        let big = all.iter().find(|m| m.id == "whisper-large-v3").unwrap();
        assert_eq!(
            big.too_large.as_ref().unwrap().total_bytes,
            Some(2_000_000_000)
        );
        let small = all.iter().find(|m| m.id == "whisper-base").unwrap();
        assert!(small.too_large.is_none());
    }

    /// A caution declared on an entry reaches the wizard; the others have
    /// none.
    #[test]
    fn declared_cautions_are_carried() {
        let c = setup_stt_choices(&report(None, None), "en");
        for m in c.recommended.iter().chain(&c.others) {
            let declared = STT_MODELS.iter().find(|s| s.id == m.id).unwrap().cautions;
            assert_eq!(m.cautions, declared, "{}", m.id);
        }
        assert!(c.others.iter().any(|m| !m.cautions.is_empty()));
    }

    /// The shape `listSetupSttChoices` gives the window (api.ts).
    #[test]
    fn serialises_like_api_ts() {
        let c = setup_stt_choices(&report(None, Some(2_000_000_000)), "ja");
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["offered"], true);
        assert_eq!(v["language"], "ja");
        let first = &v["recommended"][0];
        for key in [
            "id",
            "name",
            "bytes",
            "licence",
            "licenceUrl",
            "attribution",
            "languages",
            "optimisedFor",
            "forcesLanguage",
            "fit",
            "tooLarge",
            "cautions",
        ] {
            assert!(first.get(key).is_some(), "{key}");
        }
        let big = v["others"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == "whisper-large-v3")
            .unwrap();
        assert!(big["tooLarge"]["needBytes"].as_u64().unwrap() > 2_000_000_000);
    }
}
