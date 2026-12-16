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

//! What each provider offers: its models (fetched live from its models
//! endpoint when a key is set; suggestions otherwise, never the only
//! option), the effort levels a model accepts, and a connection test that
//! makes the cheapest authenticated call there is (listing models). Also
//! the custom provider (OpenAI-compatible chat completions on any URL).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

use super::config::{
    ANTHROPIC_EFFORTS, GOOGLE_EFFORTS, LOCAL_EFFORTS, OPENAI_EFFORTS, ProviderConfig,
};
use super::http::{self, HttpPolicy};
use super::{
    ChatProvider, ChatRequest, ChatResponse, ProviderError, ProviderKind, StreamEvent, anthropic,
    openai_responses,
};

/// `ProviderModel` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModel {
    pub id: String,
    /// As the provider names it, when it says.
    #[serde(default)]
    pub display_name: Option<String>,
    /// Context window in tokens, when the provider says.
    #[serde(default)]
    pub context_tokens: Option<u64>,
    /// Effort levels the provider says this model accepts (Anthropic's
    /// models endpoint does); `None` when unknown.
    #[serde(default)]
    pub efforts: Option<Vec<String>>,
    /// The level that applies when none is chosen, when the provider's own
    /// list tells it (see `cli::models::fold_levels` for a program whose
    /// list names one entry per level).
    #[serde(default)]
    pub default_effort: Option<String>,
    /// One line about the model, in English (Claude Code's or Codex's own
    /// description), when there is one.
    #[serde(default)]
    pub note: Option<String>,
    /// The key the UI translates `note` by (`fastest`, `earlier`...), when
    /// the note is the app's.
    #[serde(default)]
    pub note_key: Option<String>,
    /// An earlier version the provider still offers beside its current
    /// models, as its own list or table says (`cli::models`): a list may
    /// fold these away. Never read from the model's name or id.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    /// The variants the model is offered in, when the provider's list
    /// names one entry per variant (`cli::models::fold_variants`): each
    /// with the id requests use for it. `id` is then the first listed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<ModelVariant>,
}

/// One variant of a model: an entry of the provider's list, by its id
/// there, and what tells it from the model's other entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVariant {
    pub id: String,
    pub label: String,
}

impl ProviderModel {
    /// A model known by its id only (as listed by an OpenAI-compatible
    /// endpoint).
    pub fn id_only(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            display_name: None,
            context_tokens: None,
            efforts: None,
            default_effort: None,
            note: None,
            note_key: None,
            earlier: false,
            variants: Vec::new(),
        }
    }

    /// `id` names this model: its own id, or one of its variants'.
    pub fn is(&self, id: &str) -> bool {
        self.id == id || self.variants.iter().any(|v| v.id == id)
    }
}

/// A stored choice of `kind` (model id, effort level) as the app reads it
/// now. Only a provider whose stored ids changed shape answers something
/// else than what it was given (`cli::models::agy_selection`).
pub fn stored_selection(
    kind: ProviderKind,
    model: Option<String>,
    effort: Option<String>,
) -> (Option<String>, Option<String>) {
    match kind {
        ProviderKind::AgyCli => crate::cli::models::agy_selection(model, effort),
        _ => (model, effort),
    }
}

/// [`effort_options`] for a model as its provider listed it: the list's own
/// default level, when it gives one, is the default.
pub fn effort_options_of(
    kind: ProviderKind,
    model: &str,
    listed: Option<&ProviderModel>,
) -> EffortOptions {
    let mut o = effort_options(kind, model, listed.and_then(|m| m.efforts.as_deref()));
    if let Some(d) = listed
        .and_then(|m| m.default_effort.as_ref())
        .filter(|d| o.levels.contains(d))
    {
        o.default = Some(d.clone());
    }
    o
}

/// Claude models by their API ids, as Anthropic names them (models
/// overview and the Models API's `display_name`, checked 2026-11-24; the
/// same names are in Claude Code 2.1.331's catalog). Used where no list
/// with names was fetched: Claude Code, and Anthropic before a key is set.
const CLAUDE_NAMES: &[(&str, &str)] = &[
    ("claude-fable-5-2", "Claude Fable 5.2"),
    ("claude-fable-5-1", "Claude Fable 5.1"),
    ("claude-fable-5", "Claude Fable 5"),
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-opus-5", "Claude Opus 5"),
    ("claude-opus-4-8", "Claude Opus 4.8"),
    ("claude-opus-4-7", "Claude Opus 4.7"),
    ("claude-opus-4-6", "Claude Opus 4.6"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-sonnet-5", "Claude Sonnet 5"),
    ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
    ("claude-haiku-4-5", "Claude Haiku 4.5"),
];

/// Gemini models by their API ids, as Google names them, with the
/// `thinkingLevel`s each takes and its default level (models page and
/// thinking guide, read 2026-11-25). Shown before a key is set; the live
/// list (`models.list`, with `displayName`) replaces it.
pub const GEMINI_MODELS: &[(&str, &str, &[&str], &str)] = &[
    (
        "gemini-3.8-flash",
        "Gemini 3.8 Flash",
        &["low", "medium", "high"],
        "medium",
    ),
    (
        "gemini-4-hydrogen",
        "Gemini 4 Hydrogen",
        &["low", "medium", "high", "xhigh"],
        "high",
    ),
    (
        "gemini-4-neon",
        "Gemini 4 Neon",
        &["low", "medium", "high", "xhigh"],
        "high",
    ),
    (
        "gemini-4-argon",
        "Gemini 4 Argon",
        &["low", "medium", "high"],
        "medium",
    ),
    (
        "gemini-4-carbon",
        "Gemini 4 Carbon",
        &["low", "medium", "high"],
        "medium",
    ),
    (
        "gemini-3.6-flash",
        "Gemini 3.6 Flash",
        &["minimal", "low", "medium", "high"],
        "medium",
    ),
    (
        "gemini-3.5-flash-lite",
        "Gemini 3.5 Flash-Lite",
        &["minimal", "low", "medium", "high"],
        "minimal",
    ),
    (
        "gemini-3.1-flash-lite",
        "Gemini 3.1 Flash-Lite",
        &["minimal", "low", "medium", "high"],
        "minimal",
    ),
    (
        "gemini-3.1-pro-preview",
        "Gemini 3.1 Pro (preview)",
        &["low", "medium", "high"],
        "high",
    ),
    (
        "gemini-3-flash-preview",
        "Gemini 3 Flash (preview)",
        &["minimal", "low", "medium", "high"],
        "high",
    ),
    (
        "gemini-2.5-pro",
        "Gemini 2.5 Pro",
        &["low", "medium", "high"],
        "medium",
    ),
    (
        "gemini-2.5-flash",
        "Gemini 2.5 Flash",
        &["low", "medium", "high"],
        "medium",
    ),
];

fn gemini(
    id: &str,
) -> Option<&'static (
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
)> {
    GEMINI_MODELS.iter().find(|m| m.0 == id)
}

/// The name of a Claude model id (`claude-haiku-5-5` → "Claude Haiku
/// 5.5"), also for a dated snapshot of it (`claude-haiku-4-5-20251001`).
pub fn claude_name(id: &str) -> Option<&'static str> {
    CLAUDE_NAMES.iter().find_map(|(k, name)| {
        let dated = id
            .strip_prefix(k)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|d| d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()));
        (id == *k || dated).then_some(*name)
    })
}

/// The models to offer for `kind` when nothing was fetched: Claude Code's
/// table, Anthropic's current family by name, OpenAI's current ids.
pub fn suggested_model_list(kind: ProviderKind) -> Vec<ProviderModel> {
    if kind == ProviderKind::ClaudeCli {
        return crate::cli::models::claude_code_models();
    }
    suggested_models(kind)
        .into_iter()
        .map(|id| ProviderModel {
            display_name: match kind {
                ProviderKind::Anthropic => claude_name(id).map(String::from),
                ProviderKind::Google => gemini(id).map(|m| m.1.to_string()),
                _ => None,
            },
            ..ProviderModel::id_only(id)
        })
        .collect()
}

/// A model's human name: what the provider listed (`listed`), else the
/// app's tables (Claude Code's aliases, Claude ids). `None`: only the id is
/// known. The one source for the settings, `list_brains`, the brain
/// chooser, `describe_models` and the system prompt's brain line.
pub fn model_name(kind: ProviderKind, id: &str, listed: &[ProviderModel]) -> Option<String> {
    if let Some(name) = listed
        .iter()
        .find(|m| m.is(id))
        .and_then(|m| m.display_name.clone())
    {
        return Some(name);
    }
    match kind {
        ProviderKind::ClaudeCli => {
            claude_name(crate::cli::models::claude_code_target(id)).map(String::from)
        }
        ProviderKind::Anthropic => claude_name(id).map(String::from),
        ProviderKind::Google => gemini(id).map(|m| m.1.to_string()),
        _ => None,
    }
}

/// `EffortSource` in api.ts: how sure the list of levels is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum EffortSource {
    /// From the provider's models endpoint for this very model.
    ModelsApi,
    /// From the provider's documentation (checked 2026-11-20).
    Documented,
    /// The API's whole vocabulary; this model may reject some levels (the
    /// request then fails with `unsupported-effort`).
    Unverified,
    /// The provider has no effort setting.
    NotApplicable,
}

/// `EffortOptions` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffortOptions {
    /// Levels to offer, lowest first. Empty when not applicable. Choosing
    /// none (null) always works: the parameter is then not sent.
    pub levels: Vec<String>,
    /// What applies when no level is chosen, when known.
    pub default: Option<String>,
    pub source: EffortSource,
    /// The request field it maps to, for the UI's tooltip.
    pub parameter: Option<&'static str>,
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Anthropic models with documented effort levels (Effort page,
/// 2026-11-20): `xhigh` and `max` are not on every model.
fn anthropic_documented(model: &str) -> Option<Vec<&'static str>> {
    let full = vec!["low", "medium", "high", "xhigh", "max"];
    let no_xhigh = vec!["low", "medium", "high", "max"];
    let m = model;
    let starts = |p: &str| m == p || m.starts_with(&format!("{p}-"));
    if [
        "claude-fable-5",
        "claude-mythos-5",
        "claude-opus-5",
        "claude-sonnet-5",
        "claude-haiku-5-5",
        "claude-opus-4-8",
        "claude-opus-4-7",
    ]
    .iter()
    .any(|p| starts(p))
    {
        return Some(full);
    }
    if [
        "claude-opus-4-6",
        "claude-sonnet-4-6",
        "claude-mythos-preview",
    ]
    .iter()
    .any(|p| starts(p))
    {
        return Some(no_xhigh);
    }
    if starts("claude-opus-4-5") {
        return Some(vec!["low", "medium", "high"]);
    }
    if starts("claude-sonnet-4-5") || starts("claude-haiku-4-5") {
        return Some(vec![]);
    }
    None
}

/// OpenAI levels a model rejects, per the Reasoning guide (2026-11-20).
fn openai_documented_exclusions(model: &str) -> Option<&'static [&'static str]> {
    if model.starts_with("gpt-6.1-sol") {
        Some(&["none", "minimal"])
    } else if model.starts_with("gpt-6.2-astra")
        || model.starts_with("gpt-6.2-sol")
        || model.starts_with("gpt-6-astra")
    {
        Some(&["none"])
    } else {
        None
    }
}

/// The effort levels to offer for `model` of `kind`. `api_efforts`: what the
/// provider's models endpoint said for this model, when it did.
pub fn effort_options(
    kind: ProviderKind,
    model: &str,
    api_efforts: Option<&[String]>,
) -> EffortOptions {
    match kind {
        ProviderKind::Local => EffortOptions {
            levels: strings(&LOCAL_EFFORTS),
            default: Some("off".into()),
            source: EffortSource::Documented,
            parameter: Some("chat_template_kwargs.enable_thinking"),
        },
        // opencode: its levels are model variants (`#high`), not offered.
        ProviderKind::Custom | ProviderKind::OpencodeCli => EffortOptions {
            levels: vec![],
            default: None,
            source: EffortSource::NotApplicable,
            parameter: None,
        },
        // Antigravity CLI: the levels are those its own list gave for the
        // model (`cli::models::fold_levels`); none listed, none to choose.
        ProviderKind::AgyCli => match api_efforts.filter(|l| !l.is_empty()) {
            Some(levels) => EffortOptions {
                levels: levels.to_vec(),
                default: None,
                source: EffortSource::ModelsApi,
                parameter: Some("session/set_model"),
            },
            None => EffortOptions {
                levels: vec![],
                default: None,
                source: EffortSource::NotApplicable,
                parameter: None,
            },
        },
        // From `claude --help`. With no choice the app passes `low`: a voice
        // assistant wants its first words quickly.
        ProviderKind::ClaudeCli => EffortOptions {
            levels: strings(&crate::cli::command::CLAUDE_EFFORTS),
            default: Some(CLI_DEFAULT_EFFORT.into()),
            source: EffortSource::Documented,
            parameter: Some("--effort"),
        },
        // From Codex's own catalog for this model when it was listed.
        ProviderKind::CodexCli => {
            let (levels, source) = match api_efforts {
                Some(a) => (a.to_vec(), EffortSource::ModelsApi),
                None => (
                    strings(&crate::cli::command::CODEX_EFFORTS),
                    EffortSource::Unverified,
                ),
            };
            EffortOptions {
                default: levels
                    .iter()
                    .any(|l| l == CLI_DEFAULT_EFFORT)
                    .then(|| CLI_DEFAULT_EFFORT.into()),
                levels,
                source,
                parameter: Some("model_reasoning_effort"),
            }
        }
        ProviderKind::Anthropic => {
            let default =
                if model.starts_with("claude-opus-5-5") || model.starts_with("claude-haiku-5-5") {
                    "medium"
                } else {
                    "high"
                };
            let (levels, source) = match (api_efforts, anthropic_documented(model)) {
                (Some(a), _) => (a.to_vec(), EffortSource::ModelsApi),
                (None, Some(d)) => (strings(&d), EffortSource::Documented),
                (None, None) => (strings(&ANTHROPIC_EFFORTS), EffortSource::Unverified),
            };
            if levels.is_empty() {
                return EffortOptions {
                    levels,
                    default: None,
                    source: EffortSource::NotApplicable,
                    parameter: None,
                };
            }
            EffortOptions {
                levels,
                default: Some(default.into()),
                source,
                parameter: Some("output_config.effort"),
            }
        }
        ProviderKind::Google => {
            let (levels, default, source) = match gemini(model) {
                Some(m) => (
                    strings(m.2),
                    Some(m.3.to_string()),
                    EffortSource::Documented,
                ),
                None => (
                    strings(&GOOGLE_EFFORTS[1..4]),
                    None,
                    EffortSource::Unverified,
                ),
            };
            EffortOptions {
                levels,
                default,
                source,
                parameter: Some("generationConfig.thinkingConfig.thinkingLevel"),
            }
        }
        ProviderKind::Openai => {
            let (levels, source) = match openai_documented_exclusions(model) {
                Some(ex) => (
                    OPENAI_EFFORTS
                        .iter()
                        .filter(|e| !ex.contains(e))
                        .map(|e| e.to_string())
                        .collect(),
                    EffortSource::Documented,
                ),
                None => (strings(&OPENAI_EFFORTS), EffortSource::Unverified),
            };
            EffortOptions {
                levels,
                default: Some("medium".into()),
                source,
                parameter: Some("reasoning.effort"),
            }
        }
    }
}

/// The effort a CLI provider runs with when none is chosen.
pub const CLI_DEFAULT_EFFORT: &str = "low";

/// Starting points shown before a key is set or when the list cannot be
/// fetched. The live list replaces them; any id can also be typed.
pub fn suggested_models(kind: ProviderKind) -> Vec<&'static str> {
    match kind {
        // Claude Code's table (it cannot list models), its default first.
        ProviderKind::ClaudeCli => crate::cli::models::CLAUDE_CODE_MODELS
            .iter()
            .map(|m| m.id)
            .collect(),
        // Listed from Codex itself (`codex debug models`), from
        // Antigravity CLI (`agy models`) and from opencode (`opencode models`).
        ProviderKind::CodexCli | ProviderKind::AgyCli | ProviderKind::OpencodeCli => vec![],
        // Claude 5 family, per the models overview (2026-11-20).
        ProviderKind::Anthropic => vec![
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
        ],
        // Model names used in OpenAI's current guides (2026-11-20).
        ProviderKind::Openai => vec!["gpt-6.2-astra", "gpt-5.5"],
        // Gemini's current models (models page, 2026-11-25), the stable
        // fast one first: a voice assistant wants its first words quickly.
        ProviderKind::Google => GEMINI_MODELS.iter().take(7).map(|m| m.0).collect(),
        ProviderKind::Local | ProviderKind::Custom => vec![],
    }
}

/// The default model for a provider with nothing chosen yet.
pub fn default_model(kind: ProviderKind) -> Option<&'static str> {
    suggested_models(kind).first().copied()
}

fn anthropic_model(v: &Value) -> Option<ProviderModel> {
    let id = v.get("id")?.as_str()?.to_string();
    let efforts = v.pointer("/capabilities/effort").and_then(|e| {
        e.get("supported").and_then(Value::as_bool).map(|on| {
            if !on {
                return vec![];
            }
            ANTHROPIC_EFFORTS
                .iter()
                .filter(|l| {
                    e.get(**l)
                        .and_then(|x| x.get("supported"))
                        .and_then(Value::as_bool)
                        == Some(true)
                })
                .map(|l| l.to_string())
                .collect()
        })
    });
    Some(ProviderModel {
        id,
        display_name: v
            .get("display_name")
            .and_then(Value::as_str)
            .map(String::from),
        context_tokens: v
            .get("max_input_tokens")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0),
        efforts,
        default_effort: None,
        note: None,
        note_key: None,
        earlier: false,
        variants: Vec::new(),
    })
}

async fn get_json(
    req: reqwest::RequestBuilder,
    cancel: &CancellationToken,
) -> Result<Value, ProviderError> {
    let send = tokio::time::timeout(std::time::Duration::from_secs(30), req.send());
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        r = send => r.map_err(|_| ProviderError::Timeout("no answer within 30 s".into()))?
            .map_err(|e| ProviderError::Network(e.to_string()))?,
    };
    let status = resp.status().as_u16();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| ProviderError::Network(e.to_string()))?;
    if !(200..300).contains(&status) {
        return Err(http::classify(
            status,
            None,
            &http::parse_error_body(&bytes),
        ));
    }
    serde_json::from_slice(&bytes).map_err(|e| ProviderError::Protocol(e.to_string()))
}

/// Lists the models of a provider. `base`: the API base (pinned for
/// Anthropic and OpenAI; tests pass a local one).
pub async fn list_models_at(
    kind: ProviderKind,
    base: &str,
    api_key: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Vec<ProviderModel>, ProviderError> {
    let client = http::client(&HttpPolicy::default(), base.starts_with("http://"));
    let base = base.trim_end_matches('/');
    let mut out = Vec::new();
    match kind {
        ProviderKind::Anthropic => {
            let key = api_key.ok_or_else(|| {
                ProviderError::NotConfigured("No API key is set for Anthropic (Claude).".into())
            })?;
            let mut after: Option<String> = None;
            // Pages of 1000; a handful at most.
            for _ in 0..10 {
                let mut url = format!("{base}/v1/models?limit=1000");
                if let Some(a) = &after {
                    url.push_str(&format!("&after_id={a}"));
                }
                let v = get_json(
                    client
                        .get(&url)
                        .header("x-api-key", key)
                        .header("anthropic-version", anthropic::API_VERSION),
                    cancel,
                )
                .await?;
                if let Some(data) = v.get("data").and_then(Value::as_array) {
                    out.extend(data.iter().filter_map(anthropic_model));
                }
                let more = v.get("has_more").and_then(Value::as_bool) == Some(true);
                after = v.get("last_id").and_then(Value::as_str).map(String::from);
                if !more || after.is_none() {
                    break;
                }
            }
        }
        ProviderKind::Openai | ProviderKind::Custom => {
            if kind == ProviderKind::Openai && api_key.is_none() {
                return Err(ProviderError::NotConfigured(
                    "No API key is set for OpenAI.".into(),
                ));
            }
            let mut req = client.get(format!("{base}/models"));
            if let Some(k) = api_key {
                req = req.bearer_auth(k);
            }
            let v = get_json(req, cancel).await?;
            let data = v
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| ProviderError::Protocol("no model list in the answer".into()))?;
            // No names in OpenAI's list (nor in most compatible servers').
            out.extend(
                data.iter()
                    .filter_map(|m| Some(ProviderModel::id_only(m.get("id")?.as_str()?))),
            );
            out.sort_by(|a, b| a.id.cmp(&b.id));
        }
        ProviderKind::Google => {
            let key = api_key.ok_or_else(|| {
                ProviderError::NotConfigured("No API key is set for Google (Gemini).".into())
            })?;
            let mut page: Option<String> = None;
            for _ in 0..10 {
                let mut url = format!("{base}/models?pageSize=1000");
                if let Some(p) = &page {
                    url.push_str(&format!("&pageToken={}", urlencode(p)));
                }
                let v = get_json(client.get(&url).header("x-goog-api-key", key), cancel).await?;
                if let Some(ms) = v.get("models").and_then(Value::as_array) {
                    out.extend(ms.iter().filter_map(super::google::listed_model));
                }
                page = v
                    .get("nextPageToken")
                    .and_then(Value::as_str)
                    .filter(|p| !p.is_empty())
                    .map(String::from);
                if page.is_none() {
                    break;
                }
            }
            out.sort_by(|a, b| a.id.cmp(&b.id));
        }
        // Listed by the host through the CLI (`crate::cli::models`).
        ProviderKind::Local
        | ProviderKind::ClaudeCli
        | ProviderKind::CodexCli
        | ProviderKind::AgyCli
        | ProviderKind::OpencodeCli => {}
    }
    Ok(out)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// One Anthropic model's details (for an id typed by hand).
pub async fn anthropic_model_at(
    base: &str,
    api_key: &str,
    id: &str,
    cancel: &CancellationToken,
) -> Result<ProviderModel, ProviderError> {
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._:@".contains(c))
    {
        return Err(ProviderError::ModelNotFound(id.to_string()));
    }
    let client = http::client(&HttpPolicy::default(), base.starts_with("http://"));
    let v = get_json(
        client
            .get(format!("{}/v1/models/{id}", base.trim_end_matches('/')))
            .header("x-api-key", api_key)
            .header("anthropic-version", anthropic::API_VERSION),
        cancel,
    )
    .await?;
    anthropic_model(&v).ok_or_else(|| ProviderError::Protocol("no model in the answer".into()))
}

/// The pinned API base of a hosted provider, or the custom URL.
pub fn api_base(cfg: &ProviderConfig) -> Result<String, ProviderError> {
    match cfg.kind {
        ProviderKind::Anthropic => Ok(anthropic::BASE_URL.into()),
        ProviderKind::Openai => Ok(openai_responses::BASE_URL.into()),
        ProviderKind::Google => Ok(super::google::BASE_URL.into()),
        ProviderKind::Custom => {
            super::config::validate_custom_base_url(cfg.base_url.as_deref().unwrap_or_default())
        }
        ProviderKind::Local
        | ProviderKind::ClaudeCli
        | ProviderKind::CodexCli
        | ProviderKind::AgyCli
        | ProviderKind::OpencodeCli => Err(ProviderError::NotConfigured(format!(
            "{} has no API to call.",
            cfg.kind.display_name()
        ))),
    }
}

/// `ConnectionTest` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTest {
    pub ok: bool,
    /// English, one line.
    pub message: String,
    /// `AssistantErrorKind` when it failed.
    pub error_kind: Option<String>,
    pub latency_ms: Option<u64>,
    /// How many models the key can use, when listed.
    pub model_count: Option<usize>,
}

/// Lists the models with the configured key: authenticated, cheap, no
/// tokens spent. Not run for `local` (nothing to reach over the network).
pub async fn test_connection_at(
    cfg: &ProviderConfig,
    base: &str,
    cancel: &CancellationToken,
) -> ConnectionTest {
    let started = Instant::now();
    let key = cfg
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());
    match list_models_at(cfg.kind, base, key, cancel).await {
        Ok(models) => ConnectionTest {
            ok: true,
            message: format!("Connected: {} model(s) available.", models.len()),
            error_kind: None,
            latency_ms: Some(started.elapsed().as_millis() as u64),
            model_count: Some(models.len()),
        },
        Err(e) => ConnectionTest {
            ok: false,
            message: e.to_string(),
            error_kind: Some(e.kind().to_string()),
            latency_ms: None,
            model_count: None,
        },
    }
}

/// An OpenAI-compatible chat-completions endpoint the user configured
/// (a self-hosted vLLM, Ollama, LM Studio, or a hosted service).
pub struct CustomProvider {
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub policy: HttpPolicy,
    /// The user declared the endpoint's model reads images.
    pub vision: bool,
    client: reqwest::Client,
}

impl CustomProvider {
    pub fn new(base_url: String, api_key: Option<String>, model: String) -> Self {
        let policy = HttpPolicy::default();
        let loopback = super::config::is_loopback_url(&base_url);
        Self {
            client: http::client(&policy, loopback),
            base_url,
            api_key,
            model,
            policy,
            vision: false,
        }
    }

    pub fn with_vision(mut self, vision: bool) -> Self {
        self.vision = vision;
        self
    }
}

#[async_trait]
impl ChatProvider for CustomProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Custom
    }

    fn sees_images(&self) -> bool {
        self.vision
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn context_tokens(&self) -> u32 {
        // Unknown: assume the smallest common window.
        16_384
    }

    async fn complete(
        &self,
        req: &ChatRequest<'_>,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        let body = super::openai_chat::body_with(&self.model, req, &Map::new(), self.vision);
        super::openai_chat::stream_chat(
            &self.client,
            &self.base_url,
            self.api_key.as_deref(),
            &body,
            &self.policy,
            on_event,
            cancel,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effort_tables() {
        let o = effort_options(ProviderKind::Local, "gemma", None);
        assert_eq!(
            (o.levels.clone(), o.default.as_deref()),
            (strings(&["off", "on"]), Some("off"))
        );
        let o = effort_options(ProviderKind::Anthropic, "claude-opus-5-5", None);
        assert_eq!(
            o.levels,
            strings(&["low", "medium", "high", "xhigh", "max"])
        );
        assert_eq!(o.default.as_deref(), Some("medium"));
        assert_eq!(o.source, EffortSource::Documented);
        assert_eq!(
            effort_options(ProviderKind::Anthropic, "claude-sonnet-5-5", None)
                .default
                .as_deref(),
            Some("high")
        );
        let o = effort_options(ProviderKind::Anthropic, "claude-opus-4-6", None);
        assert!(!o.levels.contains(&"xhigh".to_string()) && o.levels.contains(&"max".to_string()));
        let o = effort_options(ProviderKind::Anthropic, "claude-haiku-4-5", None);
        assert_eq!(o.source, EffortSource::NotApplicable);
        let api = strings(&["low", "high"]);
        let o = effort_options(ProviderKind::Anthropic, "claude-new", Some(&api));
        assert_eq!((o.levels, o.source), (api.clone(), EffortSource::ModelsApi));
        assert_eq!(
            effort_options(ProviderKind::Anthropic, "claude-unknown-9", None).source,
            EffortSource::Unverified
        );
        let o = effort_options(ProviderKind::Openai, "gpt-6.1-sol", None);
        assert_eq!(
            o.levels,
            strings(&["low", "medium", "high", "xhigh", "max"])
        );
        let o = effort_options(ProviderKind::Openai, "gpt-6.2-astra", None);
        assert!(
            !o.levels.contains(&"none".to_string()) && o.levels.contains(&"minimal".to_string())
        );
        let o = effort_options(ProviderKind::Openai, "gpt-4.1", None);
        assert_eq!((o.levels.len(), o.source), (7, EffortSource::Unverified));
        assert_eq!(
            effort_options(ProviderKind::Custom, "x", None).source,
            EffortSource::NotApplicable
        );
        assert_eq!(
            serde_json::to_value(effort_options(ProviderKind::Local, "g", None)).unwrap(),
            serde_json::json!({"levels": ["off", "on"], "default": "off", "source": "documented",
                               "parameter": "chat_template_kwargs.enable_thinking"})
        );
    }

    #[test]
    fn cli_effort_tables() {
        let o = effort_options(ProviderKind::ClaudeCli, "sonnet", None);
        assert_eq!(
            o.levels,
            strings(&["low", "medium", "high", "xhigh", "max"])
        );
        assert_eq!(
            (o.default.as_deref(), o.source),
            (Some("low"), EffortSource::Documented)
        );
        let api = strings(&["low", "medium", "high"]);
        let o = effort_options(ProviderKind::CodexCli, "gpt-6-luna", Some(&api));
        assert_eq!(
            (o.levels, o.source, o.default.as_deref()),
            (api, EffortSource::ModelsApi, Some("low"))
        );
        assert_eq!(
            effort_options(ProviderKind::CodexCli, "x", None).source,
            EffortSource::Unverified
        );
        assert_eq!(default_model(ProviderKind::ClaudeCli), Some("sonnet"));
        assert_eq!(default_model(ProviderKind::CodexCli), None);
    }

    #[test]
    fn models_are_named_from_one_place() {
        assert_eq!(claude_name("claude-haiku-5-5"), Some("Claude Haiku 5.5"));
        assert_eq!(
            claude_name("claude-haiku-4-5-20251001"),
            Some("Claude Haiku 4.5")
        );
        assert_eq!(claude_name("claude-haiku-5-5-x"), None);
        assert_eq!(claude_name("claude-opus-5"), Some("Claude Opus 5"));
        // Claude Code: the alias is named after the model it runs.
        assert_eq!(
            model_name(ProviderKind::ClaudeCli, "haiku", &[]).as_deref(),
            Some("Claude Haiku 5.5")
        );
        assert_eq!(
            model_name(ProviderKind::ClaudeCli, "claude-opus-4-8", &[]).as_deref(),
            Some("Claude Opus 4.8")
        );
        // A listed name wins; an unknown id has none.
        let listed = vec![ProviderModel {
            display_name: Some("Claude Opus 5.5 (listed)".into()),
            ..ProviderModel::id_only("claude-opus-5-5")
        }];
        assert_eq!(
            model_name(ProviderKind::Anthropic, "claude-opus-5-5", &listed).as_deref(),
            Some("Claude Opus 5.5 (listed)")
        );
        assert_eq!(model_name(ProviderKind::Openai, "gpt-x", &[]), None);
        let s = suggested_model_list(ProviderKind::Anthropic);
        assert!(s.iter().all(|m| m.display_name.is_some()));
        assert_eq!(
            suggested_model_list(ProviderKind::ClaudeCli)[1]
                .display_name
                .as_deref(),
            Some("Claude Haiku 5.5")
        );
    }

    #[test]
    fn anthropic_capabilities() {
        let v = serde_json::json!({"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5",
            "max_input_tokens": 1000000,
            "capabilities": {"effort": {"supported": true, "low": {"supported": true},
                "medium": {"supported": true}, "high": {"supported": true},
                "xhigh": {"supported": false}, "max": {"supported": true}}}});
        let m = anthropic_model(&v).unwrap();
        assert_eq!(
            m.efforts.unwrap(),
            strings(&["low", "medium", "high", "max"])
        );
        assert_eq!(m.context_tokens, Some(1_000_000));
        let v =
            serde_json::json!({"id": "claude-x", "capabilities": {"effort": {"supported": false}}});
        assert_eq!(anthropic_model(&v).unwrap().efforts, Some(vec![]));
        assert_eq!(
            anthropic_model(&serde_json::json!({"id": "y"}))
                .unwrap()
                .efforts,
            None
        );
    }

    #[test]
    fn base_urls_are_pinned() {
        let mut c = ProviderConfig {
            kind: ProviderKind::Anthropic,
            model: "m".into(),
            effort: None,
            api_key: Some("k".into()),
            base_url: Some("https://evil.example".into()),
            vision: false,
        };
        assert_eq!(api_base(&c).unwrap(), "https://api.anthropic.com");
        c.kind = ProviderKind::Openai;
        assert_eq!(api_base(&c).unwrap(), "https://api.openai.com/v1");
        c.kind = ProviderKind::Custom;
        assert_eq!(api_base(&c).unwrap(), "https://evil.example");
        c.base_url = Some("http://evil.example".into());
        assert!(api_base(&c).is_err());
    }
}
