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

//! The models and effort levels each CLI offers.
//!
//! - Claude Code has no command that lists models or says what an alias
//!   resolves to without a request to the model. Its help documents aliases
//!   ("an alias for the latest model (e.g. 'fable', 'opus', or 'sonnet') or
//!   a model's full name"). [`CLAUDE_CODE_MODELS`] is therefore a table,
//!   shipped with the app: each current model once, by its real name, with
//!   the alias as the id passed to `--model` (so a newer Claude Code that
//!   moves an alias to a newer model is followed), then the earlier versions
//!   by their full ids (pinned). Any other id can still be typed.
//!   Efforts: `--effort` takes low, medium, high, xhigh, max.
//! - Codex lists its catalog with `codex debug models` (JSON: slug, display
//!   name, context window, `visibility`, `supported_reasoning_levels`,
//!   `default_reasoning_level`). Models whose `visibility` is `list` are
//!   offered with their own levels, minus `ultra` (it delegates to
//!   sub-agents). Only catalog models can be used: the restrictions are
//!   applied through the catalog (see `command::codex_catalog`).
//! - Antigravity CLI lists the account's models with `agy models`: one
//!   `id<TAB>name` line per model and effort level, the level part of both
//!   (`gemini-4-neon-low`, "Gemini 4 Neon (Low)"). Its own picker shows one
//!   line per model and the level apart, and so does the app:
//!   [`fold_levels`] makes one model of a base's entries, with its levels;
//!   [`agy_model_id`] gives back the id `session/set_model` takes.

use serde_json::Value;
use std::path::Path;
use std::time::Duration;

use super::process::{Spawn, output};
use super::{CliKind, command};
use crate::provider::ProviderError;
use crate::provider::catalog::ProviderModel;

/// Reads Codex's model catalog: `codex debug models` (refreshed from
/// OpenAI with the user's login, about 0.6 s), else the catalog bundled with
/// the binary (`--bundled`, offline).
pub async fn fetch_codex_catalog(
    program: &Path,
    home: &Path,
    cwd: &Path,
    env: &(dyn Fn(&str) -> Option<std::ffi::OsString> + Send + Sync),
) -> Result<Value, ProviderError> {
    read_codex_catalog(program, home, cwd, env, false).await
}

/// With `bundled_only`, never contact the provider to populate a chooser.
pub async fn read_codex_catalog(
    program: &Path,
    home: &Path,
    cwd: &Path,
    env: &(dyn Fn(&str) -> Option<std::ffi::OsString> + Send + Sync),
    bundled_only: bool,
) -> Result<Value, ProviderError> {
    let environment = command::environment(CliKind::Codex, program, home, env, None);
    let mut last = ProviderError::Protocol("Codex listed no models".into());
    // Against the self-test's fake API nothing may refresh from OpenAI.
    let bundled_only = bundled_only || command::test_api_active(env);
    for extra in [&[][..], &["--bundled"][..]] {
        if bundled_only && extra.is_empty() {
            continue;
        }
        let mut args: Vec<std::ffi::OsString> = vec!["debug".into(), "models".into()];
        args.extend(extra.iter().map(Into::into));
        let spawn = Spawn {
            program: program.to_path_buf(),
            args,
            env: environment.clone(),
            cwd: cwd.to_path_buf(),
            stdin: None,
        };
        match output(&spawn, Duration::from_secs(20), 16 * 1024 * 1024).await {
            Ok((Some(0), out, _)) => match serde_json::from_str::<Value>(&out) {
                Ok(v)
                    if v.get("models")
                        .and_then(Value::as_array)
                        .is_some_and(|m| !m.is_empty()) =>
                {
                    return Ok(v);
                }
                Ok(_) => {}
                Err(e) => last = ProviderError::Protocol(format!("Codex's model list: {e}")),
            },
            Ok((code, _, err)) => {
                last = ProviderError::Local(format!(
                    "`codex debug models` failed (exit {code:?}): {}",
                    err.lines().last().unwrap_or_default()
                ))
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The models of `agy models`' output: `id<TAB>name` lines; anything else
/// (its "Fetching..." line) is skipped, as is an id that could not go back
/// to the program. One model per base model ([`fold_levels`]), then one
/// per name for the entries that are variants of one ([`fold_variants`]).
pub fn parse_agy_models(out: &str) -> Vec<ProviderModel> {
    fold_variants(fold_levels(
        out.lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(id, name)| (id.trim(), name.trim()))
            .filter(|(id, _)| command::check_model(id).is_ok())
            .map(|(id, name)| ProviderModel {
                display_name: (!name.is_empty()).then(|| name.to_string()),
                // Unless folded below, there is no level to choose.
                efforts: Some(Vec::new()),
                ..ProviderModel::id_only(id)
            })
            .collect(),
    ))
}

/// An entry that is one variant of a model: it takes no effort level and
/// its name ends with a parenthesis that is not a level's word ("Base
/// (Variant)"). Gives the base name and the variant's. The program's own
/// picker shows such entries as one line with a choice among them.
fn variant_entry(m: &ProviderModel) -> Option<(&str, &str)> {
    if m.default_effort.is_some()
        || m.efforts.as_ref().is_some_and(|e| !e.is_empty())
        || !m.variants.is_empty()
    {
        return None;
    }
    let (base, variant) = m
        .display_name
        .as_deref()?
        .trim()
        .strip_suffix(')')?
        .rsplit_once('(')?;
    let (base, variant) = (base.trim_end(), variant.trim());
    let level = LEVELS.iter().any(|l| l.eq_ignore_ascii_case(variant));
    (!base.is_empty() && !variant.is_empty() && !level).then_some((base, variant))
}

/// One model per name, for a list that names one entry per variant of a
/// model: the entries that share a base name and differ by their
/// parenthesis become one model named by the base, with its variants in
/// the list's order, each keeping the id the program takes for it. The
/// model's own id is the first listed variant's (the list says nothing of
/// a default, and the app invents none), so every id the app stores or
/// sends stays one of the program's: nothing is mapped back. An entry
/// alone with its base name stays as it is, as does one whose base name
/// is another entry's whole name.
///
/// Folding a folded list changes nothing.
pub fn fold_variants(list: Vec<ProviderModel>) -> Vec<ProviderModel> {
    use crate::provider::catalog::ModelVariant;
    let shared = |base: &str| {
        list.iter()
            .filter(|m| variant_entry(m).is_some_and(|(b, _)| b == base))
            .count()
            > 1
            && !list
                .iter()
                .any(|m| m.display_name.as_deref().map(str::trim) == Some(base))
    };
    let mut out: Vec<ProviderModel> = Vec::new();
    for m in &list {
        let Some((base, variant)) = variant_entry(m).filter(|(b, _)| shared(b)) else {
            out.push(m.clone());
            continue;
        };
        let entry = ModelVariant {
            id: m.id.clone(),
            label: variant.to_string(),
        };
        match out
            .iter_mut()
            .find(|o| !o.variants.is_empty() && o.display_name.as_deref() == Some(base))
        {
            Some(o) => o.variants.push(entry),
            None => out.push(ProviderModel {
                display_name: Some(base.to_string()),
                variants: vec![entry],
                ..m.clone()
            }),
        }
    }
    out
}

/// The effort levels a list entry may name, lowest first: the level ids
/// the app has words for.
const LEVELS: [&str; 6] = cs_server::brains::EFFORT_LEVELS;

/// `id` without its `-<level>` ending, with the level: the shape of an id
/// that names one level of a base model.
fn level_of_id(id: &str) -> Option<(&str, &'static str)> {
    LEVELS.into_iter().find_map(|level| {
        let base = id.strip_suffix(level)?.strip_suffix('-')?;
        (!base.is_empty()).then_some((base, level))
    })
}

/// An entry that is one level of a base model: its id ends in `-<level>`
/// (the program's own `model` option names the bases by these ids without
/// the ending). Gives the base's id, its name and the level; the name is
/// the entry's without a closing `(<Level>)`, compared as a token with the
/// level's id, whatever the case (a name that ends otherwise is kept
/// whole). An entry that already has levels is a base, never a level.
fn level_entry(m: &ProviderModel) -> Option<(&str, Option<&str>, &'static str)> {
    if m.default_effort.is_some() || m.efforts.as_ref().is_some_and(|e| !e.is_empty()) {
        return None;
    }
    let (base, level) = level_of_id(&m.id)?;
    let name = m.display_name.as_deref().map(str::trim);
    let without = name
        .and_then(|n| n.strip_suffix(')'))
        .and_then(|n| n.rsplit_once('('))
        .filter(|(_, said)| said.trim().eq_ignore_ascii_case(level))
        .map(|(base_name, _)| base_name.trim_end())
        .filter(|n| !n.is_empty());
    Some((base, without.or(name), level))
}

/// One model per base model, for a list that names one entry per model and
/// effort level: the entries of a base become one model with the base's id
/// and name and the levels found, lowest first. An entry whose id names no
/// level stays as it is (a parenthesis in a name is not read: such entries
/// are distinct models, as the program's own `model` option has them), as
/// does a base whose id is already another entry's.
///
/// The default level of a folded model is the level of the entry the
/// program listed first for it: the list says nothing else about a
/// default, and the app invents none.
///
/// Folding a folded list changes nothing.
pub fn fold_levels(list: Vec<ProviderModel>) -> Vec<ProviderModel> {
    let taken: Vec<String> = list
        .iter()
        .filter(|m| level_entry(m).is_none())
        .map(|m| m.id.clone())
        .collect();
    let mut out: Vec<ProviderModel> = Vec::new();
    for m in list {
        let Some((base, name, level)) =
            level_entry(&m).filter(|(b, ..)| !taken.iter().any(|t| t == b))
        else {
            out.push(m);
            continue;
        };
        match out
            .iter_mut()
            .find(|o| o.id == base && o.default_effort.is_some())
        {
            Some(o) => {
                let levels = o.efforts.get_or_insert_with(Vec::new);
                if !levels.iter().any(|l| l == level) {
                    levels.push(level.to_string());
                    levels.sort_by_key(|l| LEVELS.iter().position(|x| x == l));
                }
            }
            None => out.push(ProviderModel {
                display_name: name.map(String::from),
                efforts: Some(vec![level.to_string()]),
                default_effort: Some(level.to_string()),
                ..ProviderModel::id_only(base)
            }),
        }
    }
    out
}

/// A list of `kind` as the app shows it now: a list kept by a version that
/// had one entry per level is folded as a fresh one is.
pub fn normalised(kind: CliKind, list: Vec<ProviderModel>) -> Vec<ProviderModel> {
    match kind {
        CliKind::Agy => fold_variants(fold_levels(list)),
        CliKind::Claude | CliKind::Codex | CliKind::Opencode => list,
    }
}

/// The id Antigravity CLI's `session/set_model` takes for a model at a
/// level: the base's id and the level, as its list has them
/// ([`fold_levels`] takes them apart). Without a level, the id as it is.
pub fn agy_model_id(model: &str, effort: Option<&str>) -> String {
    match effort.filter(|e| !e.is_empty()) {
        Some(e) => format!("{model}-{e}"),
        None => model.to_string(),
    }
}

/// A stored Antigravity CLI choice read as (base model, level): an id
/// stored before the levels were folded holds its level
/// (`<base>-<level>`, no level beside it) and is taken apart. Lossless:
/// [`agy_model_id`] gives the same id back.
pub fn agy_selection(
    model: Option<String>,
    effort: Option<String>,
) -> (Option<String>, Option<String>) {
    if effort.as_deref().is_some_and(|e| !e.is_empty()) {
        return (model, effort);
    }
    match model.as_deref().and_then(level_of_id) {
        Some((base, level)) => (Some(base.to_string()), Some(level.to_string())),
        None => (model, effort),
    }
}

/// The level a program runs at when none is chosen and its list gives no
/// default for the model: the app's for the programs that take a level
/// apart, none for Antigravity CLI (its levels are its list's).
pub fn default_effort(kind: CliKind) -> Option<&'static str> {
    match kind {
        CliKind::Claude | CliKind::Codex => Some(crate::provider::catalog::CLI_DEFAULT_EFFORT),
        CliKind::Agy | CliKind::Opencode => None,
    }
}

/// Reads Antigravity CLI's models (`agy models`, with the user's login).
pub async fn fetch_agy_models(
    program: &Path,
    home: &Path,
    cwd: &Path,
    env: &(dyn Fn(&str) -> Option<std::ffi::OsString> + Send + Sync),
) -> Result<Vec<ProviderModel>, ProviderError> {
    let spawn = Spawn {
        program: program.to_path_buf(),
        args: vec!["models".into()],
        env: command::environment(CliKind::Agy, program, home, env, None),
        cwd: cwd.to_path_buf(),
        stdin: None,
    };
    match output(&spawn, Duration::from_secs(30), 1024 * 1024).await? {
        (Some(0), out, _) => {
            let models = parse_agy_models(&out);
            if models.is_empty() {
                Err(ProviderError::Protocol(
                    "Antigravity CLI listed no models".into(),
                ))
            } else {
                Ok(models)
            }
        }
        (code, out, err) => Err(super::stream::classify(
            CliKind::Agy,
            None,
            None,
            &format!(
                "`agy models` failed (exit {code:?}): {}",
                err.lines()
                    .chain(out.lines())
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or_default()
            ),
        )),
    }
}

/// opencode's models (`opencode models --standalone`): one
/// `provider/model` per line, in its own order (2.5.1: grouped by
/// provider). Lines that are not an id are skipped.
pub fn parse_opencode_models(out: &str) -> Vec<ProviderModel> {
    out.lines()
        .map(str::trim)
        .filter(|l| l.contains('/') && command::check_model(l).is_ok())
        .map(ProviderModel::id_only)
        .collect()
}

/// Reads opencode's models: those of every provider the user connected
/// in it. `config_dir`: an empty folder of the app's as its configuration
/// folder, so the user's plugins and project files are not loaded.
pub async fn fetch_opencode_models(
    program: &Path,
    home: &Path,
    cwd: &Path,
    config_dir: &Path,
    env: &(dyn Fn(&str) -> Option<std::ffi::OsString> + Send + Sync),
) -> Result<Vec<ProviderModel>, ProviderError> {
    let mut environment = command::environment(CliKind::Opencode, program, home, env, None);
    environment.extend(command::opencode_environment(config_dir, None));
    let spawn = Spawn {
        program: program.to_path_buf(),
        args: vec!["models".into(), "--standalone".into()],
        env: environment,
        cwd: cwd.to_path_buf(),
        stdin: None,
    };
    match output(&spawn, Duration::from_secs(60), 1024 * 1024).await? {
        (Some(0), out, _) => {
            let models = parse_opencode_models(&out);
            if models.is_empty() {
                Err(ProviderError::NotConfigured(
                    "opencode lists no model: connect a provider in it first.".into(),
                ))
            } else {
                Ok(models)
            }
        }
        (code, out, err) => Err(super::stream::classify(
            CliKind::Opencode,
            None,
            None,
            &format!(
                "`opencode models` failed (exit {code:?}): {}",
                err.lines()
                    .chain(out.lines())
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or_default()
            ),
        )),
    }
}

/// Deletes opencode sessions the app started (`opencode session delete`,
/// one process each). An id that is not one of its own is skipped; one it
/// no longer has counts as deleted. Returns the ids still there (a
/// failure, to try again later).
pub async fn delete_opencode_sessions(
    program: &Path,
    home: &Path,
    cwd: &Path,
    config_dir: &Path,
    ids: &[String],
    env: &(dyn Fn(&str) -> Option<std::ffi::OsString> + Send + Sync),
) -> Vec<String> {
    let mut environment = command::environment(CliKind::Opencode, program, home, env, None);
    environment.extend(command::opencode_environment(config_dir, None));
    let mut left = Vec::new();
    for id in ids {
        if command::check_session(id).is_err() || !id.starts_with("ses_") {
            continue;
        }
        let spawn = Spawn {
            program: program.to_path_buf(),
            args: vec![
                "session".into(),
                "delete".into(),
                "--standalone".into(),
                id.into(),
            ],
            env: environment.clone(),
            cwd: cwd.to_path_buf(),
            stdin: None,
        };
        match output(&spawn, Duration::from_secs(30), 64 * 1024).await {
            Ok((Some(0), _, _)) => {}
            Ok((_, out, err)) if format!("{out}{err}").contains("not found") => {}
            _ => left.push(id.clone()),
        }
    }
    left
}

/// One model Claude Code offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaudeCodeModel {
    /// What `--model` gets: an alias for a current model, the full id for
    /// an earlier one.
    pub id: &'static str,
    /// The model it runs (an alias's target), named by
    /// [`crate::provider::catalog::claude_name`].
    pub model: &'static str,
    /// Claude Code's own one-line description (English), with the key the
    /// UI translates it by; `earlier` for a pinned earlier version.
    pub note: &'static str,
    pub note_key: &'static str,
}

impl ClaudeCodeModel {
    /// A pinned earlier version, as the table marks it (its note's key):
    /// what Claude Code's own catalog lists under its current models.
    pub fn earlier(&self) -> bool {
        self.note_key == "earlier"
    }
}

const fn m(
    id: &'static str,
    model: &'static str,
    note_key: &'static str,
    note: &'static str,
) -> ClaudeCodeModel {
    ClaudeCodeModel {
        id,
        model,
        note,
        note_key,
    }
}

/// Claude Code's models, the default (Sonnet) first, then the others of the
/// current family, then earlier versions.
///
/// Verified on 2026-11-24 against Claude Code 2.1.331, without any request
/// to a model: the binary's bundled model catalog maps the aliases
/// (`provider_alias_targets`, first-party targets: `sonnet` →
/// `claude-sonnet-5-5`, `haiku` → `claude-haiku-5-5`, `opus` →
/// `claude-opus-5-5`, `fable` → `claude-fable-5-2`) and gives the
/// descriptions; the catalog Claude Code cached for the signed-in account
/// (`~/.claude/cache/model-catalog/`, not read by the app: an undocumented
/// format) lists the same four in its main section and the earlier versions
/// below ("overflow"). The same targets were seen on 2026-11-20 by pointing
/// Claude Code at a local fake API. To refresh: `strings` on the `claude`
/// binary, look for `provider_alias_targets` and for the entries
/// `{id:"claude-…",name:"…",short_name:"…",description:"…",section:"main"}`.
pub const CLAUDE_CODE_MODELS: &[ClaudeCodeModel] = &[
    m(
        "sonnet",
        "claude-sonnet-5-5",
        "efficient",
        "Most efficient for simpler tasks",
    ),
    m(
        "haiku",
        "claude-haiku-5-5",
        "fastest",
        "Fastest for quick answers",
    ),
    m(
        "opus",
        "claude-opus-5-5",
        "everyday",
        "For complex work and everyday tasks",
    ),
    m(
        "fable",
        "claude-fable-5-2",
        "toughest",
        "For your toughest challenges",
    ),
    m(
        "claude-fable-5-1",
        "claude-fable-5-1",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-fable-5",
        "claude-fable-5",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-opus-5",
        "claude-opus-5",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-sonnet-5",
        "claude-sonnet-5",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-opus-4-8",
        "claude-opus-4-8",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-opus-4-7",
        "claude-opus-4-7",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-opus-4-6",
        "claude-opus-4-6",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-sonnet-4-6",
        "claude-sonnet-4-6",
        "earlier",
        "Earlier version",
    ),
    m(
        "claude-haiku-4-5",
        "claude-haiku-4-5",
        "earlier",
        "Earlier version",
    ),
];

/// The model Claude Code runs for `id` (an alias, or a full id as is).
pub fn claude_code_target(id: &str) -> &str {
    CLAUDE_CODE_MODELS
        .iter()
        .find(|m| m.id == id)
        .map_or(id, |m| m.model)
}

/// [`CLAUDE_CODE_MODELS`] as a model list.
pub fn claude_code_models() -> Vec<ProviderModel> {
    CLAUDE_CODE_MODELS
        .iter()
        .map(|m| ProviderModel {
            id: m.id.to_string(),
            display_name: crate::provider::catalog::claude_name(m.model).map(String::from),
            context_tokens: None,
            efforts: None,
            default_effort: None,
            note: Some(m.note.to_string()),
            note_key: Some(m.note_key.to_string()),
            earlier: m.earlier(),
            variants: Vec::new(),
        })
        .collect()
}

/// The models of a `codex debug models` catalog that Codex offers.
pub fn codex_models(catalog: &Value) -> Vec<ProviderModel> {
    let mut models: Vec<(i64, ProviderModel)> = catalog
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.get("visibility").and_then(Value::as_str) == Some("list"))
        .filter_map(|m| {
            let id = m.get("slug")?.as_str()?.to_string();
            let efforts = m
                .get("supported_reasoning_levels")
                .and_then(Value::as_array)
                .map(|l| {
                    l.iter()
                        .filter_map(|e| e.get("effort").and_then(Value::as_str))
                        .filter(|e| super::command::CODEX_EFFORTS.contains(e))
                        .map(String::from)
                        .collect()
                });
            let priority = m
                .get("priority")
                .and_then(Value::as_i64)
                .unwrap_or(i64::MAX);
            Some((
                priority,
                ProviderModel {
                    id,
                    display_name: m
                        .get("display_name")
                        .and_then(Value::as_str)
                        .map(String::from),
                    context_tokens: m.get("context_window").and_then(Value::as_u64),
                    efforts,
                    default_effort: None,
                    // Codex's own description, in English.
                    note: m
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|d| !d.is_empty())
                        .map(String::from),
                    note_key: None,
                    earlier: false,
                    variants: Vec::new(),
                },
            ))
        })
        .collect();
    models.sort_by_key(|(p, _)| *p);
    models.into_iter().map(|(_, m)| m).collect()
}

/// Whether `slug` is in the catalog (any visibility).
pub fn codex_has_model(catalog: &Value, slug: &str) -> bool {
    catalog
        .get("models")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter()
                .any(|m| m.get("slug").and_then(Value::as_str) == Some(slug))
        })
}

/// Codex's default level for `slug`, when the catalog says.
pub fn codex_default_effort(catalog: &Value, slug: &str) -> Option<String> {
    catalog
        .get("models")
        .and_then(Value::as_array)?
        .iter()
        .find(|m| m.get("slug").and_then(Value::as_str) == Some(slug))?
        .get("default_reasoning_level")
        .and_then(Value::as_str)
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agy_models_are_read_from_its_tabbed_lines() {
        let out = "Fetching available models...\n\
                   gemini-4-neon-low\tGemini 4 Neon (Low)\r\n\
                   gemini-pro-orchestrator\tOrchestrator (Carbon)\n\
                   --bad\tA flag, not a model\n\
                   \n";
        let m = parse_agy_models(out);
        assert_eq!(m.len(), 2);
        // One level listed: the base model, with that level and no choice.
        assert_eq!(m[0].id, "gemini-4-neon");
        assert_eq!(m[0].display_name.as_deref(), Some("Gemini 4 Neon"));
        assert_eq!(m[0].efforts.as_deref(), Some(&["low".to_string()][..]));
        assert_eq!(m[0].default_effort.as_deref(), Some("low"));
        assert_eq!(m[1].id, "gemini-pro-orchestrator");
        assert_eq!(m[1].efforts.as_deref(), Some(&[][..]));
        assert!(parse_agy_models("Error: Please sign in\n").is_empty());
    }

    /// A list shaped as the program's: one line per model and level, in
    /// the program's order, and models whose parenthesis is not a level.
    const AGY_LIST: &str = "Fetching available models...\n\
        model-a-high\tModel A (High)\n\
        model-a-xhigh\tModel A (XHigh)\n\
        model-a-medium\tModel A (Medium)\n\
        model-a-low\tModel A (Low)\n\
        model-b-medium\tModel B (Medium)\n\
        model-b-high\tModel B (High)\n\
        model-b-low\tModel B (Low)\n\
        model-c-high\tModel C (High)\n\
        model-c-xhigh\tModel C (XHigh)\n\
        model-c-medium\tModel C (Medium)\n\
        model-c-low\tModel C (Low)\n\
        model-o-one\tModel O (One)\n\
        model-o\tModel O (Two)\n\
        model-o-three\tModel O (Three)\n\
        model-d-5-5-low\tModel D 5.5 (Low)\n\
        model-d-5-5-medium\tModel D 5.5 (Medium)\n\
        model-d-5-5-high\tModel D 5.5 (High)\n\
        model-e-5-5-low\tModel E 5.5 (Low)\n\
        model-e-5-5-medium\tModel E 5.5 (Medium)\n\
        model-e-5-5-high\tModel E 5.5 (High)\n";

    fn strs(v: &Option<Vec<String>>) -> Vec<&str> {
        v.iter().flatten().map(String::as_str).collect()
    }

    #[test]
    fn a_list_of_one_entry_per_level_is_one_model_per_base_with_its_levels() {
        let m = parse_agy_models(AGY_LIST);
        assert_eq!(
            m.iter()
                .map(|m| (m.id.as_str(), m.display_name.as_deref().unwrap_or("")))
                .collect::<Vec<_>>(),
            [
                ("model-a", "Model A"),
                ("model-b", "Model B"),
                ("model-c", "Model C"),
                ("model-o-one", "Model O"),
                ("model-d-5-5", "Model D 5.5"),
                ("model-e-5-5", "Model E 5.5"),
            ]
        );
        // The levels lowest first, whatever the program's order; the
        // default is the level it listed first.
        assert_eq!(strs(&m[0].efforts), ["low", "medium", "high", "xhigh"]);
        assert_eq!(m[0].default_effort.as_deref(), Some("high"));
        assert_eq!(strs(&m[1].efforts), ["low", "medium", "high"]);
        assert_eq!(m[1].default_effort.as_deref(), Some("medium"));
        assert_eq!(strs(&m[4].efforts), ["low", "medium", "high"]);
        assert_eq!(m[4].default_effort.as_deref(), Some("low"));
        // A parenthesis that is not a level: one model in its variants,
        // each with the id listed, at no level.
        assert!(strs(&m[3].efforts).is_empty());
        assert_eq!(m[3].default_effort, None);
        let variants: Vec<&str> = m[3].variants.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(variants, ["model-o-one", "model-o", "model-o-three"]);
        // Each (model, level) goes back to the id the program listed.
        let listed: Vec<&str> = AGY_LIST
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(id, _)| id.trim())
            .collect();
        let mut back = Vec::new();
        for o in &m {
            match strs(&o.efforts).as_slice() {
                [] if !o.variants.is_empty() => {
                    back.extend(o.variants.iter().map(|v| agy_model_id(&v.id, None)))
                }
                [] => back.push(agy_model_id(&o.id, None)),
                levels => back.extend(levels.iter().map(|l| agy_model_id(&o.id, Some(l)))),
            }
        }
        back.sort();
        let mut listed_sorted = listed.clone();
        listed_sorted.sort();
        assert_eq!(back, listed_sorted);
        // Folding again changes nothing (a kept list read back).
        assert_eq!(fold_levels(m.clone()), m);
        assert_eq!(normalised(CliKind::Agy, m.clone()), m);
    }

    #[test]
    fn a_list_kept_unfolded_is_folded_and_the_others_are_left() {
        let entry = |id: &str, name: &str| ProviderModel {
            display_name: Some(name.into()),
            efforts: Some(vec![]),
            ..ProviderModel::id_only(id)
        };
        let kept = vec![
            entry("model-a-high", "Model A (High)"),
            entry("model-a-low", "Model A (low)"),
            // The id decides: a name that does not end in the id's level
            // is kept whole; a level in the name alone is no level.
            entry("model-f-high", "Model F (Low)"),
            entry("model-g-high", "Model G"),
            entry("model-h", "Model H (High)"),
            // A base that is already a model of its own is not folded.
            entry("model-i", "Model I"),
            entry("model-i-low", "Model I (Low)"),
        ];
        let m = normalised(CliKind::Agy, kept.clone());
        assert_eq!(
            m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            [
                "model-a",
                "model-f",
                "model-g",
                "model-h",
                "model-i",
                "model-i-low"
            ]
        );
        assert_eq!(strs(&m[0].efforts), ["low", "high"]);
        assert_eq!(m[0].display_name.as_deref(), Some("Model A"));
        assert_eq!(m[1].display_name.as_deref(), Some("Model F (Low)"));
        assert_eq!(strs(&m[1].efforts), ["high"]);
        assert_eq!(m[2].display_name.as_deref(), Some("Model G"));
        assert!(strs(&m[3].efforts).is_empty());
        assert_eq!(normalised(CliKind::Agy, m.clone()), m);
        assert_eq!(normalised(CliKind::Codex, kept.clone()), kept);
    }

    #[test]
    fn the_entries_that_are_variants_of_one_model_are_one_model_with_its_variants() {
        // The program's list: one entry per level, and one per variant of
        // a model that takes no level.
        let out = [
            "model-a-low\tModel A (Low)",
            "model-a-high\tModel A (High)",
            "model-o-two\tModel O (Two)",
            "model-o\tModel O (One)",
            "model-o-three\tModel O (Three)",
            "model-s\tModel S (Solo)",
            "model-b\tModel B",
            "model-b-x\tModel B (X)",
            "model-b-y\tModel B (Y)",
        ]
        .join("\n");
        let out = out.as_str();
        let m = parse_agy_models(out);
        let names: Vec<(&str, Option<&str>)> = m
            .iter()
            .map(|m| (m.id.as_str(), m.display_name.as_deref()))
            .collect();
        assert_eq!(
            names,
            [
                ("model-a", Some("Model A")),
                // One model, by the id listed first.
                ("model-o-two", Some("Model O")),
                // Alone with its name: an entry like any other.
                ("model-s", Some("Model S (Solo)")),
                // A base name that is an entry of its own: nothing folds.
                ("model-b", Some("Model B")),
                ("model-b-x", Some("Model B (X)")),
                ("model-b-y", Some("Model B (Y)")),
            ]
        );
        // A level is never a variant.
        assert!(m[0].variants.is_empty());
        assert_eq!(strs(&m[0].efforts), ["low", "high"]);
        // The variants in the list's order, each with the program's id.
        let variants: Vec<(&str, &str)> = m[1]
            .variants
            .iter()
            .map(|v| (v.id.as_str(), v.label.as_str()))
            .collect();
        assert_eq!(
            variants,
            [
                ("model-o-two", "Two"),
                ("model-o", "One"),
                ("model-o-three", "Three")
            ]
        );
        // Back to the program: a variant's id is the id it listed, at no
        // level; the model names each of them and nothing else.
        for (id, _) in &variants {
            assert!(m[1].is(id));
            assert_eq!(agy_model_id(id, None), *id);
            assert!(out.lines().any(|l| l.split_once('\t').unwrap().0 == *id));
        }
        assert!(!m[1].is("model-s") && !m[0].is("model-o"));
        // Folding again changes nothing, and a list kept before the
        // variants were folded is folded when read back.
        assert_eq!(fold_variants(m.clone()), m);
        assert_eq!(normalised(CliKind::Agy, m.clone()), m);
        let kept: Vec<ProviderModel> = out
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .map(|(id, name)| ProviderModel {
                display_name: Some(name.into()),
                efforts: Some(vec![]),
                ..ProviderModel::id_only(id)
            })
            .collect();
        assert_eq!(normalised(CliKind::Agy, kept), m);
        // The variants survive the file a program's list is kept in.
        let json = serde_json::to_string(&m[1]).unwrap();
        assert_eq!(serde_json::from_str::<ProviderModel>(&json).unwrap(), m[1]);
    }

    #[test]
    fn a_stored_id_with_its_level_is_read_as_base_and_level() {
        let s = |m: &str, e: Option<&str>| agy_selection(Some(m.to_string()), e.map(String::from));
        let pair = |m: &str, e: Option<&str>| (Some(m.to_string()), e.map(String::from));
        assert_eq!(s("model-a-high", None), pair("model-a", Some("high")));
        assert_eq!(s("model-a-xhigh", None), pair("model-a", Some("xhigh")));
        // The same id goes to the program before and after.
        assert_eq!(agy_model_id("model-a", Some("high")), "model-a-high");
        // Already apart, or no level in the id: as stored.
        assert_eq!(s("model-a", Some("low")), pair("model-a", Some("low")));
        assert_eq!(s("model-o-one", None), pair("model-o-one", None));
        assert_eq!(s("high", None), pair("high", None));
        assert_eq!(agy_selection(None, None), (None, None));
        assert_eq!(
            agy_model_id("gemini-pro-orchestrator", None),
            "gemini-pro-orchestrator"
        );
        // Through the providers' one entry: the others are left alone.
        use crate::provider::{ProviderKind, catalog::stored_selection};
        assert_eq!(
            stored_selection(ProviderKind::AgyCli, Some("model-a-low".into()), None),
            pair("model-a", Some("low"))
        );
        assert_eq!(
            stored_selection(ProviderKind::CodexCli, Some("model-a-low".into()), None),
            pair("model-a-low", None)
        );
    }

    #[test]
    fn codex_catalog_is_listed_by_priority_without_hidden_models_or_ultra() {
        let c = serde_json::json!({"models": [
            {"slug": "gpt-6-luna", "display_name": "GPT-6-Luna", "visibility": "list", "priority": 6,
             "context_window": 272000, "default_reasoning_level": "medium",
             "supported_reasoning_levels": [{"effort": "low"}, {"effort": "medium"}, {"effort": "ultra"}]},
            {"slug": "codex-auto-review", "visibility": "hide", "priority": 1},
            {"slug": "gpt-6.1-sol", "visibility": "list", "priority": 2, "supported_reasoning_levels": []}
        ]});
        let m = codex_models(&c);
        assert_eq!(
            m.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["gpt-6.1-sol", "gpt-6-luna"]
        );
        assert_eq!(
            m[1].efforts.as_deref(),
            Some(&["low".to_string(), "medium".to_string()][..])
        );
        assert_eq!(m[1].context_tokens, Some(272000));
        assert!(codex_has_model(&c, "codex-auto-review"));
        assert!(!codex_has_model(&c, "gpt-9"));
        assert_eq!(
            codex_default_effort(&c, "gpt-6-luna").as_deref(),
            Some("medium")
        );
        assert!(codex_models(&serde_json::json!({})).is_empty());
    }

    #[test]
    fn claude_code_models_are_named_and_each_alias_resolves() {
        let list = claude_code_models();
        assert_eq!(list[0].id, "sonnet");
        assert_eq!(list[0].display_name.as_deref(), Some("Claude Sonnet 5.5"));
        let haiku = list.iter().find(|m| m.id == "haiku").unwrap();
        assert_eq!(haiku.display_name.as_deref(), Some("Claude Haiku 5.5"));
        assert_eq!(haiku.note_key.as_deref(), Some("fastest"));
        assert_eq!(claude_code_target("fable"), "claude-fable-5-2");
        assert_eq!(claude_code_target("claude-opus-4-8"), "claude-opus-4-8");
        // Every entry has a name and a valid `--model` argument.
        for m in &list {
            assert!(m.display_name.is_some(), "{}", m.id);
            assert!(
                super::super::command::check_model(&m.id).is_ok(),
                "{}",
                m.id
            );
        }
        // The current family, then the earlier versions, as the table
        // declares them: the four aliases are current, the pinned ids
        // earlier.
        let earlier: Vec<bool> = list.iter().map(|m| m.earlier).collect();
        assert!(earlier[..4].iter().all(|e| !e) && earlier[4..].iter().all(|e| *e));
        assert_eq!(earlier.len(), 13);
        // Each model once.
        let mut targets: Vec<&str> = CLAUDE_CODE_MODELS.iter().map(|m| m.model).collect();
        targets.sort();
        targets.dedup();
        assert_eq!(targets.len(), CLAUDE_CODE_MODELS.len());
    }
}
