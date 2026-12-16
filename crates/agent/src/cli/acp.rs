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

//! Antigravity CLI as a brain, through its Agent Client Protocol server
//! (`agy acp`): JSON-RPC 2.0, one message per line, both ways on the
//! program's stdio. Everything here was observed with `agy` 1.5.24 on
//! Windows (2026-12-04, `docs/decisions/assistant-and-brains.md`).
//!
//! One process per turn, like the other CLIs: `initialize`, then
//! `session/new` or `session/resume` (the program keeps its sessions on
//! disk), `session/set_model` when a model is chosen, `session/prompt`,
//! and the text arrives as `session/update` notifications until the
//! prompt's answer. Stdin is then closed and the program ends by itself
//! (it saves the session while it ends).
//!
//! **Only Clone Studio's tools**, in four layers, none of them the model's:
//!
//! 1. *The program runs an agent of ours.* The default agent of an ACP
//!    session has the program's own tools (shell, files, web search,
//!    sub-agents, schedules), and its web search and its reads inside the
//!    working folder run without asking anyone. So the session runs a
//!    custom agent the app writes in the turn's working folder
//!    ([`agent_file`], `--agent`): `excludeDefaultComponents` removes the
//!    default prompt and every built-in tool, `tools` is empty, and
//!    `mcpServers` names our server alone, so that the tools offered are
//!    ours plus three the program keeps ([`INERT_TOOLS`]). The working
//!    folder is the app's and holds nothing else.
//! 2. *The agent is checked before the first word is sent.* A name the
//!    program does not find, or a file it cannot read, makes it fall back
//!    to its default agent without an error. Each session announces its
//!    slash commands right after it opens: the restricted agent's are a
//!    known few ([`RESTRICTED_COMMANDS`]), the default agent's are many
//!    more. Anything outside the known few, or no announcement in time,
//!    ends the run before the prompt is sent.
//! 3. *Permissions are decided here.* The program asks before each MCP
//!    tool (`session/request_permission`), named `mcp_<server>_<tool>` or,
//!    when the server's tools are many, as its one `call_mcp_tool` with
//!    the server and the tool as arguments: one of our tools is allowed
//!    once, never "always"; a request for anything else is a sign that the
//!    session is not the restricted one, and ends the run.
//! 4. *Every tool the session starts is watched.* A `tool_call` naming
//!    anything but our tools or the inert three ends the run at once.
//!
//! Nothing is written to the user's Antigravity settings: the MCP server
//! is given with the session and the agent file is the app's own. The
//! program keeps its sessions and a cache of our tools' schemas in its own
//! data folder, as it does for every client.

use serde_json::{Value, json};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::brain::CliBrain;
use super::process::{Session, Spawn};
use super::stream::classify;
use super::{CliKind, MCP_SERVER_NAME, command};
use crate::delegated::{DelegatedEvent, DelegatedRequest, DelegatedResponse, McpAccess};
use crate::provider::{ProviderError, Usage};

/// The agent the session runs, as the program knows it.
pub const AGENT_NAME: &str = "clone-studio-brain";

/// The slash commands a session of the restricted agent announces: skills
/// the program gives every agent, which do nothing without tools (`plan`,
/// `grill-me`, `learn` on `agy` 1.5.24; `plan`, `learn`, `usage` on `agy`
/// 1.5.31). The default agent announces these and its own (`compact`,
/// `schedule`, `browser`...), so a list within this one is how the
/// restriction is known to be in effect. A new name fails the check on
/// purpose: it has to be looked at before it is trusted.
pub const RESTRICTED_COMMANDS: [&str; 4] = ["plan", "grill-me", "learn", "usage"];

/// Built-in tools the restricted agent keeps. `list_resources` and
/// `read_resource` reach the MCP servers the agent names, ours alone
/// (another server is refused: "not allowed in this context");
/// `manage_task` lists and stops the session's own background tasks, of
/// which there are none without a shell.
pub const INERT_TOOLS: [&str; 3] = ["list_resources", "read_resource", "manage_task"];

/// How long the session's announcement of its commands is waited for (it
/// came within 0.1 s of the session's opening).
const VERIFY_WAIT: Duration = Duration::from_secs(15);
/// How long the program gets to end by itself once stdin is closed (it
/// took 0.1 to 2.5 s).
const END_GRACE: Duration = Duration::from_secs(8);
/// The same after a cancellation, when the user is waiting.
const CANCEL_GRACE: Duration = Duration::from_secs(2);

/// The name the program gives one of our tools: `mcp_clone-studio_<tool>`.
pub fn tool_name(tool: &str) -> String {
    format!("mcp_{MCP_SERVER_NAME}_{tool}")
}

/// Whether `name` is one of Clone Studio's tools as the program names them.
pub fn tool_is_ours(name: &str) -> bool {
    name.strip_prefix("mcp_")
        .and_then(|r| r.strip_prefix(MCP_SERVER_NAME))
        .and_then(|r| r.strip_prefix('_'))
        .is_some_and(|t| cs_server::TOOL_NAMES.contains(&t))
}

/// The program's one tool for every MCP server, which it offers in place
/// of a tool per MCP tool when the servers' tools are many: the server and
/// the tool are its arguments.
pub const MCP_CALL: &str = "call_mcp_tool";

/// Whether a tool call (a `tool_call` update, or the call a permission is
/// asked for) is a call of one of Clone Studio's tools: by its own name, or
/// through [`MCP_CALL`] with our server and one of our tools as arguments.
pub fn call_is_ours(call: &Value) -> bool {
    let name = call.get("name").and_then(Value::as_str).unwrap_or_default();
    if tool_is_ours(name) {
        return true;
    }
    if name != MCP_CALL {
        return false;
    }
    let Some(args) = call.get("rawInput").or_else(|| call.get("args")) else {
        return false;
    };
    let arg = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
    arg("ServerName") == MCP_SERVER_NAME && cs_server::TOOL_NAMES.contains(&arg("ToolName"))
}

/// Where the agent's file goes in the working folder (a project agent).
pub fn agent_path(cwd: &Path) -> PathBuf {
    cwd.join(".agents")
        .join("agents")
        .join(format!("{AGENT_NAME}.md"))
}

/// The agent's file: what restricts the session, then the system prompt
/// (everything after the front matter). Line feeds only, and no value that
/// needs quoting: a front matter the program cannot read is a silent
/// fallback to its default agent.
pub fn agent_file(system: &str) -> String {
    format!(
        "---\n\
         name: {AGENT_NAME}\n\
         description: Clone Studio\n\
         mainAgent: true\n\
         subagent: false\n\
         excludeDefaultComponents: true\n\
         inheritMcp: false\n\
         inheritCustomizations: false\n\
         tools: []\n\
         mcpServers:\n  - name: {MCP_SERVER_NAME}\n\
         ---\n\n{}\n",
        system.replace("\r\n", "\n").trim()
    )
}

/// The agent's file for a tool-less one-shot prompt (reply drafting,
/// outreach template): no built-in tools and no MCP servers.
pub fn agent_file_no_tools(system: &str) -> String {
    format!(
        "---\n\
         name: {AGENT_NAME}\n\
         description: Clone Studio\n\
         mainAgent: true\n\
         subagent: false\n\
         excludeDefaultComponents: true\n\
         inheritMcp: false\n\
         inheritCustomizations: false\n\
         tools: []\n\
         mcpServers: []\n\
         ---\n\n{}\n",
        system.replace("\r\n", "\n").trim()
    )
}

/// The command line: the ACP server with our agent, without the program's
/// default skills, its log in the run's private folder.
pub fn args(log: &Path) -> Vec<OsString> {
    vec![
        "acp".into(),
        "--agent".into(),
        AGENT_NAME.into(),
        "--include-default-customizations=false".into(),
        "--log-file".into(),
        log.as_os_str().to_owned(),
    ]
}

/// What a turn sends.
pub struct Setup {
    /// The working folder, as the program is started in it.
    pub cwd: String,
    /// `None` for a tool-less run (no MCP server offered, every tool refused).
    pub mcp: Option<McpAccess>,
    /// The session to continue.
    pub resume: Option<String>,
    pub model: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Initializing,
    Opening,
    /// The session is open; its commands are not announced yet.
    Verifying,
    SettingModel,
    Prompting,
    Done,
}

/// What a line leads to.
#[derive(Debug, Default, PartialEq)]
pub struct Reaction {
    /// Lines to write to the program.
    pub send: Vec<String>,
    pub events: Vec<DelegatedEvent>,
}

/// The protocol's client side for one turn: lines in, lines and events
/// out. No I/O, so that it is tested on recorded lines.
pub struct Client {
    setup: Setup,
    state: State,
    next_id: u64,
    /// The id of the request whose answer is awaited.
    waiting: Option<u64>,
    session: Option<String>,
    /// The commands were announced and are the restricted agent's.
    verified: bool,
    text: String,
    usage: Option<Usage>,
    /// What to tell the program before a run that is ended as unsafe.
    parting: Vec<String>,
}

/// A tool's name as the program gave it, fit for a log line: its plain
/// characters, cut.
fn shown(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(80)
        .collect()
}

fn unsafe_session(why: &str) -> ProviderError {
    ProviderError::CliUnsafe(format!(
        "{} is not limited to Clone Studio's tools ({why})",
        CliKind::Agy.name()
    ))
}

/// A JSON-RPC error of the program as a typed error.
fn rpc_error(error: &Value) -> ProviderError {
    let message = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("no message");
    // -32000 is the protocol's "authentication required".
    if error.get("code").and_then(Value::as_i64) == Some(-32000)
        || message.to_lowercase().contains("authentication required")
    {
        return ProviderError::CliNotLoggedIn {
            name: CliKind::Agy.name().into(),
            login: CliKind::Agy.login_command().into(),
        };
    }
    classify(CliKind::Agy, None, None, message)
}

impl Client {
    pub fn new(setup: Setup) -> Self {
        Self {
            setup,
            state: State::Initializing,
            next_id: 0,
            waiting: None,
            session: None,
            verified: false,
            text: String::new(),
            usage: None,
            parting: Vec::new(),
        }
    }

    /// The last lines for the program when [`Self::line`] ended the run:
    /// the refusal of what it asked, the order to stop. Sent before it is
    /// killed, which is what stops it.
    pub fn parting(&mut self) -> Vec<String> {
        std::mem::take(&mut self.parting)
    }

    fn stop_line(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        Some(
            json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": {"sessionId": session},
            })
            .to_string(),
        )
    }

    fn request(&mut self, method: &str, params: Value) -> String {
        self.next_id += 1;
        self.waiting = Some(self.next_id);
        json!({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
            .to_string()
    }

    /// The first line: no file access and no terminal are offered to the
    /// program, so it has nothing of the client's to ask for.
    pub fn open(&mut self) -> String {
        self.request(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                },
                "clientInfo": {
                    "name": "clone-studio",
                    "title": "Clone Studio",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        )
    }

    fn servers(&self) -> Value {
        match &self.setup.mcp {
            Some(mcp) => json!([{
                "type": "http",
                "name": MCP_SERVER_NAME,
                "url": mcp.url,
                "headers": [{
                    "name": "Authorization",
                    "value": format!("Bearer {}", mcp.token),
                }],
            }]),
            None => json!([]),
        }
    }

    fn open_session(&mut self) -> String {
        self.state = State::Opening;
        let servers = self.servers();
        match self.setup.resume.clone() {
            Some(id) => self.request(
                "session/resume",
                json!({"sessionId": id, "cwd": self.setup.cwd, "mcpServers": servers}),
            ),
            None => self.request(
                "session/new",
                json!({"cwd": self.setup.cwd, "mcpServers": servers}),
            ),
        }
    }

    /// The session is open and verified: the model, then the words.
    fn proceed(&mut self) -> String {
        let session = self.session.clone().unwrap_or_default();
        match self.setup.model.take() {
            Some(model) => {
                self.state = State::SettingModel;
                self.request(
                    "session/set_model",
                    json!({"sessionId": session, "modelId": model}),
                )
            }
            None => {
                self.state = State::Prompting;
                let text = std::mem::take(&mut self.setup.text);
                self.request(
                    "session/prompt",
                    json!({
                        "sessionId": session,
                        "prompt": [{"type": "text", "text": text}],
                    }),
                )
            }
        }
    }

    /// The session is open and its commands are awaited (the caller bounds
    /// that wait).
    pub fn verifying(&self) -> bool {
        self.state == State::Verifying
    }

    pub fn done(&self) -> bool {
        self.state == State::Done
    }

    /// The session, once the program named it.
    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// What to send when the turn is cancelled, if a prompt is running.
    pub fn cancel(&self) -> Option<String> {
        (self.state == State::Prompting)
            .then(|| self.stop_line())
            .flatten()
    }

    /// The turn's answer, once [`Self::done`].
    pub fn response(self) -> DelegatedResponse {
        DelegatedResponse {
            text: self.text,
            session: self.session,
            usage: self.usage,
            usage_cumulative: false,
        }
    }

    /// One line the program wrote. A line that is not a JSON-RPC message
    /// is ignored: the program writes its diagnostics elsewhere, and a
    /// stray line must not end a turn.
    pub fn line(&mut self, line: &str) -> Result<Reaction, ProviderError> {
        let mut out = Reaction::default();
        let Ok(msg) = serde_json::from_str::<Value>(line) else {
            return Ok(out);
        };
        if !msg.is_object() {
            return Ok(out);
        }
        let method = msg.get("method").and_then(Value::as_str);
        match (method, msg.get("id")) {
            (Some(method), Some(id)) => self.asked(method, id, &msg, &mut out)?,
            (Some("session/update"), None) => self.update(&msg, &mut out)?,
            (Some(_), None) => {}
            (None, Some(id)) => {
                if self.waiting.is_some() && id.as_u64() == self.waiting {
                    self.waiting = None;
                    self.answered(&msg, &mut out)?;
                }
            }
            (None, None) => {}
        }
        Ok(out)
    }

    /// A request of the program's.
    fn asked(
        &mut self,
        method: &str,
        id: &Value,
        msg: &Value,
        out: &mut Reaction,
    ) -> Result<(), ProviderError> {
        if method != "session/request_permission" {
            // Nothing else was offered (`initialize`): refused, whatever
            // it is.
            out.send.push(
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": -32601, "message": "Method not found"},
                })
                .to_string(),
            );
            return Ok(());
        }
        let name = msg
            .pointer("/params/toolCall/name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let same_session = msg.pointer("/params/sessionId").and_then(Value::as_str)
            == self.session.as_deref()
            && self.session.is_some();
        let ours =
            self.setup.mcp.is_some() && msg.pointer("/params/toolCall").is_some_and(call_is_ours);
        if !(self.state == State::Prompting && same_session && ours) {
            // The restricted agent has no other tool to ask about: refused,
            // and the run ends.
            log::warn!(
                "assistant (CLI): permission asked for something that is not ours: {}",
                shown(name)
            );
            let reject = msg
                .pointer("/params/options")
                .and_then(Value::as_array)
                .and_then(|o| {
                    o.iter()
                        .find(|o| o.get("kind").and_then(Value::as_str) == Some("reject_once"))
                })
                .and_then(|o| o.get("optionId"))
                .cloned();
            let outcome = match reject {
                Some(id) => json!({"outcome": "selected", "optionId": id}),
                None => json!({"outcome": "cancelled"}),
            };
            self.parting.push(
                json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}).to_string(),
            );
            self.parting.extend(self.stop_line());
            return Err(unsafe_session("it asked to use a tool of its own"));
        }
        // Once, never "always": every call is decided here.
        let option = msg
            .pointer("/params/options")
            .and_then(Value::as_array)
            .and_then(|o| {
                o.iter()
                    .find(|o| o.get("kind").and_then(Value::as_str) == Some("allow_once"))
            })
            .and_then(|o| o.get("optionId"))
            .cloned();
        let outcome = match option {
            Some(id) => json!({"outcome": "selected", "optionId": id}),
            None => json!({"outcome": "cancelled"}),
        };
        out.send
            .push(json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}).to_string());
        Ok(())
    }

    /// A `session/update` notification.
    fn update(&mut self, msg: &Value, out: &mut Reaction) -> Result<(), ProviderError> {
        let session = msg.pointer("/params/sessionId").and_then(Value::as_str);
        if self.session.is_some() && session != self.session.as_deref() {
            return Ok(());
        }
        let Some(update) = msg.pointer("/params/update") else {
            return Ok(());
        };
        match update.get("sessionUpdate").and_then(Value::as_str) {
            Some("available_commands_update") => {
                let names: Vec<&str> = update
                    .get("availableCommands")
                    .and_then(Value::as_array)
                    .map(|c| {
                        c.iter()
                            .map(|c| c.get("name").and_then(Value::as_str).unwrap_or_default())
                            .collect()
                    })
                    .unwrap_or_default();
                let extra: Vec<&str> = names
                    .iter()
                    .copied()
                    .filter(|n| !RESTRICTED_COMMANDS.contains(n))
                    .collect();
                if !extra.is_empty() {
                    log::warn!(
                        "assistant (CLI): the session is not the restricted agent's (unexpected commands: {:?})",
                        extra
                    );
                    return Err(unsafe_session("it did not start the restricted agent"));
                }
                self.verified = true;
                if self.state == State::Verifying {
                    let line = self.proceed();
                    out.send.push(line);
                }
            }
            Some("agent_message_chunk") if self.state == State::Prompting => {
                if let Some(t) = update.pointer("/content/text").and_then(Value::as_str)
                    && !t.is_empty()
                {
                    self.text.push_str(t);
                    out.events.push(DelegatedEvent::Text(t.to_string()));
                }
            }
            Some("tool_call" | "tool_call_update") => {
                let name = update
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let allowed = (self.setup.mcp.is_some() && call_is_ours(update))
                    || INERT_TOOLS.contains(&name);
                if !allowed {
                    log::warn!(
                        "assistant (CLI): a tool that is not ours started: {}",
                        shown(name)
                    );
                    self.parting.extend(self.stop_line());
                    return Err(unsafe_session("a tool of its own started"));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The answer to the request that was awaited.
    fn answered(&mut self, msg: &Value, out: &mut Reaction) -> Result<(), ProviderError> {
        let error = msg.get("error").filter(|e| !e.is_null());
        let result = msg.get("result");
        match self.state {
            State::Initializing => {
                if let Some(e) = error {
                    return Err(rpc_error(e));
                }
                let version = result.and_then(|r| r.get("protocolVersion"));
                if version.and_then(Value::as_u64) != Some(1) {
                    return Err(ProviderError::Protocol(format!(
                        "{} speaks another version of the protocol",
                        CliKind::Agy.name()
                    )));
                }
                let line = self.open_session();
                out.send.push(line);
            }
            State::Opening => {
                if let Some(e) = error {
                    let failure = rpc_error(e);
                    if self.setup.resume.take().is_some()
                        && !matches!(failure, ProviderError::CliNotLoggedIn { .. })
                    {
                        // The saved session is gone: a new one, rather
                        // than a conversation that fails for ever.
                        log::warn!("assistant (CLI): the session could not be resumed; a new one");
                        let line = self.open_session();
                        out.send.push(line);
                        return Ok(());
                    }
                    return Err(failure);
                }
                let id = result
                    .and_then(|r| r.get("sessionId"))
                    .and_then(Value::as_str)
                    .or(self.setup.resume.as_deref())
                    .unwrap_or_default()
                    .to_string();
                command::check_session(&id)?;
                self.session = Some(id.clone());
                out.events.push(DelegatedEvent::Session(id));
                if self.verified {
                    let line = self.proceed();
                    out.send.push(line);
                } else {
                    self.state = State::Verifying;
                }
            }
            State::SettingModel => {
                if let Some(e) = error {
                    let message = e.get("message").and_then(Value::as_str).unwrap_or_default();
                    return Err(ProviderError::ModelNotFound(message.to_string()));
                }
                let line = self.proceed();
                out.send.push(line);
            }
            State::Prompting => {
                if let Some(e) = error {
                    return Err(rpc_error(e));
                }
                let result = result.cloned().unwrap_or(Value::Null);
                if result.get("stopReason").and_then(Value::as_str) == Some("cancelled") {
                    return Err(ProviderError::Cancelled);
                }
                let n = |k: &str| {
                    result
                        .pointer(&format!("/usage/{k}"))
                        .and_then(Value::as_u64)
                };
                self.usage = n("inputTokens").map(|input| {
                    // The program counts cached input apart from the rest.
                    let cached = n("cachedReadTokens");
                    Usage {
                        input_tokens: input + cached.unwrap_or(0),
                        output_tokens: n("outputTokens").unwrap_or(0),
                        cached_input_tokens: cached,
                    }
                });
                // A turn the program could not run ends normally, its
                // reason given as the answer behind a warning sign and
                // without a token count.
                let failed = self.text.trim_start().strip_prefix('\u{26a0}');
                if self.usage.is_none()
                    && let Some(reason) = failed
                {
                    return Err(classify(CliKind::Agy, None, None, reason));
                }
                self.state = State::Done;
            }
            State::Verifying | State::Done => {}
        }
        Ok(())
    }
}

/// Removes the turn's files from the working folder and the run's folder.
struct Cleanup(Vec<PathBuf>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Runs one turn of `brain` (Antigravity CLI).
pub async fn run_turn(
    brain: &CliBrain,
    req: &DelegatedRequest<'_>,
    on_event: &(dyn Fn(DelegatedEvent) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<DelegatedResponse, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let io = |e: std::io::Error| ProviderError::Local(format!("Could not prepare the run: {e}"));
    super::brain::private_dir(&brain.run_dir).map_err(io)?;
    let agent = agent_path(&brain.cwd);
    if let Some(dir) = agent.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let log = brain.run_dir.join("agy-acp.log");
    let _cleanup = Cleanup(vec![agent.clone(), log.clone()]);
    // The program still offers its MCP resource readers: the model is told
    // there is nothing to list (as for Codex).
    let system = format!(
        "{}\n\n{}",
        req.system,
        crate::lang::line("cli.tools_only", &[])
    );
    command::write_private(&agent, &agent_file(&system)).map_err(io)?;
    // The id the program knows: the model and its level, put together
    // again by the code that took its list apart.
    let model = brain
        .model
        .as_deref()
        .filter(|m| !m.is_empty())
        .map(|m| super::models::agy_model_id(m, brain.effort.as_deref()));
    if let Some(model) = &model {
        command::check_model(model)?;
    }
    if let Some(id) = req.resume {
        command::check_session(id)?;
    }
    let spawn = Spawn {
        program: brain.program.clone(),
        args: args(&log),
        // The token goes with the session (`session/new`), on stdin.
        env: command::environment(
            CliKind::Agy,
            &brain.program,
            &brain.home,
            &|k| (brain.env)(k),
            None,
        ),
        cwd: brain.cwd.clone(),
        stdin: None,
    };
    let mut client = Client::new(Setup {
        cwd: brain.cwd.to_string_lossy().into_owned(),
        mcp: Some(req.mcp.clone()),
        resume: req.resume.map(String::from),
        model,
        text: req.user_text.to_string(),
    });
    let mut session = Session::open(&spawn, brain.registry.as_ref(), "agy-cli").await?;
    crate::timing::mark(|t| t.request(std::time::Instant::now()));
    let first = client.open();
    if let Err(e) = session.send(&first).await {
        session.close().await;
        return Err(e);
    }
    let deadline = tokio::time::sleep(brain.timeout);
    tokio::pin!(deadline);
    // Armed while the session's commands are awaited.
    let verify = tokio::time::sleep(VERIFY_WAIT);
    tokio::pin!(verify);
    let mut verify_armed = false;
    let outcome: Result<(), ProviderError> = loop {
        if client.done() {
            break Ok(());
        }
        if client.verifying() && !verify_armed {
            verify_armed = true;
            verify
                .as_mut()
                .reset(tokio::time::Instant::now() + VERIFY_WAIT);
        }
        tokio::select! {
            _ = cancel.cancelled() => break Err(ProviderError::Cancelled),
            _ = &mut deadline => break Err(ProviderError::Timeout(format!(
                "no complete answer within {} s", brain.timeout.as_secs()))),
            _ = &mut verify, if client.verifying() => {
                log::warn!("assistant (CLI): the session did not announce its commands");
                break Err(unsafe_session("it did not confirm the restricted agent"));
            }
            line = session.line() => match line {
                Ok(Some(line)) => match client.line(&line) {
                    Ok(reaction) => {
                        for e in reaction.events {
                            on_event(e);
                        }
                        let mut failed = None;
                        for l in &reaction.send {
                            if let Err(e) = session.send(l).await {
                                failed = Some(e);
                                break;
                            }
                        }
                        if let Some(e) = failed {
                            break Err(e);
                        }
                    }
                    Err(e) => {
                        for l in client.parting() {
                            let _ = session.send(&l).await;
                        }
                        break Err(e);
                    }
                },
                // The program closed its output before the answer.
                Ok(None) => break Err(ProviderError::Interrupted(String::new())),
                Err(e) => break Err(e),
            },
        }
    };
    match outcome {
        Ok(()) => {
            session.finish(END_GRACE).await;
            Ok(client.response())
        }
        Err(ProviderError::Cancelled) => {
            // Told to stop, then left a moment to save the session, so
            // that the next turn can continue it.
            if let Some(line) = client.cancel() {
                let _ = session.send(&line).await;
            }
            session.finish(CANCEL_GRACE).await;
            Err(ProviderError::Cancelled)
        }
        Err(ProviderError::Interrupted(m)) if m.is_empty() => {
            let (code, stderr) = session.finish(Duration::from_secs(2)).await;
            Err(super::stream::exit_error(CliKind::Agy, code, &stderr))
        }
        Err(e) => {
            session.close().await;
            Err(e)
        }
    }
}

/// Runs a single tool-less prompt through Antigravity CLI's restricted agent
/// (`tools: []`, `mcpServers: []`): no MCP server is attached, every tool call
/// or permission request terminates the run, and work happens in an isolated
/// private folder removed on exit.
pub async fn ask_no_tools(
    brain: &CliBrain,
    system: &str,
    user_text: &str,
    cancel: &CancellationToken,
) -> Result<String, ProviderError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);

    struct DirCleanup(PathBuf);
    impl Drop for DirCleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let io = |e: std::io::Error| ProviderError::Local(format!("Could not prepare the run: {e}"));
    super::brain::private_dir(&brain.run_dir).map_err(io)?;
    let work = brain.run_dir.join(format!(
        "agy-draft-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    super::brain::private_dir(&work).map_err(io)?;
    let _cleanup = DirCleanup(work.clone());
    let agent = agent_path(&work);
    if let Some(dir) = agent.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    let log = work.join("agy-acp.log");
    command::write_private(&agent, &agent_file_no_tools(system)).map_err(io)?;
    let model = brain
        .model
        .as_deref()
        .filter(|m| !m.is_empty())
        .map(|m| super::models::agy_model_id(m, brain.effort.as_deref()));
    if let Some(model) = &model {
        command::check_model(model)?;
    }
    let spawn = Spawn {
        program: brain.program.clone(),
        args: args(&log),
        env: command::environment(
            CliKind::Agy,
            &brain.program,
            &brain.home,
            &|k| (brain.env)(k),
            None,
        ),
        cwd: work.clone(),
        stdin: None,
    };
    let mut client = Client::new(Setup {
        cwd: work.to_string_lossy().into_owned(),
        mcp: None,
        resume: None,
        model,
        text: user_text.to_string(),
    });
    let mut session = Session::open(&spawn, brain.registry.as_ref(), "agy-cli-draft").await?;
    let first = client.open();
    if let Err(e) = session.send(&first).await {
        session.close().await;
        return Err(e);
    }
    let deadline = tokio::time::sleep(brain.timeout);
    tokio::pin!(deadline);
    let verify = tokio::time::sleep(VERIFY_WAIT);
    tokio::pin!(verify);
    let mut verify_armed = false;
    let outcome: Result<(), ProviderError> = loop {
        if client.done() {
            break Ok(());
        }
        if client.verifying() && !verify_armed {
            verify_armed = true;
            verify
                .as_mut()
                .reset(tokio::time::Instant::now() + VERIFY_WAIT);
        }
        tokio::select! {
            _ = cancel.cancelled() => break Err(ProviderError::Cancelled),
            _ = &mut deadline => break Err(ProviderError::Timeout(format!(
                "no complete answer within {} s", brain.timeout.as_secs()))),
            _ = &mut verify, if client.verifying() => {
                log::warn!("assistant (CLI draft): the session did not announce its commands");
                break Err(unsafe_session("it did not confirm the restricted agent"));
            }
            line = session.line() => match line {
                Ok(Some(line)) => match client.line(&line) {
                    Ok(reaction) => {
                        let mut failed = None;
                        for l in &reaction.send {
                            if let Err(e) = session.send(l).await {
                                failed = Some(e);
                                break;
                            }
                        }
                        if let Some(e) = failed {
                            break Err(e);
                        }
                    }
                    Err(e) => {
                        for l in client.parting() {
                            let _ = session.send(&l).await;
                        }
                        break Err(e);
                    }
                },
                Ok(None) => break Err(ProviderError::Interrupted(String::new())),
                Err(e) => break Err(e),
            },
        }
    };
    match outcome {
        Ok(()) => {
            session.finish(END_GRACE).await;
            Ok(client.response().text)
        }
        Err(ProviderError::Cancelled) => {
            if let Some(line) = client.cancel() {
                let _ = session.send(&line).await;
            }
            session.finish(CANCEL_GRACE).await;
            Err(ProviderError::Cancelled)
        }
        Err(ProviderError::Interrupted(m)) if m.is_empty() => {
            let (code, stderr) = session.finish(Duration::from_secs(2)).await;
            Err(super::stream::exit_error(CliKind::Agy, code, &stderr))
        }
        Err(e) => {
            session.close().await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "11111111-2222-4333-8444-555555555555";

    fn setup(resume: Option<&str>, model: Option<&str>) -> Setup {
        Setup {
            cwd: "/work".into(),
            mcp: Some(McpAccess {
                url: "http://127.0.0.1:1/mcp".into(),
                token: "token-of-the-test".into(),
            }),
            resume: resume.map(String::from),
            model: model.map(String::from),
            text: "hello".into(),
        }
    }

    fn sent(line: &str) -> Value {
        serde_json::from_str(line).unwrap()
    }

    fn answer(id: u64, result: Value) -> String {
        json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
    }

    fn update(update: Value) -> String {
        json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {"sessionId": SESSION, "update": update},
        })
        .to_string()
    }

    fn commands(names: &[&str]) -> String {
        let list: Vec<Value> = names
            .iter()
            .map(|n| json!({"name": n, "description": "..."}))
            .collect();
        update(json!({"sessionUpdate": "available_commands_update", "availableCommands": list}))
    }

    fn permission(id: &str, name: &str) -> String {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/request_permission",
            "params": {
                "sessionId": SESSION,
                "toolCall": {"toolCallId": "call_1", "name": name, "status": "pending"},
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
                ],
            },
        })
        .to_string()
    }

    /// A client whose session is open and verified, its prompt sent.
    fn prompting(model: Option<&str>) -> Client {
        let mut c = Client::new(setup(None, model));
        c.open();
        c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        c.line(&answer(2, json!({"sessionId": SESSION}))).unwrap();
        let r = c.line(&commands(&RESTRICTED_COMMANDS)).unwrap();
        if model.is_some() {
            assert_eq!(sent(&r.send[0])["method"], "session/set_model");
            c.line(&answer(3, json!({}))).unwrap();
        }
        assert_eq!(c.state, State::Prompting);
        c
    }

    #[test]
    fn the_agent_file_restricts_the_session_and_carries_the_prompt() {
        let f = agent_file("You are the assistant.\r\nSecond line.\n");
        assert!(f.starts_with("---\nname: clone-studio-brain\n"));
        for line in [
            "excludeDefaultComponents: true",
            "inheritMcp: false",
            "inheritCustomizations: false",
            "tools: []",
            "mcpServers:\n  - name: clone-studio\n---\n",
        ] {
            assert!(f.contains(line), "{line}");
        }
        assert!(f.ends_with("---\n\nYou are the assistant.\nSecond line.\n"));
        assert!(!f.contains('\r'));
        // No address and no token in it: the server is given with the session.
        assert!(!f.contains("http"));
    }

    #[test]
    fn the_command_line_names_our_agent_and_lifts_nothing() {
        let a: Vec<String> = args(Path::new("run/agy-acp.log"))
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(a[..3], ["acp", "--agent", AGENT_NAME]);
        for forbidden in command::FORBIDDEN {
            assert!(!a.iter().any(|x| x.contains(forbidden)), "{forbidden}");
        }
        assert!(!a.iter().any(|x| x == "--login" || x == "--sandbox"));
    }

    #[test]
    fn our_tools_are_told_from_the_program_s() {
        assert!(tool_is_ours("mcp_clone-studio_speak"));
        assert!(!tool_is_ours("mcp_clone-studio_no_such_tool"));
        assert!(!tool_is_ours("mcp_other_speak"));
        assert!(!tool_is_ours("mcp_clone-studio-2_speak"));
        for name in ["run_command", "read_file", "write_file", "search_web", ""] {
            assert!(!tool_is_ours(name), "{name}");
        }
        assert_eq!(tool_name("speak"), "mcp_clone-studio_speak");
    }

    #[test]
    fn the_program_s_one_mcp_tool_is_ours_only_for_our_server_and_tools() {
        let call = |server: &str, tool: &str| {
            json!({
                "name": "call_mcp_tool",
                "kind": "execute",
                "rawInput": {"ServerName": server, "ToolName": tool, "Arguments": {}},
            })
        };
        assert!(call_is_ours(&call("clone-studio", "list_voices")));
        assert!(!call_is_ours(&call("other-server", "list_voices")));
        assert!(!call_is_ours(&call("clone-studio", "no_such_tool")));
        assert!(!call_is_ours(&call("", "")));
        // Without its arguments nothing says whose tool it is.
        assert!(!call_is_ours(&json!({"name": "call_mcp_tool"})));
        assert!(call_is_ours(&json!({"name": "mcp_clone-studio_speak"})));
        assert!(!call_is_ours(&json!({"name": "run_command",
            "rawInput": {"ServerName": "clone-studio", "ToolName": "speak"}})));
        // Allowed when asked, refused for another server.
        let ask = |server: &str| {
            let mut p: Value = serde_json::from_str(&permission("3", "call_mcp_tool")).unwrap();
            p["params"]["toolCall"]["rawInput"] =
                json!({"ServerName": server, "ToolName": "speak", "Arguments": {}});
            p.to_string()
        };
        let mut c = prompting(None);
        let r = c.line(&ask("clone-studio")).unwrap();
        assert_eq!(sent(&r.send[0])["result"]["outcome"]["optionId"], "allow");
        let mut c = prompting(None);
        assert_eq!(
            c.line(&ask("other-server")).unwrap_err().kind(),
            "cli-unsafe"
        );
    }

    #[test]
    fn a_turn_opens_a_session_checks_it_and_streams_the_text() {
        let mut c = Client::new(setup(None, Some("gemini-4-neon-low")));
        let init = sent(&c.open());
        assert_eq!(init["method"], "initialize");
        assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
        assert_eq!(
            init["params"]["clientCapabilities"]["fs"]["writeTextFile"],
            false
        );
        let r = c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        let new = sent(&r.send[0]);
        assert_eq!(new["method"], "session/new");
        assert_eq!(new["params"]["cwd"], "/work");
        let server = &new["params"]["mcpServers"][0];
        assert_eq!(server["name"], "clone-studio");
        assert_eq!(server["type"], "http");
        assert_eq!(server["headers"][0]["value"], "Bearer token-of-the-test");
        // The session is open: nothing is sent until it is verified.
        let r = c.line(&answer(2, json!({"sessionId": SESSION}))).unwrap();
        assert!(r.send.is_empty());
        assert_eq!(r.events, [DelegatedEvent::Session(SESSION.into())]);
        assert!(c.verifying());
        let r = c.line(&commands(&["plan", "learn"])).unwrap();
        let model = sent(&r.send[0]);
        assert_eq!(model["method"], "session/set_model");
        assert_eq!(model["params"]["modelId"], "gemini-4-neon-low");
        let r = c.line(&answer(3, json!({}))).unwrap();
        let prompt = sent(&r.send[0]);
        assert_eq!(prompt["method"], "session/prompt");
        assert_eq!(prompt["params"]["sessionId"], SESSION);
        assert_eq!(prompt["params"]["prompt"][0]["text"], "hello");
        for part in ["Good ", "morning."] {
            let r = c
                .line(&update(json!({
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": part},
                })))
                .unwrap();
            assert_eq!(r.events, [DelegatedEvent::Text(part.into())]);
        }
        // Thoughts and other updates are not text.
        let r = c
            .line(&update(json!({
                "sessionUpdate": "agent_thought_chunk",
                "content": {"type": "text", "text": "hm"},
            })))
            .unwrap();
        assert_eq!(r, Reaction::default());
        c.line(&answer(
            4,
            json!({"stopReason": "end_turn", "usage": {
                "inputTokens": 100, "outputTokens": 7, "cachedReadTokens": 40}}),
        ))
        .unwrap();
        assert!(c.done());
        let resp = c.response();
        assert_eq!(resp.text, "Good morning.");
        assert_eq!(resp.session.as_deref(), Some(SESSION));
        assert_eq!(
            resp.usage,
            Some(Usage {
                input_tokens: 140,
                output_tokens: 7,
                cached_input_tokens: Some(40),
            })
        );
    }

    #[test]
    fn our_tool_is_allowed_once() {
        let mut c = prompting(None);
        c.line(&update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "call_1",
            "name": "mcp_clone-studio_speak",
            "status": "in_progress",
        })))
        .unwrap();
        let r = c.line(&permission("7", "mcp_clone-studio_speak")).unwrap();
        let a = sent(&r.send[0]);
        assert_eq!(a["id"], "7");
        assert_eq!(a["result"]["outcome"]["outcome"], "selected");
        assert_eq!(a["result"]["outcome"]["optionId"], "allow");
    }

    #[test]
    fn a_permission_for_a_tool_of_the_program_ends_the_run() {
        for name in ["run_command", "write_file", "read_file", "mcp_other_x", ""] {
            let mut c = prompting(None);
            let e = c.line(&permission("1", name)).unwrap_err();
            assert_eq!(e.kind(), "cli-unsafe", "{name}");
            // Refused in so many words, and told to stop.
            let parting = c.parting();
            let refusal = sent(&parting[0]);
            assert_eq!(refusal["id"], "1");
            assert_eq!(refusal["result"]["outcome"]["optionId"], "deny");
            assert_eq!(sent(&parting[1])["method"], "session/cancel");
        }
        // Ours, but outside a prompt or for another session: refused too.
        let mut c = Client::new(setup(None, None));
        c.open();
        assert!(c.line(&permission("1", "mcp_clone-studio_speak")).is_err());
        let mut c = prompting(None);
        let other = permission("1", "mcp_clone-studio_speak").replace(SESSION, "another");
        assert!(c.line(&other).is_err());
    }

    #[test]
    fn a_tool_of_the_program_that_starts_ends_the_run() {
        for name in ["search_web", "read_file", "invoke_subagent", "schedule"] {
            let mut c = prompting(None);
            let e = c
                .line(&update(json!({
                    "sessionUpdate": "tool_call",
                    "toolCallId": "call_1",
                    "name": name,
                    "status": "in_progress",
                })))
                .unwrap_err();
            assert_eq!(e.kind(), "cli-unsafe", "{name}");
        }
        // The three the restricted agent keeps do not.
        let mut c = prompting(None);
        for name in INERT_TOOLS {
            c.line(&update(json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "call_1",
                "name": name,
                "status": "completed",
            })))
            .unwrap();
        }
    }

    #[test]
    fn no_tools_session_sends_no_mcp_servers_and_refuses_all_tools() {
        let mut s = setup(None, None);
        s.mcp = None;
        let mut c = Client::new(s);
        let _ = c.open();
        let r = c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        let open_req = sent(&r.send[0]);
        assert_eq!(open_req["method"], "session/new");
        assert_eq!(open_req["params"]["mcpServers"], json!([]));
        let _ = c.line(&answer(2, json!({"sessionId": SESSION}))).unwrap();
        let _ = c
            .line(&update(json!({
                "sessionUpdate": "available_commands_update",
                "availableCommands": [{"name": "plan"}, {"name": "learn"}, {"name": "usage"}],
            })))
            .unwrap();
        // Even Clone Studio's own MCP tool is refused when mcp is None.
        let e = c
            .line(&update(json!({
                "sessionUpdate": "tool_call",
                "toolCallId": "call_1",
                "name": tool_name("list_voices"),
                "status": "in_progress",
            })))
            .unwrap_err();
        assert_eq!(e.kind(), "cli-unsafe");
        // And agent_file_no_tools sets mcpServers: [] and tools: [].
        let af = agent_file_no_tools("Draft only.");
        assert!(af.contains("tools: []"));
        assert!(af.contains("mcpServers: []"));
    }

    #[test]
    fn the_default_agent_s_session_is_refused_before_the_prompt() {
        let mut c = Client::new(setup(None, None));
        c.open();
        c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        c.line(&answer(2, json!({"sessionId": SESSION}))).unwrap();
        let e = c
            .line(&commands(&["goal", "compact", "schedule", "plan"]))
            .unwrap_err();
        assert_eq!(e.kind(), "cli-unsafe");
        // Announced before the session's answer: remembered.
        let mut c = Client::new(setup(None, None));
        c.open();
        c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        c.line(&commands(&[])).unwrap();
        let r = c.line(&answer(2, json!({"sessionId": SESSION}))).unwrap();
        assert_eq!(sent(&r.send[0])["method"], "session/prompt");
    }

    #[test]
    fn a_session_is_resumed_and_a_lost_one_replaced() {
        let mut c = Client::new(setup(Some(SESSION), None));
        c.open();
        let r = c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        let resume = sent(&r.send[0]);
        assert_eq!(resume["method"], "session/resume");
        assert_eq!(resume["params"]["sessionId"], SESSION);
        assert_eq!(resume["params"]["mcpServers"][0]["name"], "clone-studio");
        let gone = json!({"jsonrpc": "2.0", "id": 2,
            "error": {"code": -32603, "message": "Failed to read session"}})
        .to_string();
        let r = c.line(&gone).unwrap();
        assert_eq!(sent(&r.send[0])["method"], "session/new");
        // A new session that fails too is the turn's error.
        let again = gone.replace("\"id\":2", "\"id\":3");
        assert!(c.line(&again).is_err());
    }

    #[test]
    fn errors_are_typed() {
        // Signed out, at the session's opening.
        let mut c = Client::new(setup(None, None));
        c.open();
        c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        let e = c
            .line(
                &json!({"jsonrpc": "2.0", "id": 2,
                    "error": {"code": -32000, "message": "Authentication required"}})
                .to_string(),
            )
            .unwrap_err();
        assert_eq!(e.kind(), "cli-not-logged-in");
        // A resumed session that is signed out is not replaced.
        let mut c = Client::new(setup(Some(SESSION), None));
        c.open();
        c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        let e = c
            .line(
                &json!({"jsonrpc": "2.0", "id": 2,
                    "error": {"code": -32000, "message": "Authentication required"}})
                .to_string(),
            )
            .unwrap_err();
        assert_eq!(e.kind(), "cli-not-logged-in");
        // An unknown model.
        let mut c = Client::new(setup(None, Some("nope")));
        c.open();
        c.line(&answer(1, json!({"protocolVersion": 1}))).unwrap();
        c.line(&answer(2, json!({"sessionId": SESSION}))).unwrap();
        c.line(&commands(&[])).unwrap();
        let e = c
            .line(
                &json!({"jsonrpc": "2.0", "id": 3,
                    "error": {"code": -32602, "message": "Unknown model ID: nope"}})
                .to_string(),
            )
            .unwrap_err();
        assert_eq!(e.kind(), "model-not-found");
        // Another protocol version.
        let mut c = Client::new(setup(None, None));
        c.open();
        assert!(c.line(&answer(1, json!({"protocolVersion": 2}))).is_err());
        // A turn the program could not run: its reason, not an answer.
        let mut c = prompting(None);
        c.line(&update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "\n\u{26a0} quota exceeded for this model\n"},
        })))
        .unwrap();
        let e = c
            .line(&answer(3, json!({"stopReason": "end_turn"})))
            .unwrap_err();
        assert_eq!(e.kind(), "quota-exceeded");
        // Cancelled by the program's own account.
        let mut c = prompting(None);
        let e = c
            .line(&answer(3, json!({"stopReason": "cancelled"})))
            .unwrap_err();
        assert_eq!(e.kind(), "cancelled");
    }

    #[test]
    fn stray_lines_and_other_requests_do_not_end_the_turn() {
        let mut c = prompting(None);
        for line in [
            "not json",
            "[1, 2]",
            "{}",
            "{\"jsonrpc\":\"2.0\",\"id\":99,\"result\":{}}",
            "{\"jsonrpc\":\"2.0\",\"method\":\"other/notice\",\"params\":{}}",
        ] {
            assert_eq!(c.line(line).unwrap(), Reaction::default(), "{line}");
        }
        // Updates of another session are not this turn's.
        let other = update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "x"},
        }))
        .replace(SESSION, "another");
        assert_eq!(c.line(&other).unwrap(), Reaction::default());
        // A request for the client's files or terminal: not offered.
        let r = c
            .line(
                &json!({"jsonrpc": "2.0", "id": 5, "method": "fs/read_text_file",
                    "params": {"sessionId": SESSION, "path": "/x"}})
                .to_string(),
            )
            .unwrap();
        assert_eq!(sent(&r.send[0])["error"]["code"], -32601);
        assert_eq!(c.state, State::Prompting);
    }

    #[test]
    fn cancelling_tells_the_session_while_a_prompt_runs() {
        let mut c = Client::new(setup(None, None));
        c.open();
        assert_eq!(c.cancel(), None);
        let c = prompting(None);
        let line = sent(&c.cancel().unwrap());
        assert_eq!(line["method"], "session/cancel");
        assert_eq!(line["params"]["sessionId"], SESSION);
        assert!(line.get("id").is_none());
    }
}
