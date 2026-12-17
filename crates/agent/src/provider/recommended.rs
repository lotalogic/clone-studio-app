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

//! The model (and effort) recommended for a conversation with each
//! provider: the best trade between response time and intelligence for a
//! voice chatbot that calls tools. The user asked for it on 2026-11-25
//! ("quand on installe un LLM il faut choisir le plus rapide, enfin celui
//! qui a le meilleur rapport temps de réponse / intelligence pour un
//! chatbot").
//!
//! Each vendor's own fast tier, at the lowest effort that still calls tools
//! reliably (`low`; the local model's thinking `off`):
//!
//! - Claude Code: the `haiku` alias (Claude Code's own note: "Fastest for
//!   quick answers"; it runs `claude-haiku-5-5`, `cli::models`), `--effort
//!   low`. The alias, not the full id, so a newer Claude Code that moves it
//!   is followed.
//! - Anthropic API: `claude-haiku-5-5` (the Haiku tier, Anthropic's fastest
//!   model in its models overview), effort `low`.
//! - Gemini API: `gemini-3.8-flash` (the stable Flash tier, Google's fast
//!   model on its models page; Flash-Lite and previews left out), thinking
//!   level `low` (it takes no `minimal`).
//! - ChatGPT via Codex prefers [`CODEX_CONVERSATION_MODEL`] when listed.
//! - OpenAI API and Codex fallback: [`OPENAI_CONVERSATION_MODEL`] (`gpt-6-luna`)
//!   when the provider lists it, effort `low` (the user's choice of
//!   2026-11-25: "change le modèle par défaut en GPT-6 Luna"). Codex's
//!   catalog calls it "Fast and affordable model for easier tasks", and
//!   public benchmarks put Luna at about half Sol's time to first token and
//!   nearly twice its output speed: what a spoken assistant needs, where
//!   Sol (Codex's own default, "go-to model for coding") makes the user
//!   wait. Not listed: the newest of the Luna tier ([`OPENAI_FAST_TIER`];
//!   in Codex's own order, the ones it calls "legacy" only when no other
//!   Luna is listed), then the `*-mini` tier, then (Codex) a model its
//!   catalog describes as fast. Nothing fetched: none, since the account
//!   may not offer these ids.
//! - Local: Gemma 4 12B, the registry's default, thinking off.
//! - Custom endpoint: none (its models are unknown).
//!
//! Tables checked 2026-11-25. To refresh: Claude Code's aliases and notes
//! as in `cli::models::CLAUDE_CODE_MODELS`; Anthropic's models overview;
//! Google's Gemini models page (the newest stable "Flash", not "Flash-Lite");
//! OpenAI's models page for the current `*-mini`; Codex's catalog (`codex
//! debug models`, or `~/.codex/models_cache.json`) for its fast tier, whose
//! description says "fast" without "legacy", for
//! [`OPENAI_CONVERSATION_MODEL`] and [`OPENAI_FAST_TIER`]. Only ids already
//! in the app's tables go in [`table`].
//!
//! Where a list was fetched (an API's models endpoint, `codex debug
//! models`), only a listed id is recommended: the table's id when listed,
//! else the first fit by [`rule`]; nothing listed fits: none.

use super::ProviderKind;
use super::catalog::{ProviderModel, effort_options};

/// A provider's recommendation for conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recommended {
    pub model: String,
    /// The level to set with it; `None` when the model takes none.
    pub effort: Option<String>,
}

/// The effort a conversation runs at: the lowest that still does tool
/// calling reliably.
pub const CONVERSATION_EFFORT: &str = "low";

/// Preferred for ChatGPT only when advertised by the account.
const CODEX_CONVERSATION_MODEL: &str = "gpt-6.3-astra";
/// The OpenAI API preference and Codex fallback.
pub const OPENAI_CONVERSATION_MODEL: &str = "gpt-6-luna";
/// The name of that fast tier, for a list without the exact id.
pub const OPENAI_FAST_TIER: &str = "luna";

/// The app's own choice per provider (dated above).
pub fn table(kind: ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::ClaudeCli => Some("haiku"),
        ProviderKind::Anthropic => Some("claude-haiku-5-5"),
        ProviderKind::Google => Some("gemini-3.8-flash"),
        ProviderKind::Local => Some("gemma-4-12b-it-q4_k_m"),
        // Antigravity CLI: its list is the account's, and nothing was
        // measured that would name one of them.
        ProviderKind::Openai
        | ProviderKind::CodexCli
        | ProviderKind::AgyCli
        | ProviderKind::OpencodeCli
        | ProviderKind::Custom => None,
    }
}

/// What an id must and must not contain to be a provider's fast tier.
struct Rule {
    any_of: &'static [&'static str],
    none_of: &'static [&'static str],
}

/// The name rule for a fetched list, per provider; `None`: the table only.
fn rule(kind: ProviderKind) -> Option<Rule> {
    match kind {
        ProviderKind::Anthropic | ProviderKind::ClaudeCli => Some(Rule {
            any_of: &["haiku"],
            none_of: &[],
        }),
        ProviderKind::Google => Some(Rule {
            any_of: &["flash"],
            none_of: &[
                "lite", "preview", "exp", "image", "tts", "live", "audio", "thinking",
            ],
        }),
        ProviderKind::Openai | ProviderKind::CodexCli => Some(Rule {
            any_of: &["mini"],
            none_of: &[
                "nano",
                "realtime",
                "audio",
                "search",
                "transcribe",
                "tts",
                "image",
                "embedding",
                "codex",
            ],
        }),
        ProviderKind::Local
        | ProviderKind::Custom
        | ProviderKind::AgyCli
        | ProviderKind::OpencodeCli => None,
    }
}

/// OpenAI's fast tier among `listed`: the preferred id, else the newest of
/// its tier (Codex: first in its catalog's order; current generation before
/// a model described as "legacy").
fn openai_fast_tier(kind: ProviderKind, listed: &[ProviderModel], rule: &Rule) -> Option<String> {
    if listed.iter().any(|m| m.id == OPENAI_CONVERSATION_MODEL) {
        return Some(OPENAI_CONVERSATION_MODEL.to_string());
    }
    let tier = Rule {
        any_of: &[OPENAI_FAST_TIER],
        none_of: rule.none_of,
    };
    let legacy = |m: &ProviderModel| {
        m.note
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().contains("legacy"))
    };
    let lunas: Vec<&ProviderModel> = listed.iter().filter(|m| fits(&tier, &m.id)).collect();
    let current: Vec<&ProviderModel> = lunas.iter().copied().filter(|m| !legacy(m)).collect();
    let pool = if current.is_empty() { lunas } else { current };
    if kind == ProviderKind::CodexCli {
        return pool.first().map(|m| m.id.clone());
    }
    pool.into_iter()
        .max_by_key(|m| {
            let (dated, v) = version(&m.id);
            (!dated, v)
        })
        .map(|m| m.id.clone())
}

fn fits(rule: &Rule, id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    rule.any_of.iter().any(|p| id.contains(p)) && !rule.none_of.iter().any(|p| id.contains(p))
}

/// The digit runs of an id, as a version to compare (`gemini-3.8-flash` →
/// [3, 8]); and whether it is a dated snapshot (a run of 4 digits or more:
/// `gpt-4o-mini-2024-07-18`, `claude-haiku-4-5-20251001`).
fn version(id: &str) -> (bool, Vec<u64>) {
    let runs: Vec<&str> = id
        .split(|c: char| !c.is_ascii_digit())
        .filter(|r| !r.is_empty())
        .collect();
    let dated = runs.iter().any(|r| r.len() >= 4);
    (dated, runs.iter().filter_map(|r| r.parse().ok()).collect())
}

/// The recommended model of `kind` among `listed` (what it listed, or the
/// app's suggestions; empty: nothing known, the table's id is used).
pub fn recommended(kind: ProviderKind, listed: &[ProviderModel]) -> Option<Recommended> {
    let model = pick(kind, listed)?;
    let api = listed
        .iter()
        .find(|m| m.id == model)
        .and_then(|m| m.efforts.as_deref());
    let options = effort_options(kind, &model, api);
    let wanted = if kind == ProviderKind::Local {
        "off"
    } else {
        CONVERSATION_EFFORT
    };
    let effort = options
        .levels
        .iter()
        .any(|l| l == wanted)
        .then(|| wanted.to_string());
    Some(Recommended { model, effort })
}

fn pick(kind: ProviderKind, listed: &[ProviderModel]) -> Option<String> {
    let preferred = table(kind);
    if listed.is_empty() {
        return preferred.map(String::from);
    }
    if let Some(id) = preferred.filter(|id| listed.iter().any(|m| m.id == *id)) {
        return Some(id.to_string());
    }
    if kind == ProviderKind::CodexCli && listed.iter().any(|m| m.id == CODEX_CONVERSATION_MODEL) {
        return Some(CODEX_CONVERSATION_MODEL.into());
    }
    let rule = rule(kind)?;
    if matches!(kind, ProviderKind::Openai | ProviderKind::CodexCli)
        && let Some(id) = openai_fast_tier(kind, listed, &rule)
    {
        return Some(id);
    }
    if kind == ProviderKind::CodexCli {
        // Codex's catalog is in its own order of preference: the first
        // `*-mini`, else the first it describes as fast.
        return listed
            .iter()
            .find(|m| fits(&rule, &m.id))
            .or_else(|| {
                listed.iter().find(|m| {
                    m.note.as_deref().is_some_and(|n| {
                        let n = n.to_ascii_lowercase();
                        n.contains("fast") || n.contains("quick")
                    })
                })
            })
            .map(|m| m.id.clone());
    }
    // An API's list is in no useful order: the newest fit, a dated
    // snapshot only when no alias fits.
    listed
        .iter()
        .filter(|m| fits(&rule, &m.id))
        .max_by_key(|m| {
            let (dated, v) = version(&m.id);
            (!dated, v)
        })
        .map(|m| m.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::catalog::suggested_model_list;

    fn ids(list: &[&str]) -> Vec<ProviderModel> {
        list.iter().map(|id| ProviderModel::id_only(*id)).collect()
    }

    fn rec(kind: ProviderKind, list: &[ProviderModel]) -> Option<(String, Option<String>)> {
        recommended(kind, list).map(|r| (r.model, r.effort))
    }

    fn some(m: &str, e: Option<&str>) -> Option<(String, Option<String>)> {
        Some((m.into(), e.map(String::from)))
    }

    #[test]
    fn tables_with_nothing_fetched() {
        for kind in ProviderKind::ALL {
            let r = rec(kind, &suggested_model_list(kind));
            let want = match kind {
                ProviderKind::ClaudeCli => some("haiku", Some("low")),
                ProviderKind::Anthropic => some("claude-haiku-5-5", Some("low")),
                ProviderKind::Google => some("gemini-3.8-flash", Some("low")),
                ProviderKind::Local => some("gemma-4-12b-it-q4_k_m", Some("off")),
                // No fast tier in OpenAI's suggestions; Codex and
                // Antigravity CLI list their own.
                ProviderKind::Openai
                | ProviderKind::CodexCli
                | ProviderKind::AgyCli
                | ProviderKind::OpencodeCli
                | ProviderKind::Custom => None,
            };
            assert_eq!(r, want, "{kind:?}");
        }
        // Nothing listed at all: the table.
        assert_eq!(
            rec(ProviderKind::Anthropic, &[]),
            some("claude-haiku-5-5", Some("low"))
        );
        assert_eq!(rec(ProviderKind::Openai, &[]), None);
        // Every table id is in the app's own lists.
        for kind in [
            ProviderKind::ClaudeCli,
            ProviderKind::Anthropic,
            ProviderKind::Google,
        ] {
            let id = table(kind).unwrap();
            assert!(
                suggested_model_list(kind).iter().any(|m| m.id == id),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn fetched_lists_by_rule() {
        // The table's id when listed.
        let l = ids(&["claude-opus-5-5", "claude-haiku-4-5", "claude-haiku-5-5"]);
        assert_eq!(
            rec(ProviderKind::Anthropic, &l).unwrap().0,
            "claude-haiku-5-5"
        );
        // Else the newest Haiku, an alias before a dated snapshot; Haiku 4.5
        // takes no effort.
        let l = ids(&[
            "claude-haiku-4-5-20251001",
            "claude-haiku-4-5",
            "claude-opus-5",
        ]);
        assert_eq!(
            rec(ProviderKind::Anthropic, &l),
            some("claude-haiku-4-5", None)
        );
        // Not listed, nothing fits: none (never an id the key cannot use).
        assert_eq!(
            rec(ProviderKind::Anthropic, &ids(&["claude-opus-5-5"])),
            None
        );

        // OpenAI: the newest undated mini; nano, audio, codex... left out.
        let l = ids(&[
            "gpt-4o-mini-2024-07-18",
            "gpt-5-mini",
            "gpt-5.4-mini",
            "gpt-5.4-nano",
            "gpt-6-mini-realtime",
            "gpt-6.2-astra",
        ]);
        assert_eq!(
            rec(ProviderKind::Openai, &l),
            some("gpt-5.4-mini", Some("low"))
        );
        assert_eq!(rec(ProviderKind::Openai, &ids(&["gpt-6.2-astra"])), None);

        // Gemini: the newest stable Flash, not Flash-Lite nor a preview.
        let l = ids(&[
            "gemini-2.5-flash",
            "gemini-3.5-flash-lite",
            "gemini-3-flash-preview",
            "gemini-3.6-flash",
            "gemini-4-neon",
        ]);
        assert_eq!(
            rec(ProviderKind::Google, &l),
            some("gemini-3.6-flash", Some("low"))
        );
        let l = ids(&["gemini-3.8-flash", "gemini-4-neon"]);
        assert_eq!(rec(ProviderKind::Google, &l).unwrap().0, "gemini-3.8-flash");
    }

    #[test]
    fn chatgpt_prefers_listed_astra_with_low_effort() {
        let mut list = ids(&["gpt-6-luna", "gpt-6.3-astra"]);
        list[1].efforts = Some(vec!["medium".into(), "low".into()]);
        list[1].default_effort = Some("medium".into());
        assert_eq!(
            rec(ProviderKind::CodexCli, &list),
            some("gpt-6.3-astra", Some("low"))
        );
        assert_eq!(rec(ProviderKind::Openai, &list).unwrap().0, "gpt-6-luna");
        list[1].efforts = Some(vec!["medium".into()]);
        assert_eq!(
            rec(ProviderKind::CodexCli, &list),
            some("gpt-6.3-astra", None)
        );
        assert_eq!(
            rec(ProviderKind::CodexCli, &list[..1]).unwrap().0,
            "gpt-6-luna"
        );
    }

    #[test]
    fn codex_catalog_by_rule() {
        let model = |id: &str, note: &str, efforts: &[&str]| ProviderModel {
            note: Some(note.into()),
            efforts: Some(efforts.iter().map(|e| e.to_string()).collect()),
            ..ProviderModel::id_only(id)
        };
        // Catalog order: the first mini.
        let l = vec![
            model("gpt-6.2-sol", "Frontier model", &["low", "medium"]),
            model("gpt-6-luna-mini", "Smaller", &["low", "medium"]),
            model("gpt-6-mini", "Older small", &["low"]),
        ];
        assert_eq!(
            rec(ProviderKind::CodexCli, &l),
            some("gpt-6-luna-mini", Some("low"))
        );
        // No mini: the first one Codex describes as fast; its own levels.
        let l = vec![
            model("gpt-6.2-sol", "Frontier model", &["low", "medium"]),
            model("gpt-6-luna", "Fast and capable", &["medium", "high"]),
        ];
        assert_eq!(rec(ProviderKind::CodexCli, &l), some("gpt-6-luna", None));
        // Nothing fits: none (Codex's own first model stays the default).
        let l = vec![model("gpt-6.2-sol", "Frontier model", &["low"])];
        assert_eq!(rec(ProviderKind::CodexCli, &l), None);
    }

    /// Codex's catalog as fetched on 2026-11-25 (`models_cache.json`, the
    /// listed models in its order), each with its description and levels.
    fn codex_catalog_2026_11_25() -> Vec<ProviderModel> {
        let all = ["low", "medium", "high", "xhigh", "max", "ultra"];
        let no_ultra = &all[..5];
        [
            (
                "gpt-6.2-sol",
                "Fast, go-to model for coding and everyday work.",
                &all[..],
            ),
            (
                "gpt-6.2-astra",
                "Our most capable model for complex coding and professional work.",
                &all[..],
            ),
            (
                "gpt-6.1-terra",
                "Efficient model that excels at visual understanding and computer use.",
                &all[..],
            ),
            (
                "gpt-6.1-sol",
                "Previous generation model for coding and everyday work.",
                &all[..],
            ),
            (
                "gpt-6-astra",
                "Previous generation model for complex coding and professional work.",
                &all[..],
            ),
            (
                "gpt-6-sol",
                "Legacy model for coding and everyday work.",
                &all[..],
            ),
            (
                "gpt-6-luna",
                "Fast and affordable model for easier tasks.",
                no_ultra,
            ),
            (
                "gpt-5.6-sol",
                "Legacy model for coding and everyday work.",
                &all[..],
            ),
            (
                "gpt-5.6-terra",
                "Legacy balanced model for agentic coding.",
                &all[..],
            ),
            (
                "gpt-5.6-luna",
                "Legacy fast model for simpler tasks.",
                no_ultra,
            ),
        ]
        .into_iter()
        .map(|(id, note, efforts)| ProviderModel {
            note: Some(note.into()),
            efforts: Some(efforts.iter().map(|e| e.to_string()).collect()),
            ..ProviderModel::id_only(id)
        })
        .collect()
    }

    #[test]
    fn luna_for_codex_and_openai() {
        let today = codex_catalog_2026_11_25();
        // Today's catalog: GPT-6 Luna at its lowest level, not Codex's own
        // first model (Sol) that the "fast" description picked before.
        assert_eq!(
            rec(ProviderKind::CodexCli, &today),
            some("gpt-6-luna", Some("low"))
        );
        let without = |ids: &[&str]| -> Vec<ProviderModel> {
            today
                .iter()
                .filter(|m| !ids.contains(&m.id.as_str()))
                .cloned()
                .collect()
        };
        // Without it: a legacy Luna is still the fast tier...
        assert_eq!(
            rec(ProviderKind::CodexCli, &without(&["gpt-6-luna"]))
                .unwrap()
                .0,
            "gpt-5.6-luna"
        );
        // ...but a current one comes first, wherever Codex lists it.
        let mut l = without(&["gpt-6-luna"]);
        l.push(ProviderModel {
            note: Some("Fast model for everyday tasks.".into()),
            efforts: Some(vec!["low".into(), "medium".into()]),
            ..ProviderModel::id_only("gpt-6.5-luna")
        });
        assert_eq!(
            rec(ProviderKind::CodexCli, &l),
            some("gpt-6.5-luna", Some("low"))
        );
        // No Luna at all: the earlier rules (no mini here: "fast").
        assert_eq!(
            rec(
                ProviderKind::CodexCli,
                &without(&["gpt-6-luna", "gpt-5.6-luna"])
            )
            .unwrap()
            .0,
            "gpt-6.2-sol"
        );
        // The OpenAI API: the id when listed, else the newest Luna, else the
        // newest mini.
        let l = ids(&["gpt-6.2-astra", "gpt-5.4-mini", "gpt-6-luna"]);
        assert_eq!(rec(ProviderKind::Openai, &l).unwrap().0, "gpt-6-luna");
        let l = ids(&["gpt-5.6-luna", "gpt-6.5-luna", "gpt-5.4-mini"]);
        assert_eq!(rec(ProviderKind::Openai, &l).unwrap().0, "gpt-6.5-luna");
        // Nothing fetched: no id the account may not have.
        assert_eq!(rec(ProviderKind::CodexCli, &[]), None);
    }

    #[test]
    fn versions() {
        assert_eq!(version("gemini-3.8-flash"), (false, vec![3, 8]));
        assert!(version("claude-haiku-4-5-20251001").0);
        assert_eq!(rec(ProviderKind::Custom, &ids(&["gpt-5-mini"])), None);
    }
}
