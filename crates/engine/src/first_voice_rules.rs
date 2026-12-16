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

//! Which model a first installation gets by default, as data:
//! `tts-models/first-voice.json`, compiled in. An ordered list of rules,
//! the first that holds wins; the last holds everywhere. A rule may name:
//!
//! - `languages`: the wizard's languages it applies to (ISO 639-1; absent
//!   or `"*"`: any);
//! - `backends`: the graphics backends (`cuda`, `rocm`, `vulkan`, `metal`)
//!   or `cpu` the rule's model must run on here, as its runtime would
//!   (`hardware::runs_here`: audio.cpp's build chosen for the machine, the
//!   backends its entry declares), and its declared memory must fit there;
//! - `minVramGb`: the graphics memory it needs at least (GB of 10^9 bytes;
//!   a discrete adapter's dedicated memory, the system memory on Apple
//!   Silicon), only with `backends`;
//! - `why`: the reason, required.
//!
//! The app never chooses a ROCm build today: a rule naming `rocm` only
//! matches once one is chosen and an entry declares it. The rules are
//! checked by a test (models, languages and their ready-made voices,
//! backends, the final rule); the format is described in
//! `docs/decisions/voices-and-cloning.md`.

use crate::hardware::{Hardware, Platform, runs_here};
use crate::registry::ModelId;
use serde::Deserialize;

/// The backends a rule may name.
pub const BACKENDS: &[&str] = &["cuda", "rocm", "vulkan", "metal", "cpu"];

pub const RULES_JSON: &str = include_str!("../tts-models/first-voice.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    pub why: String,
    #[serde(default)]
    pub backends: Option<Vec<String>>,
    #[serde(default)]
    pub min_vram_gb: Option<f64>,
    #[serde(default)]
    pub languages: Option<Vec<String>>,
    pub model: String,
}

impl Rule {
    /// It holds everywhere: no condition.
    pub fn catch_all(&self) -> bool {
        self.backends.is_none() && self.min_vram_gb.is_none() && self.any_language()
    }

    fn any_language(&self) -> bool {
        self.languages
            .as_ref()
            .is_none_or(|l| l.iter().any(|x| x == "*"))
    }

    /// It holds for `model` (its entry) on `hw` and `on`, for `language`
    /// (`None`: unknown, the language condition is not read).
    fn holds(
        &self,
        model: &crate::tts_models::Manifest,
        hw: &Hardware,
        on: &Platform,
        language: Option<&str>,
    ) -> bool {
        if let (Some(lang), Some(langs)) = (language, &self.languages)
            && !self.any_language()
            && !langs.iter().any(|l| l == lang)
        {
            return false;
        }
        let Some(backends) = &self.backends else {
            return true;
        };
        let here = runs_here(model, hw, on);
        let backend_ok = here.backend.as_ref().is_some_and(|b| backends.contains(b));
        let vram_ok = self
            .min_vram_gb
            .is_none_or(|gb| here.vram_bytes.is_some_and(|v| v as f64 >= gb * 1e9));
        backend_ok && vram_ok && here.fits
    }
}

/// The shipped rules. A file that does not parse (the test forbids it)
/// gives none: the caller's own default then applies.
pub fn shipped() -> &'static Rules {
    static RULES: std::sync::LazyLock<Rules> = std::sync::LazyLock::new(|| {
        serde_json::from_str(RULES_JSON).unwrap_or_else(|e| {
            log::error!("first-voice rules: {e}");
            Rules { rules: Vec::new() }
        })
    });
    &RULES
}

impl Rules {
    /// The model of the first rule that holds on `hw` and `on` for
    /// `language` (a locale: its region is ignored; `None`: unknown). A rule
    /// naming a model the catalogue lacks is skipped.
    pub fn choose(&self, hw: &Hardware, on: &Platform, language: Option<&str>) -> Option<ModelId> {
        let lang = language.map(|l| l.split(['-', '_']).next().unwrap_or(""));
        self.rules.iter().find_map(|r| {
            let id = ModelId::all().into_iter().find(|m| m.as_str() == r.model)?;
            r.holds(id.entry()?, hw, on, lang).then_some(id)
        })
    }

    /// What is wrong with the rules, against the first-run candidates
    /// (`ready` gives a candidate's ready-made voice languages, `None`
    /// when the model is not one).
    pub fn problems(&self, ready: &dyn Fn(ModelId) -> Option<Vec<String>>) -> Vec<String> {
        let mut out = Vec::new();
        match self.rules.last() {
            Some(r) if r.catch_all() => {}
            _ => out.push("the last rule must hold everywhere (no condition)".into()),
        }
        for (i, r) in self.rules.iter().enumerate() {
            let at = format!("rule {} ({})", i + 1, r.model);
            if r.why.trim().len() < 20 {
                out.push(format!("{at}: `why` must give the reason"));
            }
            if r.catch_all() && i + 1 < self.rules.len() {
                out.push(format!(
                    "{at}: holds everywhere, the rules after it never apply"
                ));
            }
            for b in r.backends.iter().flatten() {
                if !BACKENDS.contains(&b.as_str()) {
                    out.push(format!("{at}: unknown backend {b}"));
                }
            }
            if r.backends.as_ref().is_some_and(Vec::is_empty) {
                out.push(format!("{at}: `backends` is empty"));
            }
            if r.min_vram_gb.is_some() && r.backends.is_none() {
                out.push(format!("{at}: `minVramGb` needs `backends`"));
            }
            if r.min_vram_gb.is_some_and(|g| g.is_nan() || g <= 0.0) {
                out.push(format!("{at}: `minVramGb` must be positive"));
            }
            let Some(id) = ModelId::all().into_iter().find(|m| m.as_str() == r.model) else {
                out.push(format!("{at}: unknown model"));
                continue;
            };
            let Some(voices) = ready(id) else {
                out.push(format!("{at}: not a first-run candidate"));
                continue;
            };
            if r.any_language() {
                continue;
            }
            for l in r.languages.iter().flatten() {
                if !id.speaks(l) {
                    out.push(format!("{at}: does not speak {l}"));
                }
                if !voices.contains(l) {
                    out.push(format!("{at}: no ready-made voice in {l}"));
                }
            }
        }
        out
    }
}
