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

//! `describe_models`: which models the app knows, which are in use and in
//! memory, what each needs (with the source of the figure), what the
//! machine has, and which brain answers. Read-only, no secrets: offered to
//! the in-app assistant and to outside agents alike.
//!
//! The host gathers the facts ([`crate::Studio::model_facts`]: the engine's
//! `ModelsReport` and the brain from the settings); this module filters
//! them, writes the one-line summary meant to be read aloud (GB with one
//! decimal), and a ready `list` scene the assistant may pass to `ui_show`.

use crate::current::{Marked, Role, current_first_within, mark_item};
use cs_engine::facts::{Family, ModelFact, ModelsReport, gb};
use cs_lang::mt;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The brain answering the user (the in-app assistant's).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct BrainInfo {
    /// `local`, `anthropic`, `openai`, `custom`, `claude-cli`, `codex-cli`.
    pub provider: String,
    /// "Local model", "Anthropic (Claude)", "Claude Code (CLI)"...
    pub provider_name: String,
    /// The exact model id requests use ('' when a CLI uses its default).
    pub model: String,
    /// Its human name and version ("Claude Haiku 5.5"), when known.
    pub model_name: Option<String>,
    /// The effort level sent, when one is set.
    pub effort: Option<String>,
    /// Where it runs: "this computer", "Anthropic's servers"...
    pub runs_on: String,
    /// Whether it takes memory on this computer (only the local model).
    pub uses_local_memory: bool,
    /// For a CLI brain: the program and its version, as last checked.
    pub cli: Option<String>,
    pub cli_version: Option<String>,
    /// The assistant may use the web (setting `assistant.web`), and how.
    pub web: bool,
    pub web_how: Option<String>,
}

/// What the host gives the tool.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFacts {
    pub report: ModelsReport,
    pub brain: Option<BrainInfo>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DescribeModelsArgs {
    /// Only this family: voice, speech_to_text, language, cleaner,
    /// voice_detector.
    #[serde(default)]
    pub family: Option<FamilyArg>,
    /// Only this model, by id (from this tool or list_models).
    #[serde(default)]
    pub model_id: Option<String>,
    /// Also list the models that are not installed. Default false: only
    /// installed, in use or loaded models.
    #[serde(default)]
    pub include_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FamilyArg {
    Voice,
    SpeechToText,
    Language,
    Cleaner,
    VoiceDetector,
}

impl FamilyArg {
    fn family(self) -> Family {
        match self {
            Self::Voice => Family::Voice,
            Self::SpeechToText => Family::SpeechToText,
            Self::Language => Family::Language,
            Self::Cleaner => Family::Cleaner,
            Self::VoiceDetector => Family::VoiceDetector,
        }
    }
}

/// The voice the assistant speaks with, and its model.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct AssistantVoice {
    pub voice_id: String,
    pub voice_name: String,
    pub model_id: String,
    pub model_name: String,
    /// Its model is in memory now.
    pub model_loaded: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DescribeModelsOut {
    /// The brain answering now: say it when asked which model you are.
    pub brain: Option<BrainInfo>,
    /// The voice you speak with and its voice model ("which voice model is
    /// in use"), when known.
    pub assistant_voice: Option<AssistantVoice>,
    /// total_bytes, available_bytes (now), app_resident_bytes (the app's
    /// process, in-process models included, not separable).
    #[schemars(with = "Value")]
    pub machine: Value,
    /// Each model: family, id, name, repo, revision, files, quantization,
    /// parameters, licence, installed, in_use, loaded, disk_bytes, memory
    /// {source: measured | estimated | unknown, min_bytes, max_bytes,
    /// note}, live_resident_bytes, fit {verdict, needed_bytes,
    /// available_bytes} when not loaded.
    #[schemars(with = "Vec<Value>")]
    pub models: Vec<Value>,
    /// The model processes running now, with their resident memory.
    #[schemars(with = "Vec<Value>")]
    pub processes: Vec<Value>,
    /// Models left out (not installed; include_available lists them).
    pub not_listed: usize,
    /// The models left out, in brief: what can be installed (id, name,
    /// family, bytes).
    pub available: Vec<AvailableModel>,
    /// A ready stage scene: the models above, then those available to
    /// install. Pass it to ui_show as {"scene": scene}; to let the user
    /// install from the list, start the workflow models_list instead.
    pub scene: Value,
    /// Whether install paths are given (`paths` of each voice model): only
    /// to the in-app assistant, never to outside agents.
    pub paths_included: bool,
}

/// A model as the tool returns it; `paths` dropped unless allowed.
pub fn fact_json(m: &ModelFact, paths: bool) -> Value {
    let mut v = serde_json::to_value(m).unwrap_or_default();
    if !paths && let Some(o) = v.as_object_mut() {
        o.remove("paths");
    }
    v
}

/// The spoken facts of one voice model: what it does, its presets, its
/// licences, its size, and where it is (when allowed).
pub fn voice_line(m: &ModelFact, paths: bool) -> Option<String> {
    let v = m.voice.as_ref()?;
    let mut parts = Vec::new();
    if v.clones {
        let mut c = mt!(models_tool::CLONES);
        if let Some((lo, hi)) = v.reference_secs {
            c.push_str(&mt!(
                models_tool::REFERENCE_SECS,
                lo = format!("{lo:.0}"),
                hi = format!("{hi:.0}")
            ));
        }
        c.push_str(&if v.needs_transcript {
            mt!(models_tool::WITH_TRANSCRIPT)
        } else {
            mt!(models_tool::NO_TRANSCRIPT)
        });
        parts.push(c);
    } else {
        parts.push(mt!(models_tool::NO_CLONE));
    }
    match &v.cloning {
        Some(cs_engine::CloneState::NeedsToken { page, .. }) => {
            parts.push(mt!(models_tool::CLONING_NEEDS_TOKEN, page = page))
        }
        Some(cs_engine::CloneState::NeedsTerms { page }) => {
            parts.push(mt!(models_tool::CLONING_NEEDS_TERMS, page = page))
        }
        Some(cs_engine::CloneState::NeedsInstall { bytes, .. }) if v.clones => parts.push(mt!(
            models_tool::CLONING_NEEDS_INSTALL,
            mb = bytes / 1_000_000
        )),
        _ => {}
    }
    if !v.presets.is_empty() {
        let fr: Vec<&str> = v
            .presets
            .iter()
            .filter(|p| p.language == "fr")
            .map(|p| p.name.as_str())
            .collect();
        parts.push(mt!(
            models_tool::PRESETS,
            count = v.presets.len(),
            french = if fr.is_empty() {
                mt!(models_tool::PRESETS_NONE_FRENCH)
            } else {
                mt!(
                    models_tool::PRESETS_FRENCH,
                    count = fr.len(),
                    names = fr.join(", ")
                )
            }
        ));
    }
    parts.push(mt!(
        models_tool::LANGUAGES,
        languages = v.languages.join(", ")
    ));
    let mut lic = mt!(models_tool::LICENCE_WEIGHTS, licence = m.licence);
    if let Some(c) = &v.licence_code {
        lic.push_str(&mt!(models_tool::LICENCE_CODE, licence = c));
    }
    if !v.commercial_use {
        lic.push_str(&mt!(models_tool::NON_COMMERCIAL));
    }
    parts.push(lic);
    if v.watermark {
        parts.push(mt!(models_tool::WATERMARK));
    }
    if let (Some(d), Some(e)) = (v.download_bytes, v.environment_bytes_estimate) {
        parts.push(mt!(
            models_tool::DOWNLOAD,
            download = gb(d),
            environment = gb(e)
        ));
    }
    if m.installed {
        parts.push(mt!(models_tool::ON_DISK, size = gb(m.disk_bytes)));
    }
    if paths && let Some(p) = &m.paths {
        parts.push(mt!(
            models_tool::INSTALLED_IN,
            model_dir = p.model_dir.display(),
            env_dir = p.env_dir.display()
        ));
    }
    Some(format!("{}.", parts.join("; ")))
}

/// Models kept by the arguments; and those of the same scope left out (not
/// installed, in use nor loaded: what can be installed).
pub fn select<'a>(
    r: &'a ModelsReport,
    a: &DescribeModelsArgs,
) -> (Vec<&'a ModelFact>, Vec<&'a ModelFact>) {
    let id = a
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let voice_id = id.and_then(cs_engine::ModelId::named);
    let mut left_out = Vec::new();
    let kept = r
        .models
        .iter()
        .filter(|m| a.family.is_none_or(|f| f.family() == m.family))
        .filter(|m| id.is_none_or(|id| m.id == id || voice_id.is_some_and(|v| m.id == v.as_str())))
        .filter(|m| {
            let keep = id.is_some()
                || a.include_available
                || m.installed
                || m.in_use
                || m.loaded == Some(true);
            if !keep {
                left_out.push(*m);
            }
            keep
        })
        .collect();
    (kept, left_out)
}

fn need(m: &ModelFact) -> Option<String> {
    let (lo, hi) = (m.memory.min_bytes?, m.memory.max_bytes?);
    let src = match m.memory.source {
        cs_engine::facts::MemorySource::Measured => mt!(models_tool::MEASURED),
        cs_engine::facts::MemorySource::Estimated => mt!(models_tool::ESTIMATED),
        cs_engine::facts::MemorySource::Unknown => return None,
    };
    Some(if lo == hi || gb(lo) == gb(hi) {
        mt!(models_tool::NEED_ONE, size = gb(hi), source = src)
    } else {
        mt!(
            models_tool::NEED_RANGE,
            lo = format!("{:.1}", lo as f64 / 1e9),
            hi = gb(hi),
            source = src
        )
    })
}

fn brain_line(b: &BrainInfo) -> String {
    let mut s = mt!(models_tool::BRAIN, provider = b.provider_name);
    match (b.model.is_empty(), b.model_name.as_deref()) {
        (false, Some(name)) if name != b.model => {
            s.push_str(&mt!(models_tool::BRAIN_MODEL_ID, name = name, id = b.model))
        }
        (false, _) => s.push_str(&mt!(models_tool::BRAIN_MODEL, name = b.model)),
        (true, Some(name)) => s.push_str(&mt!(models_tool::BRAIN_MODEL, name = name)),
        (true, None) => {}
    }
    if let Some(e) = &b.effort {
        s.push_str(&mt!(models_tool::BRAIN_EFFORT, effort = e));
    }
    if let (Some(c), Some(v)) = (&b.cli, &b.cli_version) {
        s.push_str(&mt!(models_tool::BRAIN_CLI, cli = c, version = v));
    }
    s.push_str(&mt!(models_tool::BRAIN_RUNS_ON, place = b.runs_on));
    if !b.uses_local_memory {
        s.push_str(&mt!(models_tool::BRAIN_NO_MEMORY));
    }
    s.push('.');
    s
}

/// The one-line summary, short and fit to be read aloud.
pub fn summary(f: &ModelFacts, kept: &[&ModelFact], one: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !one && let Some(b) = &f.brain {
        parts.push(brain_line(b));
    }
    if one && let Some(m) = kept.first() {
        let mut s = mt!(
            models_tool::ONE_MODEL,
            name = m.name,
            family = m.family.label()
        );
        if let Some(n) = need(m) {
            s.push_str(&mt!(models_tool::NEEDS, need = n));
        } else {
            s.push_str(&mt!(models_tool::NEED_UNKNOWN));
        }
        if m.loaded == Some(true) {
            match m.live_resident_bytes {
                Some(b) => s.push_str(&mt!(models_tool::LOADED_NOW, size = gb(b))),
                None => s.push_str(&mt!(models_tool::LOADED_INSIDE)),
            }
        } else if let Some(fit) = &m.fit {
            s.push_str(&match (fit.verdict, fit.available_bytes) {
                ("fits", Some(a)) => mt!(models_tool::WOULD_FIT, available = gb(a)),
                ("tight", Some(a)) => mt!(models_tool::WOULD_FIT_TIGHTLY, available = gb(a)),
                ("does_not_fit", Some(a)) => mt!(models_tool::WOULD_NOT_FIT, available = gb(a)),
                _ => mt!(models_tool::NOT_LOADED),
            });
        }
        if !m.installed {
            s.push_str(&mt!(models_tool::NOT_INSTALLED_TAIL));
        }
        s.push('.');
        parts.push(s);
    } else {
        let loaded: Vec<String> = kept
            .iter()
            .filter(|m| m.loaded == Some(true))
            .map(|m| match m.live_resident_bytes {
                Some(b) => mt!(models_tool::LOADED_ITEM, name = m.name, size = gb(b)),
                None => mt!(models_tool::LOADED_ITEM_INSIDE, name = m.name),
            })
            .collect();
        parts.push(if loaded.is_empty() {
            mt!(models_tool::NOTHING_LOADED)
        } else {
            mt!(models_tool::LOADED_LIST, models = loaded.join(", "))
        });
    }
    let mm = &f.report.machine;
    match (mm.total_bytes, mm.available_bytes) {
        (Some(t), Some(a)) => {
            parts.push(mt!(models_tool::MACHINE, total = gb(t), available = gb(a)))
        }
        (None, Some(a)) => parts.push(mt!(models_tool::AVAILABLE, available = gb(a))),
        _ => {}
    }
    if let Some(app) = mm.app_resident_bytes
        && !one
    {
        parts.push(mt!(models_tool::APP_ITSELF, size = gb(app)));
    }
    parts.join(" ")
}

/// The models in display order: family after family, in each the one in
/// use first (for voice models: the model of the assistant's voice when
/// known), then the default model for new voices (`crate::current`).
pub fn ordered<'a>(
    kept: Vec<&'a ModelFact>,
    assistant_model: Option<&str>,
    default_model: Option<&str>,
) -> Vec<Marked<&'a ModelFact>> {
    let in_use = |m: &&ModelFact| match (m.family, assistant_model) {
        (Family::Voice, Some(a)) => m.id == a,
        _ => m.in_use,
    };
    let default =
        |m: &&ModelFact| m.family == Family::Voice && Some(m.id.as_str()) == default_model;
    current_first_within(
        kept,
        |m| m.family,
        &[(Role::InUse, &in_use), (Role::Default, &default)],
    )
}

/// Listed by default: installed, in use or loaded.
fn listed_now(m: &ModelFact) -> bool {
    m.installed || m.in_use || m.loaded == Some(true)
}

/// A compact line of a model that can be installed, for the model to name
/// it (the scene shows it to the user).
#[derive(Debug, Serialize, JsonSchema)]
pub struct AvailableModel {
    pub id: String,
    pub name: String,
    /// voice, speech_to_text, language, cleaner, voice_detector.
    pub family: &'static str,
    /// What it downloads (or weighs on disk once installed).
    pub bytes: u64,
    /// The languages it was made for (empty: a general model).
    pub optimised_for: Vec<String>,
    /// Set when it does not fit this computer: say so before installing
    /// (the install is not refused).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub too_large: Option<String>,
    /// Behaviours measured on it (`may-answer`: can reply to a short
    /// command instead of transcribing it): say so before installing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cautions: Vec<String>,
}

/// The memory a model needs and what the machine has, when it does not
/// fit this computer: the fit rule says it does not fit now
/// (`facts::fit`, against the memory available), or its need exceeds the
/// machine's total. `(needed, available, total)`.
pub fn too_large(m: &ModelFact, total: Option<u64>) -> Option<(u64, Option<u64>, Option<u64>)> {
    let need = m
        .fit
        .as_ref()
        .map(|f| f.needed_bytes)
        .or(m.memory.max_bytes)?;
    let available = m.fit.as_ref().and_then(|f| f.available_bytes);
    let over = m.fit.as_ref().is_some_and(|f| f.verdict == "does_not_fit")
        || total.is_some_and(|t| need > t);
    over.then_some((need, available, total))
}

pub fn available(left_out: &[&ModelFact], total: Option<u64>) -> Vec<AvailableModel> {
    left_out
        .iter()
        .map(|m| AvailableModel {
            optimised_for: m.optimised_for.clone(),
            cautions: m.cautions.iter().map(|c| c.key().to_string()).collect(),
            too_large: too_large(m, total).map(|(need, available, total)| {
                mt!(
                    models_tool::TOO_LARGE,
                    need = gb(need),
                    available = available.map_or_else(|| "?".into(), gb),
                    total = total.map_or_else(|| "?".into(), gb)
                )
            }),
            id: m.id.clone(),
            name: m.name.clone(),
            family: crate::workflows::models_list::family_key(m.family),
            bytes: m
                .voice
                .as_ref()
                .and_then(|v| v.download_bytes)
                .unwrap_or(m.disk_bytes),
        })
        .collect()
}

/// A scene of the models, valid for `ui_show`: the installed (or in use,
/// or loaded) ones in the order given (see [`ordered`]), the current ones
/// marked; then, when there are, those available to install (the kept
/// ones not installed, then `left_out`).
pub fn scene(kept: &[Marked<&ModelFact>], left_out: &[&ModelFact]) -> Value {
    let now: Vec<&Marked<&ModelFact>> = kept.iter().filter(|x| listed_now(x.item)).collect();
    let more: Vec<Marked<&ModelFact>> = kept
        .iter()
        .filter(|x| !listed_now(x.item))
        .map(|x| Marked {
            item: x.item,
            roles: x.roles.clone(),
        })
        .chain(left_out.iter().map(|m| Marked {
            item: *m,
            roles: Vec::new(),
        }))
        .collect();
    let first = list_node("models", "m", now.into_iter());
    if more.is_empty() {
        return first;
    }
    json!({"id": "models-view", "type": "stack", "props": {"direction": "column", "gap": "md"},
    "children": [
        first,
        {"id": "available-title", "type": "text",
         "props": {"text": mt!(models_tool::AVAILABLE_TITLE), "size": "sm"}},
        list_node("available", "a", more.iter()),
    ]})
}

fn list_node<'a, 'b: 'a>(
    id: &str,
    prefix: &str,
    models: impl Iterator<Item = &'a Marked<&'b ModelFact>>,
) -> Value {
    let items: Vec<Value> = models
        .take(60)
        .enumerate()
        .map(|(i, x)| {
            let m = x.item;
            let mut flags = vec![m.family.label().to_string()];
            if x.is(Role::InUse) {
                flags.push(mt!(models_tool::FLAG_IN_USE));
            }
            if x.is(Role::Default) {
                flags.push(mt!(models_tool::FLAG_DEFAULT));
            }
            if m.loaded == Some(true) {
                flags.push(mt!(models_tool::FLAG_LOADED));
            }
            if !m.installed {
                flags.push(mt!(models_tool::FLAG_NOT_INSTALLED));
            }
            if let Some(v) = &m.voice {
                flags.push(if v.clones {
                    mt!(models_tool::FLAG_CLONES)
                } else {
                    mt!(models_tool::FLAG_PRESETS, count = v.presets.len())
                });
                flags.push(m.licence.clone());
            }
            let meta = match (m.loaded, m.live_resident_bytes) {
                (Some(true), Some(b)) => Some(mt!(models_tool::META_NOW, size = gb(b))),
                _ => m
                    .memory
                    .max_bytes
                    .map(|b| mt!(models_tool::META_NEEDS, size = gb(b))),
            };
            let mut item = json!({
                "id": format!("{prefix}{i}"),
                "title": cut(&m.name, 200),
                "subtitle": cut(&flags.join(" · "), 300),
            });
            if let Some(meta) = meta {
                item["meta"] = json!(meta);
            }
            mark_item(&mut item, &x.roles);
            item
        })
        .collect();
    json!({"id": id, "type": "list", "props": {"items": items, "select": "none"}})
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::facts::{ReportInputs, build};

    pub fn facts() -> ModelFacts {
        let dir = tempfile::tempdir().unwrap();
        let inputs = ReportInputs {
            models_root: dir.path().to_path_buf(),
            voice_installed: vec![
                (cs_engine::ModelId::Omnivoice, true),
                (cs_engine::ModelId::Zonos3Mini, true),
            ],
            voice_active: Some(cs_engine::ModelId::Zonos3Mini),
            stt_active: Some("whisper-large-v3-turbo-q5_0".into()),
            stt_loaded: Some("whisper-large-v3-turbo-q5_0".into()),
            llm_selected: Some("gemma-4-12b-it-q4_k_m".into()),
            processes: vec![("zonos3-server".into(), 7)],
            app_pid: Some(1),
            total_bytes: Some(17_179_869_184),
            available_bytes: Some(5_340_000_000),
            ..Default::default()
        };
        let report = build(&inputs, &|pid| match pid {
            7 => Some(1_612_000_000),
            1 => Some(1_250_000_000),
            _ => None,
        });
        ModelFacts {
            report,
            brain: Some(BrainInfo {
                provider: "claude-cli".into(),
                provider_name: "Claude Code (CLI)".into(),
                model: "claude-opus-5-5".into(),
                model_name: None,
                effort: Some("high".into()),
                runs_on: "Anthropic's servers".into(),
                uses_local_memory: false,
                cli: Some("Claude Code".into()),
                cli_version: Some("2.1.330".into()),
                web: true,
                web_how: Some("Claude Code's WebSearch and WebFetch".into()),
            }),
        }
    }

    #[test]
    fn summary_is_short_and_spoken_in_gb() {
        let f = facts();
        let (kept, left) = select(&f.report, &DescribeModelsArgs::default());
        assert!(
            left.len() > 10,
            "not installed ones are left out by default"
        );
        // Installed in the facts: the two voice models; in use: Whisper and
        // Gemma (selected, not installed).
        assert!(kept.iter().any(|m| m.id == "zonos3-mini"));
        let s = summary(&f, &kept, false);
        assert_eq!(
            s,
            "Brain: Claude Code (CLI), model claude-opus-5-5, effort high (Claude Code 2.1.330), \
             on Anthropic's servers, no local memory. Loaded now: ZONOS3-Mini 1.6 GB, Whisper \
             large-v3-turbo q5_0 (inside the app). Machine: 17.2 GB total, 5.3 GB available. \
             The app itself: 1.2 GB."
        );
        assert!(s.len() < 400);
        let one = DescribeModelsArgs {
            model_id: Some("gemma-4-12b-it-q4_k_m".into()),
            ..Default::default()
        };
        let (kept, _) = select(&f.report, &one);
        assert_eq!(
            summary(&f, &kept, true),
            "Gemma 4 12B it (Q4_K_M) (language model): needs 8.0 to 9.5 GB (measured); not \
             loaded, it would not fit now (5.3 GB available); not installed. Machine: 17.2 GB \
             total, 5.3 GB available."
        );
        let est = DescribeModelsArgs {
            model_id: Some("whisper-base".into()),
            ..Default::default()
        };
        let (kept, _) = select(&f.report, &est);
        assert!(summary(&f, &kept, true).contains("needs 0.4 GB (estimated)"));
    }

    #[test]
    fn the_scene_is_a_valid_list() {
        let f = facts();
        let (kept, _) = select(
            &f.report,
            &DescribeModelsArgs {
                include_available: true,
                ..Default::default()
            },
        );
        let sc = scene(&ordered(kept.clone(), None, None), &[]);
        let stage = crate::stage::Stage::new("en");
        stage
            .show(&sc, Some("Models"), crate::stage::scene::Allow::Blocks)
            .expect("valid for ui_show");
        // The voice models: the one in use (ZONOS3-Mini, loaded) first.
        let first = &sc["children"][0]["props"]["items"];
        assert_eq!(first[0]["title"], "ZONOS3-Mini");
        assert_eq!(first[0]["current"], true);
        assert_eq!(first[1]["title"], "OmniVoice");
        // Then those that can be installed, in their own group.
        let more = &sc["children"][2]["props"]["items"];
        assert!(more.as_array().unwrap().len() > 10);
        assert!(
            more.as_array()
                .unwrap()
                .iter()
                .all(|i| i.get("current").is_none())
        );
    }

    #[test]
    fn the_assistant_voice_model_comes_first_and_the_default_is_marked() {
        let f = facts();
        let (kept, _) = select(
            &f.report,
            &DescribeModelsArgs {
                include_available: true,
                ..Default::default()
            },
        );
        let storage: Vec<&str> = kept.iter().map(|m| m.id.as_str()).collect();
        let o = ordered(kept.clone(), Some("omnivoice"), Some("zonos3-mini"));
        let ids: Vec<&str> = o.iter().map(|m| m.item.id.as_str()).collect();
        assert_eq!(&ids[..2], ["omnivoice", "zonos3-mini"]);
        assert_eq!(o[0].roles, [Role::InUse]);
        assert_eq!(o[1].roles, [Role::Default]);
        // The families keep their order; in each the one in use first.
        let fam = |v: &[&ModelFact]| {
            let mut f: Vec<Family> = Vec::new();
            for m in v {
                if f.last() != Some(&m.family) {
                    f.push(m.family);
                }
            }
            f
        };
        let after: Vec<&ModelFact> = o.iter().map(|m| m.item).collect();
        assert_eq!(fam(&after), fam(&kept));
        assert_eq!(ids.len(), storage.len());
        let stt: Vec<&&ModelFact> = after
            .iter()
            .filter(|m| m.family == Family::SpeechToText)
            .collect();
        assert!(stt[0].in_use, "the active speech-to-text model first");
        let sc = scene(&o, &[]);
        let items = &sc["children"][0]["props"]["items"];
        assert_eq!(items[0]["current"], true);
        assert_eq!(items[1]["current"], "default");
        assert!(
            items[1]["subtitle"]
                .as_str()
                .unwrap()
                .contains("default for new voices")
        );
    }
}
