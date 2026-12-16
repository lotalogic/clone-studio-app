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

//! The CLIs' machine-readable output, as common events.
//!
//! **Claude Code** `--output-format stream-json --verbose
//! --include-partial-messages` (one JSON object per line, 2.1.330):
//! `system/init` (session id, model, tools, MCP servers and their status),
//! `system/status`, `stream_event` (the Messages API stream: `text_delta`s,
//! `content_block_start` of a `tool_use`), `assistant` (each complete
//! message, repeating the text; `error` set on an API error such as
//! `authentication_failed`), `user` (tool results), `rate_limit_event`
//! (`status`: `allowed`, `allowed_warning`, `rejected`), and `result` (the
//! final text, `is_error`, usage, `session_id`).
//!
//! **Web** (setting `assistant.web`): Claude Code's `WebSearch` and
//! `WebFetch` and Codex's `web_search` items are allowed then, and only
//! them; their pages become the turn's sources (`WebFetch`'s URL, the
//! links of a `WebSearch` result). With the web off they are violations
//! like any other built-in.
//!
//! **Codex** `exec --json` (JSONL, 0.163.0): `thread.started`
//! (`thread_id`), `turn.started`, `item.started` / `item.completed` with an
//! item `type` (`agent_message` with its whole `text`: Codex does not stream
//! text deltas here; `mcp_tool_call`; `reasoning`; `command_execution`,
//! `file_change`, `web_search`... which must never appear), `error`
//! (`Reconnecting... n/5 (...)` while it retries), `turn.completed` (usage,
//! counted over the whole thread) and `turn.failed`.
//!
//! **opencode** `run --format json` (JSONL, 2.5.1): every line has a
//! `type`, a `sessionID` and a `part`: `step_start`, `text` (the part's
//! whole `text`, not streamed), `tool_use` (once the call is over: the
//! part's `tool`, `clone-studio_<tool>` for ours, and its `state`),
//! `step_finish` (the step's `reason`, `tool-calls` when a tool result
//! follows, `cost` and `tokens`), and `error` (`error.type`, such as
//! `provider.no-route`, and `error.message`). No line marks the end of
//! the turn: the first step that finishes for another reason than
//! `tool-calls` is the last.

use serde_json::Value;

use super::{CliKind, MCP_SERVER_NAME};
use crate::provider::{ProviderError, ProviderEvent, Usage};

/// What a line says.
#[derive(Debug, Clone, PartialEq)]
pub enum CliEvent {
    /// The CLI's session (to resume next turn).
    Session(String),
    /// Claude's `init`: whether our MCP server is connected, and every tool
    /// the model is offered.
    Init {
        model: Option<String>,
        tools: Vec<String>,
        mcp_connected: bool,
    },
    /// Visible text, in order.
    Text(String),
    /// The model called a tool. `ours`: one of Clone Studio's MCP tools.
    ToolUse {
        id: String,
        name: String,
        ours: bool,
    },
    /// The CLI used one of its own web tools, allowed by the setting.
    WebTool(String),
    /// Web pages its web tools used.
    Sources(crate::web::SourceSet),
    /// Something not allowed happened (a built-in tool, a foreign item):
    /// the run must stop.
    Violation(String),
    /// Tokens of the turn (Codex: since the start of the thread).
    Usage {
        usage: Usage,
        cumulative: bool,
    },
    Notice(ProviderEvent),
    /// The end of the turn: the final text when the CLI gives it.
    Done {
        text: Option<String>,
    },
    /// The turn failed.
    Failed(ProviderError),
}

/// A Claude tool name that is one of ours: `mcp__clone-studio__<tool>`.
pub fn claude_tool_is_ours(name: &str) -> bool {
    name.strip_prefix("mcp__")
        .and_then(|r| r.strip_prefix(MCP_SERVER_NAME))
        .and_then(|r| r.strip_prefix("__"))
        .is_some_and(|t| cs_server::TOOL_NAMES.contains(&t))
}

fn s(v: &Value, p: &str) -> Option<String> {
    v.pointer(p).and_then(Value::as_str).map(String::from)
}

fn u(v: &Value, p: &str) -> Option<u64> {
    v.pointer(p).and_then(Value::as_u64)
}

/// The words of an error, lowercased, for matching.
fn has(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    words.iter().any(|w| t.contains(w))
}

/// A failure message (and Claude's error code / HTTP status) as a typed
/// error. The message is the CLI's, shown as is.
pub fn classify(
    kind: CliKind,
    code: Option<&str>,
    status: Option<u64>,
    message: &str,
) -> ProviderError {
    let msg = message.trim().to_string();
    let login = || ProviderError::CliNotLoggedIn {
        name: kind.name().into(),
        login: kind.login_command().into(),
    };
    if code == Some("authentication_failed")
        || has(
            &msg,
            &[
                "not logged in",
                "please run /login",
                "run `codex login`",
                "401 unauthorized",
                "missing bearer",
                "invalid api key",
                "oauth token",
            ],
        )
        || status == Some(401)
    {
        return login();
    }
    if code == Some("billing_error")
        || has(
            &msg,
            &[
                "usage limit",
                "hit your limit",
                "limit reached",
                "out of credits",
                "purchase more credits",
                "credit balance",
                "quota",
            ],
        )
    {
        return ProviderError::QuotaExceeded(msg);
    }
    if code == Some("rate_limit")
        || status == Some(429)
        || has(&msg, &["rate limit", "too many requests", "429"])
    {
        return ProviderError::RateLimited {
            message: msg,
            retry_after_secs: None,
        };
    }
    if status == Some(529) || has(&msg, &["overloaded"]) {
        return ProviderError::Overloaded(msg);
    }
    if has(&msg, &["reasoning", "effort"])
        && has(&msg, &["unsupported", "not supported", "invalid"])
    {
        return ProviderError::UnsupportedEffort {
            effort: String::new(),
            model: String::new(),
            detail: msg,
        };
    }
    if status == Some(404)
        || (has(&msg, &["model"])
            && has(
                &msg,
                &[
                    "not found",
                    "does not exist",
                    "not supported",
                    "not available",
                    "unknown model",
                    "invalid model",
                ],
            ))
    {
        return ProviderError::ModelNotFound(msg);
    }
    if status == Some(403) {
        return ProviderError::PermissionDenied(msg);
    }
    if status.is_some_and(|s| (400..500).contains(&s)) || code == Some("invalid_request") {
        return ProviderError::InvalidRequest(msg);
    }
    if has(
        &msg,
        &[
            "econnrefused",
            "enotfound",
            "network",
            "could not resolve",
            "connection refused",
            "timed out",
            "error sending request",
        ],
    ) {
        return ProviderError::Network(msg);
    }
    ProviderError::Server(msg)
}

/// Whether `name` is a tool Claude Code may use: ours, or with the web on,
/// its `WebSearch` and `WebFetch`.
pub fn claude_tool_allowed(name: &str, web: bool) -> bool {
    claude_tool_is_ours(name) || (web && super::command::CLAUDE_WEB_TOOLS.contains(&name))
}

/// The links of a Claude Code `WebSearch` result: its structured
/// `tool_use_result` (`results: [{content: [{title, url}]}]`) or the text it
/// gives the model (`Links: [{"title": …, "url": …}, …]`).
pub fn claude_search_links(structured: Option<&Value>, text: &str) -> Vec<cs_server::WebSource> {
    let mut out = Vec::new();
    let mut add = |v: &Value| {
        for x in v.as_array().into_iter().flatten() {
            if let Some(w) = x.get("url").and_then(Value::as_str).and_then(|u| {
                cs_server::WebSource::new(u, x.get("title").and_then(Value::as_str).unwrap_or(""))
            }) {
                cs_server::web_source::merge(&mut out, [w]);
            }
        }
    };
    if let Some(results) = structured
        .and_then(|s| s.get("results"))
        .and_then(Value::as_array)
    {
        for r in results {
            if let Some(c) = r.get("content") {
                add(c);
            }
        }
    }
    let mut rest = text;
    while let Some(i) = rest.find("Links: ") {
        let after = &rest[i + "Links: ".len()..];
        let mut de = serde_json::Deserializer::from_str(after).into_iter::<Value>();
        if let Some(Ok(v)) = de.next() {
            add(&v);
        }
        rest = after;
    }
    out
}

/// Parses Claude Code's stream.
#[derive(Debug, Default)]
pub struct ClaudeParser {
    // A limit notification describes the plan. The actual request may still succeed.
    quota_notice: Option<String>,
    /// Text deltas were seen for the message being streamed: its complete
    /// `assistant` copy is not shown again.
    streamed: std::collections::HashSet<String>,
    current_message: Option<String>,
    seen_tools: std::collections::HashSet<String>,
    /// The web tools are allowed.
    web: bool,
    /// Ids of `WebSearch` calls, whose results carry links.
    searches: std::collections::HashSet<String>,
}

impl ClaudeParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_web(web: bool) -> Self {
        Self {
            web,
            ..Self::default()
        }
    }

    fn failure(&self, error: ProviderError) -> CliEvent {
        match (&error, &self.quota_notice) {
            (ProviderError::QuotaExceeded(_) | ProviderError::RateLimited { .. }, Some(info)) => {
                CliEvent::Failed(ProviderError::QuotaExceeded(info.clone()))
            }
            _ => CliEvent::Failed(error),
        }
    }

    fn tool(&mut self, id: String, name: String) -> Vec<CliEvent> {
        if !self.seen_tools.insert(id.clone()) {
            return vec![];
        }
        let ours = claude_tool_is_ours(&name);
        if !ours && claude_tool_allowed(&name, self.web) {
            if name == "WebSearch" {
                self.searches.insert(id);
            }
            return vec![CliEvent::WebTool(name)];
        }
        let mut out = vec![CliEvent::ToolUse {
            id,
            name: name.clone(),
            ours,
        }];
        if !ours {
            out.push(CliEvent::Violation(format!(
                "Claude Code tried to use {name:?}, which is not one of Clone Studio's tools."
            )));
        }
        out
    }

    pub fn line(&mut self, line: &str) -> Vec<CliEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            // Not JSON (a stray log line): ignored.
            return vec![];
        };
        let mut out = Vec::new();
        match v.get("type").and_then(Value::as_str).unwrap_or_default() {
            "system" if s(&v, "/subtype").as_deref() == Some("init") => {
                if let Some(id) = s(&v, "/session_id") {
                    out.push(CliEvent::Session(id));
                }
                let tools: Vec<String> = v
                    .get("tools")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| t.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let mcp_connected =
                    v.get("mcp_servers")
                        .and_then(Value::as_array)
                        .is_some_and(|a| {
                            a.iter().any(|m| {
                                s(m, "/name").as_deref() == Some(MCP_SERVER_NAME)
                                    && s(m, "/status").as_deref() == Some("connected")
                            })
                        });
                let foreign: Vec<&String> = tools
                    .iter()
                    .filter(|t| !claude_tool_allowed(t, self.web))
                    .collect();
                if !foreign.is_empty() {
                    out.push(CliEvent::Violation(format!(
                        "Claude Code offered tools other than Clone Studio's: {}",
                        foreign
                            .iter()
                            .map(|t| t.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                }
                out.push(CliEvent::Init {
                    model: s(&v, "/model"),
                    tools,
                    mcp_connected,
                });
            }
            "stream_event" => {
                let e = &v["event"];
                match e.get("type").and_then(Value::as_str).unwrap_or_default() {
                    "message_start" => self.current_message = s(e, "/message/id"),
                    "content_block_delta"
                        if s(e, "/delta/type").as_deref() == Some("text_delta") =>
                    {
                        if let Some(t) = s(e, "/delta/text").filter(|t| !t.is_empty()) {
                            if let Some(m) = &self.current_message {
                                self.streamed.insert(m.clone());
                            }
                            out.push(CliEvent::Text(t));
                        }
                    }
                    "content_block_start"
                        if s(e, "/content_block/type").as_deref() == Some("tool_use") =>
                    {
                        let id = s(e, "/content_block/id").unwrap_or_default();
                        let name = s(e, "/content_block/name").unwrap_or_default();
                        out.extend(self.tool(id, name));
                    }
                    _ => {}
                }
            }
            "assistant" => {
                let id = s(&v, "/message/id").unwrap_or_default();
                let api_error = v.get("error").and_then(Value::as_str).map(String::from);
                let content = v
                    .pointer("/message/content")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let text: String = content
                    .iter()
                    .filter(|c| s(c, "/type").as_deref() == Some("text"))
                    .filter_map(|c| s(c, "/text"))
                    .collect();
                if let Some(code) = api_error.filter(|_| {
                    v.get("is_api_error_message").and_then(Value::as_bool) == Some(true)
                }) {
                    let status = u(&v, "/api_error_status");
                    out.push(self.failure(classify(CliKind::Claude, Some(&code), status, &text)));
                    return out;
                }
                for c in &content {
                    if s(c, "/type").as_deref() == Some("tool_use") {
                        let tid = s(c, "/id").unwrap_or_default();
                        let name = s(c, "/name").unwrap_or_default();
                        if self.web
                            && name == "WebFetch"
                            && let Some(w) =
                                s(c, "/input/url").and_then(|u| cs_server::WebSource::new(&u, ""))
                        {
                            out.push(CliEvent::Sources(crate::web::SourceSet {
                                read: vec![w],
                                ..Default::default()
                            }));
                        }
                        out.extend(self.tool(tid, name));
                    }
                }
                if !text.is_empty() && !self.streamed.contains(&id) {
                    out.push(CliEvent::Text(text));
                }
            }
            "user" if self.web && !self.searches.is_empty() => {
                // Results of the CLI's own WebSearch: their links.
                let content = v
                    .pointer("/message/content")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for c in &content {
                    let id = s(c, "/tool_use_id").unwrap_or_default();
                    if s(c, "/type").as_deref() != Some("tool_result")
                        || !self.searches.contains(&id)
                    {
                        continue;
                    }
                    let text = match c.get("content") {
                        Some(Value::String(t)) => t.clone(),
                        Some(Value::Array(a)) => a
                            .iter()
                            .filter_map(|x| x.get("text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join("\n"),
                        _ => String::new(),
                    };
                    let found = claude_search_links(v.get("tool_use_result"), &text);
                    if !found.is_empty() {
                        out.push(CliEvent::Sources(crate::web::SourceSet {
                            found,
                            ..Default::default()
                        }));
                    }
                }
            }
            "rate_limit_event" => {
                if s(&v, "/rate_limit_info/status").as_deref() == Some("rejected") {
                    let kind =
                        s(&v, "/rate_limit_info/rateLimitType").unwrap_or_else(|| "usage".into());
                    let when = u(&v, "/rate_limit_info/resetsAt")
                        .map(|t| format!(" It resets at Unix time {t}."))
                        .unwrap_or_default();
                    self.quota_notice = Some(format!(
                        "Claude Code's {kind} usage limit is reached.{when}"
                    ));
                } else {
                    self.quota_notice = None;
                }
            }
            "result" => {
                let usage = v.get("usage").map(|us| {
                    let g = |k: &str| us.get(k).and_then(Value::as_u64);
                    Usage {
                        input_tokens: g("input_tokens").unwrap_or(0)
                            + g("cache_creation_input_tokens").unwrap_or(0)
                            + g("cache_read_input_tokens").unwrap_or(0),
                        output_tokens: g("output_tokens").unwrap_or(0),
                        cached_input_tokens: g("cache_read_input_tokens"),
                    }
                });
                if let Some(id) = s(&v, "/session_id") {
                    out.push(CliEvent::Session(id));
                }
                if let Some(us) = usage {
                    out.push(CliEvent::Usage {
                        usage: us,
                        cumulative: false,
                    });
                }
                let text = s(&v, "/result");
                if v.get("is_error").and_then(Value::as_bool) == Some(true) {
                    let status = u(&v, "/api_error_status");
                    let msg = text.unwrap_or_else(|| {
                        s(&v, "/subtype").unwrap_or_else(|| "Claude Code failed".into())
                    });
                    out.push(self.failure(classify(CliKind::Claude, None, status, &msg)));
                } else {
                    out.push(CliEvent::Done { text });
                }
            }
            _ => {}
        }
        out
    }
}

/// Parses Codex's JSONL.
#[derive(Debug, Default)]
pub struct CodexParser {
    developer: bool,
    texts: Vec<String>,
    /// Its `web_search` items are allowed.
    web: bool,
}

/// Item types that may appear: text, reasoning, our MCP calls, errors
/// Codex reports as items, and its plan list. Anything else (a shell
/// command, a file change, a web search, a sub-agent...) stops the run.
const CODEX_ALLOWED_ITEMS: [&str; 5] = [
    "agent_message",
    "reasoning",
    "mcp_tool_call",
    "error",
    "todo_list",
];

/// The item type of Codex's own web search (allowed with the web on).
const CODEX_WEB_ITEM: &str = "web_search";

/// Codex's own MCP resource readers, reported as MCP calls on its server
/// `codex`. Codex 0.172.0 offers them whatever the features and the model
/// catalog say (no switch removes them), and they reach only the MCP
/// servers of the run: with `--ignore-user-config` that is ours alone,
/// which has no resources. So they are inert: tolerated (one log line),
/// never a reason to kill the turn. Every other tool of any other server
/// still is. Codex attaches them to its own pseudo-server `codex` or to
/// the server it reads from (ours, `clone-studio`): inert on both.
pub const CODEX_INERT_TOOLS: [&str; 3] = [
    "list_mcp_resources",
    "list_mcp_resource_templates",
    "read_mcp_resource",
];
/// The server name Codex reports for its own tools.
const CODEX_OWN_SERVER: &str = "codex";

/// Why Codex refused an MCP call itself ("MCP tool call requires approval,
/// but approval policy is never"), from a completed call's error or result
/// text; `None` for a call that reached the server.
fn cli_refusal(item: &Value) -> Option<String> {
    let mut texts: Vec<String> = Vec::new();
    if let Some(m) = item.pointer("/error/message").and_then(Value::as_str) {
        texts.push(m.to_string());
    }
    if let Some(c) = item.pointer("/result/content").and_then(Value::as_array) {
        texts.extend(
            c.iter()
                .filter_map(|x| x["text"].as_str().map(String::from)),
        );
    }
    texts
        .into_iter()
        .find(|t| {
            let l = t.to_lowercase();
            l.contains("requires approval") || l.contains("approval policy")
        })
        .map(|t| t.chars().take(200).collect())
}

impl CodexParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_web(web: bool) -> Self {
        Self {
            web,
            ..Self::default()
        }
    }

    pub fn line(&mut self, line: &str) -> Vec<CliEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return vec![];
        };
        let mut out = Vec::new();
        match v.get("type").and_then(Value::as_str).unwrap_or_default() {
            "thread.started" => {
                if let Some(id) = s(&v, "/thread_id") {
                    out.push(CliEvent::Session(id));
                }
            }
            t @ ("item.started" | "item.updated" | "item.completed") => {
                let item = &v["item"];
                let ty = s(item, "/type").unwrap_or_default();
                if self.web && ty == CODEX_WEB_ITEM {
                    if t == "item.started" {
                        out.push(CliEvent::WebTool(ty));
                    }
                    return out;
                }
                if self.developer && matches!(ty.as_str(), "file_change" | "command_execution") {
                    return out;
                }
                if !CODEX_ALLOWED_ITEMS.contains(&ty.as_str()) {
                    out.push(CliEvent::Violation(format!(
                        "Codex tried an action of type {ty:?}, which is not one of Clone Studio's tools."
                    )));
                    return out;
                }
                if ty == "mcp_tool_call"
                    && t == "item.completed"
                    && let Some(why) = cli_refusal(item)
                {
                    // Refused by the CLI itself, before our server saw it
                    // (its approval rule): visible in the log; the turn
                    // goes on, the model reads the refusal.
                    log::warn!(
                        "codex refused the tool {:?}: {why}",
                        s(item, "/tool").unwrap_or_default()
                    );
                }
                match ty.as_str() {
                    "mcp_tool_call" if t == "item.started" => {
                        let server = s(item, "/server").unwrap_or_default();
                        let tool = s(item, "/tool").unwrap_or_default();
                        if (server == CODEX_OWN_SERVER || server == MCP_SERVER_NAME)
                            && CODEX_INERT_TOOLS.contains(&tool.as_str())
                        {
                            log::info!(
                                "codex: {tool} called on {server:?} (inert: only Clone Studio's server is configured, it has no resources)"
                            );
                            return out;
                        }
                        let ours = server == MCP_SERVER_NAME
                            && cs_server::TOOL_NAMES.contains(&tool.as_str());
                        out.push(CliEvent::ToolUse {
                            id: s(item, "/id").unwrap_or_default(),
                            name: format!("{server}/{tool}"),
                            ours,
                        });
                        if !ours {
                            out.push(CliEvent::Violation(if server == MCP_SERVER_NAME {
                                format!(
                                    "Codex tried to use {tool:?}, which Clone Studio's MCP server does not have."
                                )
                            } else {
                                format!(
                                    "Codex tried to use {tool:?} on the MCP server {server:?}, which is not Clone Studio's."
                                )
                            }));
                        }
                    }
                    "agent_message" if t == "item.completed" => {
                        if let Some(text) = s(item, "/text").filter(|t| !t.trim().is_empty()) {
                            // Successive messages are separate paragraphs.
                            let shown = if self.texts.is_empty() {
                                text.clone()
                            } else {
                                format!("\n\n{text}")
                            };
                            self.texts.push(text);
                            out.push(CliEvent::Text(shown));
                        }
                    }
                    _ => {}
                }
            }
            "error" => {
                let msg = s(&v, "/message").unwrap_or_default();
                if let Some(rest) = msg.strip_prefix("Reconnecting...") {
                    // "Reconnecting... 2/5 (unexpected status 401 ...)": signed
                    // out does not get better by retrying.
                    if has(rest, &["401", "unauthorized"]) {
                        out.push(CliEvent::Failed(classify(
                            CliKind::Codex,
                            None,
                            Some(401),
                            rest,
                        )));
                    } else if has(rest, &["usage limit"]) {
                        out.push(CliEvent::Failed(classify(CliKind::Codex, None, None, rest)));
                    } else {
                        let attempt = rest
                            .trim()
                            .split('/')
                            .next()
                            .and_then(|n| n.trim().parse().ok())
                            .unwrap_or(1);
                        out.push(CliEvent::Notice(ProviderEvent::Retrying {
                            attempt,
                            wait_secs: 0.0,
                            reason: "network".into(),
                        }));
                    }
                }
                // Other `error` lines repeat what `turn.failed` says.
            }
            "turn.completed" => {
                let us = &v["usage"];
                out.push(CliEvent::Usage {
                    usage: Usage {
                        input_tokens: u(us, "/input_tokens").unwrap_or(0),
                        output_tokens: u(us, "/output_tokens").unwrap_or(0),
                        cached_input_tokens: u(us, "/cached_input_tokens"),
                    },
                    cumulative: true,
                });
                out.push(CliEvent::Done {
                    text: (!self.texts.is_empty()).then(|| self.texts.join("\n\n")),
                });
            }
            "turn.failed" => {
                let msg = s(&v, "/error/message").unwrap_or_else(|| "Codex failed".into());
                out.push(CliEvent::Failed(classify(CliKind::Codex, None, None, &msg)));
            }
            _ => {}
        }
        out
    }
}

/// Parses opencode's JSONL.
#[derive(Debug, Default)]
pub struct OpencodeParser {
    session: Option<String>,
    texts: Vec<String>,
    /// The turn's tokens so far (a step reports its own).
    usage: Usage,
}

impl OpencodeParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn line(&mut self, line: &str) -> Vec<CliEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return vec![];
        };
        let mut out = Vec::new();
        if let Some(id) = s(&v, "/sessionID")
            && self.session.as_deref() != Some(&id)
        {
            self.session = Some(id.clone());
            out.push(CliEvent::Session(id));
        }
        let part = &v["part"];
        match v.get("type").and_then(Value::as_str).unwrap_or_default() {
            "text" => {
                if let Some(text) = s(part, "/text").filter(|t| !t.trim().is_empty()) {
                    let shown = if self.texts.is_empty() {
                        text.clone()
                    } else {
                        format!("\n\n{text}")
                    };
                    self.texts.push(text);
                    out.push(CliEvent::Text(shown));
                }
            }
            "tool_use" => {
                let name = s(part, "/tool").unwrap_or_default();
                let ours = name
                    .strip_prefix(&super::command::opencode_tool_prefix())
                    .is_some_and(|t| cs_server::TOOL_NAMES.contains(&t));
                out.push(CliEvent::ToolUse {
                    id: s(part, "/id").unwrap_or_default(),
                    name: name.clone(),
                    ours,
                });
                if !ours {
                    out.push(CliEvent::Violation(format!(
                        "opencode used {name:?}, which is not one of Clone Studio's tools."
                    )));
                }
            }
            "step_finish" => {
                let t = &part["tokens"];
                self.usage.input_tokens += u(t, "/input").unwrap_or(0);
                self.usage.output_tokens += u(t, "/output").unwrap_or(0);
                if let Some(c) = u(t, "/cache/read") {
                    *self.usage.cached_input_tokens.get_or_insert(0) += c;
                }
                out.push(CliEvent::Usage {
                    usage: self.usage,
                    cumulative: false,
                });
                if s(part, "/reason").as_deref() != Some("tool-calls") {
                    out.push(CliEvent::Done {
                        text: (!self.texts.is_empty()).then(|| self.texts.join("\n\n")),
                    });
                }
            }
            "error" => {
                let code = s(&v, "/error/type");
                let msg = s(&v, "/error/message")
                    .or_else(|| s(&v, "/error/data/message"))
                    .unwrap_or_else(|| "opencode failed".into());
                out.push(CliEvent::Failed(
                    if code.as_deref() == Some("provider.no-route") {
                        ProviderError::ModelNotFound(msg)
                    } else {
                        classify(CliKind::Opencode, code.as_deref(), None, &msg)
                    },
                ));
            }
            _ => {}
        }
        out
    }
}

/// Either parser.
pub enum Parser {
    Claude(ClaudeParser),
    Codex(CodexParser),
    Opencode(OpencodeParser),
    /// Antigravity CLI: its turn is a two-way protocol (`super::acp`), not
    /// an output to parse line by line.
    None,
}

impl Parser {
    pub(super) fn allow_workspace_edits(&mut self) {
        if let Self::Codex(p) = self {
            p.developer = true;
        }
    }
    /// `web`: the CLI's own web tools are allowed (and only them).
    pub fn new(kind: CliKind, web: bool) -> Self {
        match kind {
            CliKind::Claude => Self::Claude(ClaudeParser::with_web(web)),
            CliKind::Codex => Self::Codex(CodexParser::with_web(web)),
            // No web of its own: the app's web tools are given instead.
            CliKind::Opencode => Self::Opencode(OpencodeParser::new()),
            CliKind::Agy => Self::None,
        }
    }

    pub fn quota_notice(&self) -> Option<&str> {
        match self {
            Self::Claude(p) => p.quota_notice.as_deref(),
            Self::Codex(_) | Self::Opencode(_) | Self::None => None,
        }
    }

    pub fn line(&mut self, line: &str) -> Vec<CliEvent> {
        match self {
            Self::Claude(p) => p.line(line),
            Self::Codex(p) => p.line(line),
            Self::Opencode(p) => p.line(line),
            Self::None => Vec::new(),
        }
    }
}

/// A process that ended without a final event: why, from its exit and
/// stderr (whose last line is shown, cut).
pub fn exit_error(kind: CliKind, code: Option<i32>, stderr: &str) -> ProviderError {
    let last = stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .chars()
        .take(300)
        .collect::<String>();
    let e = classify(kind, None, None, stderr);
    match e {
        ProviderError::Server(_) => ProviderError::Interrupted(format!(
            "{} stopped before finishing (exit {}){}",
            kind.name(),
            code.map(|c| c.to_string())
                .unwrap_or_else(|| "by a signal".into()),
            if last.is_empty() {
                String::new()
            } else {
                format!(": {last}")
            }
        )),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/cli");

    fn parse(kind: CliKind, file: &str) -> Vec<CliEvent> {
        let mut p = Parser::new(kind, false);
        std::fs::read_to_string(format!("{FIX}/{file}"))
            .unwrap()
            .lines()
            .flat_map(|l| p.line(l))
            .collect()
    }

    #[test]
    fn claude_fixture_events() {
        let ev = parse(CliKind::Claude, "claude_tool.jsonl");
        let text: String = ev
            .iter()
            .filter_map(|e| match e {
                CliEvent::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.starts_with("Tu m'avais demandé") && text.ends_with("zonos3-mini)."));
        let tools: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                CliEvent::ToolUse { name, ours, .. } => Some((name.as_str(), *ours)),
                _ => None,
            })
            .collect();
        assert_eq!(
            tools,
            [("mcp__clone-studio__list_voices", true)],
            "once, not per copy"
        );
        assert!(
            matches!(&ev[0], CliEvent::Session(s) if s == "11111111-2222-4333-8444-555555555555")
        );
        assert!(ev.iter().any(
            |e| matches!(e, CliEvent::Init { mcp_connected: true, tools, .. } if tools.len() == 8)
        ));
        assert!(ev.iter().any(
            |e| matches!(e, CliEvent::Usage { cumulative: false, usage } if usage.output_tokens > 0)
        ));
        assert!(matches!(ev.last(), Some(CliEvent::Done { text: Some(t) }) if t == &text));
        assert!(
            !ev.iter()
                .any(|e| matches!(e, CliEvent::Violation(_) | CliEvent::Failed(_)))
        );
        // A malformed line is ignored.
        assert!(ClaudeParser::new().line("{oops").is_empty());
        // Built-in tool attempts are violations.
        assert!(
            parse(CliKind::Claude, "claude_bash_attempt.jsonl")
                .iter()
                .any(|e| matches!(e, CliEvent::Violation(w) if w.contains("Bash")))
        );
        let ev = parse(CliKind::Claude, "claude_not_logged_in.jsonl");
        assert!(
            matches!(ev.iter().find(|e| matches!(e, CliEvent::Failed(_))),
            Some(CliEvent::Failed(e)) if e.kind() == "cli-not-logged-in")
        );
    }

    #[test]
    fn plan_limit_notice_does_not_abort_a_successful_paid_turn() {
        let mut p = ClaudeParser::new();
        let notice = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","rateLimitType":"seven_day","resetsAt":12345}}"#;
        assert!(p.line(notice).is_empty());
        assert!(matches!(
            &p.line(r#"{"type":"result","is_error":false,"result":"OK"}"#)[..],
            [CliEvent::Done { .. }]
        ));
        let mut p = ClaudeParser::new();
        p.line(notice);
        let failed = p.line(
            r#"{"type":"result","is_error":true,"api_error_status":429,"result":"quota exceeded"}"#,
        );
        assert!(
            matches!(&failed[..], [CliEvent::Failed(ProviderError::QuotaExceeded(s))] if s.contains("12345"))
        );
    }

    #[test]
    fn codex_fixture_events() {
        let ev = parse(CliKind::Codex, "codex_tool.jsonl");
        assert!(matches!(&ev[0], CliEvent::Session(_)));
        assert!(ev.iter().any(|e| matches!(e, CliEvent::ToolUse { name, ours: true, .. } if name == "clone-studio/list_voices")));
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::Text(t) if t == "Tu as deux voix. Démo et Demo."))
        );
        assert!(ev.iter().any(|e| matches!(e, CliEvent::Usage { cumulative: true, usage } if usage.input_tokens == 2400 && usage.cached_input_tokens == Some(2000))));
        assert!(matches!(ev.last(), Some(CliEvent::Done { text: Some(_) })));
        let ev = parse(CliKind::Codex, "codex_command_attempt.jsonl");
        assert!(
            matches!(ev.iter().find(|e| matches!(e, CliEvent::Violation(_))), Some(CliEvent::Violation(w)) if w.contains("command_execution"))
        );
        let ev = parse(CliKind::Codex, "codex_usage_limit.jsonl");
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::Failed(e) if e.kind() == "quota-exceeded"))
        );
        let ev = parse(CliKind::Codex, "codex_not_logged_in.jsonl");
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::Failed(e) if e.kind() == "cli-not-logged-in")),
            "at the first 401, not after 15 s of retries"
        );
        // A transient retry is a notice.
        let ev = CodexParser::new().line(r#"{"type":"error","message":"Reconnecting... 2/5 (stream disconnected before completion)"}"#);
        assert!(matches!(
            &ev[..],
            [CliEvent::Notice(ProviderEvent::Retrying { attempt: 2, .. })]
        ));
        // A foreign MCP server is a violation.
        let ev = CodexParser::new().line(r#"{"type":"item.started","item":{"id":"i","type":"mcp_tool_call","server":"github","tool":"create_issue"}}"#);
        assert!(ev.iter().any(|e| matches!(e, CliEvent::Violation(_))));
    }

    /// The session of 2026-11-26 (Codex 0.172.0, gpt-6-luna low): the
    /// model's first action was Codex's own `list_mcp_resources`. Inert:
    /// the turn goes on with our tools; a shell item still stops it, and so
    /// does any other tool on Codex's own server or another server.
    #[test]
    fn codex_resource_readers_are_inert_and_a_shell_still_stops_it() {
        let lines = [
            r#"{"type":"thread.started","thread_id":"t1"}"#,
            r#"{"type":"item.started","item":{"id":"r","type":"mcp_tool_call","server":"codex","tool":"list_mcp_resources","arguments":{}}}"#,
            r#"{"type":"item.completed","item":{"id":"r","type":"mcp_tool_call","server":"codex","tool":"list_mcp_resources","status":"completed"}}"#,
            r#"{"type":"item.started","item":{"id":"m","type":"mcp_tool_call","server":"clone-studio","tool":"open_page","arguments":{"url":"web.whatsapp.com"}}}"#,
            r#"{"type":"item.completed","item":{"id":"m","type":"mcp_tool_call","server":"clone-studio","tool":"open_page","status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"a","type":"agent_message","text":"J'ouvre WhatsApp."}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#,
        ];
        let mut p = CodexParser::new();
        let ev: Vec<CliEvent> = lines.iter().flat_map(|l| p.line(l)).collect();
        assert!(
            !ev.iter().any(|e| matches!(e, CliEvent::Violation(_))),
            "{ev:?}"
        );
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::ToolUse { ours: true, .. }))
        );
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::Done { text: Some(_) }))
        );
        for t in CODEX_INERT_TOOLS {
            // On Codex's own pseudo-server, and attributed to ours.
            for server in ["codex", MCP_SERVER_NAME] {
                let l = format!(
                    r#"{{"type":"item.started","item":{{"id":"x","type":"mcp_tool_call","server":"{server}","tool":"{t}"}}}}"#
                );
                assert!(CodexParser::new().line(&l).is_empty(), "{t} on {server}");
            }
        }
        // A tool our server does not have: stopped, and said so plainly.
        let l = format!(
            r#"{{"type":"item.started","item":{{"id":"x","type":"mcp_tool_call","server":"{MCP_SERVER_NAME}","tool":"exec_command"}}}}"#
        );
        let ev = CodexParser::new().line(&l);
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::Violation(m) if m.contains("does not have"))),
            "{ev:?}"
        );
        // Not inert: a shell item, another tool of Codex's own server, the
        // same names on another server.
        for l in [
            r#"{"type":"item.started","item":{"id":"c","type":"command_execution","command":"ls"}}"#,
            r#"{"type":"item.started","item":{"id":"c","type":"mcp_tool_call","server":"codex","tool":"exec_command"}}"#,
            r#"{"type":"item.started","item":{"id":"c","type":"mcp_tool_call","server":"github","tool":"list_mcp_resources"}}"#,
        ] {
            let ev = CodexParser::new().line(l);
            assert!(
                ev.iter().any(|e| matches!(e, CliEvent::Violation(_))),
                "{l}"
            );
        }
    }

    #[test]
    fn a_call_codex_refuses_itself_is_recognised_and_the_turn_goes_on() {
        let refused = serde_json::json!({"id":"d","type":"mcp_tool_call","server":"clone-studio",
            "tool":"request_voice_deletion","status":"failed",
            "error":{"message":"MCP tool call requires approval, but approval policy is never"}});
        assert_eq!(
            cli_refusal(&refused).as_deref(),
            Some("MCP tool call requires approval, but approval policy is never")
        );
        let in_result = serde_json::json!({"result":{"content":[{"type":"text",
            "text":"MCP tool call requires approval, but approval policy is never"}]}});
        assert!(cli_refusal(&in_result).is_some());
        let fine = serde_json::json!({"result":{"content":[{"type":"text","text":"1 request waits."}]},"error":null});
        assert!(cli_refusal(&fine).is_none());
        let line = format!(r#"{{"type":"item.completed","item":{refused}}}"#);
        let ev = CodexParser::new().line(&line);
        assert!(
            !ev.iter()
                .any(|e| matches!(e, CliEvent::Violation(_) | CliEvent::Failed(_))),
            "{ev:?}"
        );
    }

    #[test]
    fn the_watchers_allow_only_the_two_web_tools() {
        let init = |tools: &str| {
            format!(
                r#"{{"type":"system","subtype":"init","session_id":"11111111-2222-4333-8444-555555555555","tools":[{tools}],"mcp_servers":[{{"name":"clone-studio","status":"connected"}}]}}"#
            )
        };
        let violation = |evs: &[CliEvent]| evs.iter().any(|e| matches!(e, CliEvent::Violation(_)));
        let start = |id: &str, name: &str| {
            format!(
                r#"{{"type":"stream_event","event":{{"type":"content_block_start","index":1,"content_block":{{"type":"tool_use","id":"{id}","name":"{name}","input":{{}}}}}}}}"#
            )
        };
        let tools = r#""mcp__clone-studio__list_voices","WebSearch","WebFetch""#;
        // Web off: the two web tools are violations like any built-in.
        let mut off = ClaudeParser::with_web(false);
        assert!(violation(&off.line(&init(tools))));
        assert!(violation(&off.line(&start("t1", "WebSearch"))));
        // Web on: those two pass, nothing else does.
        let mut on = ClaudeParser::with_web(true);
        assert!(!violation(&on.line(&init(tools))));
        assert!(violation(&on.line(&init(r#""WebSearch","Bash""#))));
        let ev = on.line(&start("t2", "WebSearch"));
        assert_eq!(ev, [CliEvent::WebTool("WebSearch".into())]);
        for bad in [
            "Bash",
            "Read",
            "Write",
            "Edit",
            "Agent",
            "WebSearch2",
            "mcp__other__x",
        ] {
            assert!(
                violation(&on.line(&start(&format!("b-{bad}"), bad))),
                "{bad}"
            );
        }
        // The fetch's URL and the search's links become sources.
        let ev = on.line(r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t3","name":"WebFetch","input":{"url":"https://maree.example/brest","prompt":"heure"}}]}}"#);
        assert!(
            ev.iter()
                .any(|e| matches!(e, CliEvent::Sources(s) if s.read[0].site == "maree.example"))
        );
        let ev = on.line(r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t2","content":"Web search results for query: \"marée\"\n\nLinks: [{\"title\":\"Marées\",\"url\":\"https://a.example/m\"},{\"title\":\"SHOM\",\"url\":\"https://shom.example/\"}]\n\nSummary"}]}}"#);
        assert!(
            ev.iter().any(|e| matches!(e, CliEvent::Sources(s) if s.found.len() == 2 && s.found[0].title == "Marées")),
            "{ev:?}"
        );
        // Codex: its web_search item passes only with the web on.
        let item =
            r#"{"type":"item.started","item":{"id":"i1","type":"web_search","query":"marée"}}"#;
        assert!(violation(&CodexParser::with_web(false).line(item)));
        assert_eq!(
            CodexParser::with_web(true).line(item),
            [CliEvent::WebTool("web_search".into())]
        );
        let cmd = r#"{"type":"item.started","item":{"id":"i2","type":"command_execution","command":"ls"}}"#;
        assert!(violation(&CodexParser::with_web(true).line(cmd)));
    }

    /// Recorded from Claude Code 2.1.330 run with the web on against a local
    /// fake Messages API (2026-11-21) that answered with a WebSearch, a Bash
    /// and a Read call, and served the search's results: the CLI refused
    /// Bash and Read itself, ran the search, and gave the links.
    #[test]
    fn claude_web_fixture() {
        let lines = std::fs::read_to_string(format!("{FIX}/claude_web_search.jsonl")).unwrap();
        let run = |web: bool| -> Vec<CliEvent> {
            let mut p = Parser::new(CliKind::Claude, web);
            lines.lines().flat_map(|l| p.line(l)).collect()
        };
        let ev = run(true);
        let violations: Vec<&String> = ev
            .iter()
            .filter_map(|e| match e {
                CliEvent::Violation(w) => Some(w),
                _ => None,
            })
            .collect();
        // The scripted Bash and Read are violations (the app kills the run
        // at the first); the init and the search are not.
        assert_eq!(violations.len(), 2, "{violations:?}");
        assert!(violations[0].contains("Bash") && violations[1].contains("Read"));
        assert!(ev.contains(&CliEvent::WebTool("WebSearch".into())));
        let found: Vec<&cs_server::WebSource> = ev
            .iter()
            .filter_map(|e| match e {
                CliEvent::Sources(s) => Some(s.found.iter()),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].site.as_str(), found[0].title.as_str()),
            ("maree.example", "Marees a Brest")
        );
        // The same stream with the web off: stopped at the init.
        let off = run(false);
        assert!(
            matches!(&off[1], CliEvent::Violation(w) if w.contains("WebFetch")),
            "{:?}",
            off[1]
        );
    }

    #[test]
    fn errors_are_classified() {
        let c = |code, status, m: &str| classify(CliKind::Claude, code, status, m).kind();
        assert_eq!(
            c(Some("authentication_failed"), None, "x"),
            "cli-not-logged-in"
        );
        assert_eq!(
            c(None, None, "Not logged in · Please run /login"),
            "cli-not-logged-in"
        );
        assert_eq!(
            c(Some("rate_limit"), Some(429), "Too many requests"),
            "rate-limited"
        );
        assert_eq!(
            c(None, None, "Claude AI usage limit reached|1795388400"),
            "quota-exceeded"
        );
        assert_eq!(c(Some("billing_error"), None, "x"), "quota-exceeded");
        assert_eq!(c(None, Some(529), "Overloaded"), "overloaded");
        assert_eq!(c(None, Some(404), "model: bogus-model"), "model-not-found");
        assert_eq!(c(None, Some(400), "bad"), "invalid-request");
        assert_eq!(c(None, None, "Unable to connect: ECONNREFUSED"), "network");
        assert_eq!(c(None, Some(500), "Internal"), "server");
        let x = |m: &str| classify(CliKind::Codex, None, None, m).kind();
        assert_eq!(
            x("You’ve hit your usage limit. Visit https://chatgpt.com/settings/usage"),
            "quota-exceeded"
        );
        assert_eq!(
            x("unexpected status 401 Unauthorized: Missing bearer"),
            "cli-not-logged-in"
        );
        assert_eq!(
            x("The model `gpt-9` does not exist or you do not have access to it."),
            "model-not-found"
        );
        assert_eq!(
            x("Unsupported value: 'max' is not supported with this model for reasoning.effort"),
            "unsupported-effort"
        );
        assert_eq!(
            exit_error(CliKind::Codex, Some(1), "thread 'main' panicked\nboom").kind(),
            "interrupted"
        );
    }
}
