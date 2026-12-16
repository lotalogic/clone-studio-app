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

//! The command line, environment and private files of one CLI run. Pure
//! functions, so every safety rule below is tested on what is built.
//!
//! Verified against the installed versions (Claude Code 2.1.330, Codex
//! 0.163.0, 2026-11-20) by pointing each CLI at a local fake API that
//! recorded the request (the exact tools and instructions it would send)
//! and scripted tool calls to built-in tools (refused: "No such tool
//! available" / "unsupported call", no file written), with a control run
//! showing the same call does run without these flags.
//!
//! **Claude Code** (`claude -p`):
//! - `--tools ""`: no built-in tool at all (Bash, Read, Write, Edit,
//!   WebFetch, WebSearch, Agent...); the request carries only our 8 tools.
//! - `--restricted`: also drops command-running tools and ignores user,
//!   project and local settings files (managed policy still applies).
//! - `--strict-mcp-config --mcp-config <file>`: only our server, none of the
//!   user's. The file names the token as `${CLONE_STUDIO_MCP_TOKEN}`, which
//!   the CLI expands from its environment: no secret on disk or in `ps`.
//! - `--allowedTools mcp__clone-studio__<each tool>` with `--permission-mode
//!   dontAsk --permission-prompts none`: anything not allowed is denied, no
//!   prompt; never `bypassPermissions` or `--dangerously-skip-permissions`.
//! - `--setting-sources ""`: no user/project/local settings (hooks,
//!   permissions, plugins enabled there); `--disable-slash-commands`: no
//!   skills or commands. Not preventable: Claude Code's four built-in
//!   plugins load (their skills are disabled by the flag above), and
//!   organisation-managed settings apply.
//! - `--system-prompt-file`: our prompt replaces Claude Code's (the CLI
//!   still prefixes one line saying it is a Claude agent);
//!   `--system-prompt-snapshot off` re-reads it on every request, so a voice
//!   added mid-conversation is known.
//! - Working directory: an empty folder of the app's: no CLAUDE.md or
//!   AGENTS.md to load, and the auto-memory folder Claude Code keeps for
//!   it stays empty (it has no tool to write there).
//!
//! **Web** (setting `assistant.web`, on by default): Claude Code gets its
//! own `WebSearch` and `WebFetch`, and only them: `--tools
//! "WebSearch,WebFetch"` (the built-ins `--restricted` and `--tools ""`
//! otherwise remove) and the two names added to `--allowedTools`, so
//! `dontAsk` lets them run without a prompt. Verified on 2026-11-21 against
//! Claude Code 2.1.330 with a local fake Messages API recording the request:
//! the built-in tools sent were exactly those two (see AGENTS.md). Codex
//! gets `web_search="live"` (its documented modes: `disabled`, `cached`,
//! `indexed`, `live`) instead of `"disabled"`; its other tools stay off.
//! The stream watchers allow these and nothing more ([`super::stream`]).
//!
//! **Codex** (`codex exec --json`):
//! - `-c sandbox_mode="read-only"`, `-c approval_policy="never"`: the most
//!   restrictive sandbox (no writes, no network for commands) and no
//!   approval prompt; never `--dangerously-bypass-approvals-and-sandbox`,
//!   `--approve-for-me` or `workspace-write`.
//! - `--disable` of every tool feature: shell (`shell_tool`,
//!   `unified_exec`), sub-agents, plugins, apps, browser, computer use,
//!   image tools, goals, memories, hooks...; `web_search="disabled"`.
//! - A model catalog of our own (`model_catalog_json`, the CLI's catalog
//!   with, for every model: no `apply_patch` tool, no multi-agent tools,
//!   direct tool calls instead of the JavaScript "code mode", and our system
//!   prompt as the base instructions). What remains besides our tools:
//!   `request_user_input` (Codex answers it itself as not supported in
//!   `exec`) and the three MCP resource readers, still offered by 0.172.0
//!   with no feature or catalog switch to remove them; they reach only
//!   our server (no resources), so the watcher lets them pass as inert
//!   (`stream::CODEX_INERT_TOOLS`).
//! - `--ignore-user-config` (no `config.toml`: no user MCP servers,
//!   profiles, trust or model choices; sign-in still works),
//!   `--ignore-rules`, `project_doc_max_bytes=0` (no AGENTS.md),
//!   `skills.include_instructions=false` and the `include_*_instructions`
//!   switches (no skills list, environment or permissions blurbs).
//! - `mcp_servers.clone-studio` with `bearer_token_env_var` (the token
//!   stays in the environment), `enabled_tools` = our 8, `required=true`
//!   (no run without them).
//!
//! **opencode** (`opencode run --format json`; verified against 2.5.1 on
//! 2026-12-11 with a local MCP server and planted `AGENTS.md`,
//! `opencode.json` and `.opencode/` files in its working directory):
//! - `--standalone`: a private server of its own for the run, never the
//!   user's background service (which runs with the user's configuration).
//! - A configuration of the app's, in a folder of the run
//!   (`OPENCODE_CONFIG_DIR`, `OPENCODE_CONFIG`; [`opencode_config`]): one
//!   permission rule denying everything, its built-in agents (`build`,
//!   `plan`, `general`, `explore`) disabled, our agent the default, our
//!   MCP server alone (remote, the token as `{env:CLONE_STUDIO_MCP_TOKEN}`,
//!   which it expands from its environment), no snapshots, no update.
//! - Our agent ([`opencode_agent`], `agents/brain.md` in that folder):
//!   everything denied but our server's tools (`clone-studio_<tool>`), our
//!   system prompt as its body.
//! - `OPENCODE_DISABLE_PROJECT_CONFIG`: the working directory's
//!   `opencode.json`, `.opencode/` and rules are not read;
//!   `OPENCODE_DISABLE_CLAUDE_CODE`: nor Claude Code's files;
//!   `OPENCODE_DISABLE_AUTOUPDATE`, `OPENCODE_DISABLE_MODELS_FETCH`: no
//!   update and no model list download during a turn.
//! - `--archived`: its session stays out of the user's session lists; the
//!   app deletes it when its conversation ends (`opencode session delete`).
//! - Not `plugins: ["-*"]`: in 2.5.1 it removes the agents too.
//!
//! All: the prompt is written to stdin, never the command line; the
//! environment is rebuilt from an allow-list ([`environment`]); model ids
//! and session ids are checked so they cannot be read as options.

use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{CliKind, MCP_SERVER_NAME, TOKEN_ENV};
use crate::provider::ProviderError;

/// Effort levels each CLI accepts, from `claude --help` ("low, medium,
/// high, xhigh, max") and Codex's model catalog (whose `ultra` level is
/// left out: it delegates to sub-agents).
pub const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
pub const CODEX_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Antigravity CLI names the effort in the model's id (`agy models`:
/// `gemini-4-neon-low`); the levels it may be asked for are those the app
/// folds out of its list (`models::fold_levels`).
pub const AGY_EFFORTS: [&str; 6] = cs_server::brains::EFFORT_LEVELS;

/// Codex features that bring tools. All verified to exist in 0.163.0
/// (`codex features list`).
pub const CODEX_DISABLED_FEATURES: [&str; 18] = [
    "shell_tool",
    "unified_exec",
    "multi_agent",
    "multi_agent_v2",
    "apps",
    "plugins",
    "goals",
    "sleep_tool",
    "view_image",
    "image_generation",
    "browser_use",
    "computer_use",
    "tool_suggest",
    "skill_search",
    "in_app_browser",
    "code_mode_host",
    "memories",
    "hooks",
];

/// Claude Code's built-in tools given when the web is on, and nothing else.
pub const CLAUDE_WEB_TOOLS: [&str; 2] = ["WebSearch", "WebFetch"];
/// Codex's `web_search` mode when the web is on (live results, not only
/// OpenAI's cached index: the user asks for current answers).
pub const CODEX_WEB_SEARCH_ON: &str = "live";

/// Arguments that must never be built, whatever the settings: they lift
/// the restrictions above. Checked by tests on every command line.
pub const FORBIDDEN: [&str; 12] = [
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
    "bypassPermissions",
    "acceptEdits",
    "--dangerously-bypass-approvals-and-sandbox",
    "--dangerously-bypass-hook-trust",
    "--approve-for-me",
    "--full-auto",
    "--yolo",
    "danger-full-access",
    "workspace-write",
    "--search",
];

/// The private files of a run, in the app's own folder (mode 0600).
#[derive(Debug, Clone, PartialEq)]
pub struct RunFiles {
    /// Claude: the system prompt.
    pub system_prompt: PathBuf,
    /// Claude: the MCP configuration (no secret in it).
    pub mcp_config: PathBuf,
    /// Codex: the patched model catalog (holds the system prompt).
    pub codex_catalog: PathBuf,
    /// opencode: its configuration folder (`OPENCODE_CONFIG_DIR`), holding
    /// only the two files below.
    pub opencode_dir: PathBuf,
    /// opencode: `opencode.json` in that folder.
    pub opencode_config: PathBuf,
    /// opencode: our agent, `agents/<OPENCODE_AGENT>.md` in that folder
    /// (holds the system prompt).
    pub opencode_agent: PathBuf,
}

impl RunFiles {
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            system_prompt: dir.join("system-prompt.txt"),
            mcp_config: dir.join("claude-mcp.json"),
            codex_catalog: dir.join("codex-models.json"),
            opencode_dir: dir.join("opencode"),
            opencode_config: dir.join("opencode").join("opencode.json"),
            opencode_agent: dir
                .join("opencode")
                .join("agents")
                .join(format!("{OPENCODE_AGENT}.md")),
        }
    }

    pub fn all(&self) -> [&Path; 5] {
        [
            &self.system_prompt,
            &self.mcp_config,
            &self.codex_catalog,
            &self.opencode_config,
            &self.opencode_agent,
        ]
    }
}

/// What one turn's command needs.
#[derive(Debug, Clone)]
pub struct TurnArgs<'a> {
    pub kind: CliKind,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    /// The CLI's session to continue (Claude session id, Codex thread id).
    pub resume: Option<&'a str>,
    pub mcp_url: &'a str,
    pub files: &'a RunFiles,
    /// The CLI's own web tools are allowed (and only those).
    pub web: bool,
    /// Images given with the words (a paste): Claude reads the turn as
    /// stream-json (an image content block), Codex gets `-i <file>`.
    pub images: &'a [crate::message::ImagePart],
}

/// A model id or alias the CLI may receive: no leading dash (it would be
/// read as an option), no spaces or quotes.
pub fn check_model(m: &str) -> Result<(), ProviderError> {
    let ok = !m.is_empty()
        && m.len() <= 100
        && m.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-[]/".contains(c));
    if ok {
        Ok(())
    } else {
        Err(ProviderError::NotConfigured(format!(
            "The model {m:?} is not a valid model name."
        )))
    }
}

/// A session id from the CLI's own output (a UUID for Claude and Codex,
/// `ses_<letters and digits>` for opencode), before it goes back on a
/// command line.
pub fn check_session(id: &str) -> Result<(), ProviderError> {
    let ok = (8..=64).contains(&id.len())
        && (id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
            || id
                .strip_prefix("ses_")
                .is_some_and(|r| r.chars().all(|c| c.is_ascii_alphanumeric())))
        && !id.starts_with('-');
    if ok {
        Ok(())
    } else {
        Err(ProviderError::Protocol(format!(
            "unexpected session id {id:?}"
        )))
    }
}

fn check_effort(kind: CliKind, e: &str) -> Result<(), ProviderError> {
    let allowed: &[&str] = match kind {
        CliKind::Claude => &CLAUDE_EFFORTS,
        CliKind::Codex => &CODEX_EFFORTS,
        CliKind::Agy => &AGY_EFFORTS,
        // Its levels are model variants (`provider/model#high`), not offered.
        CliKind::Opencode => &[],
    };
    if allowed.contains(&e) {
        Ok(())
    } else {
        Err(ProviderError::UnsupportedEffort {
            effort: e.into(),
            model: String::new(),
            detail: format!("{} accepts: {}", kind.name(), allowed.join(", ")),
        })
    }
}

/// A TOML basic string.
fn toml_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The tool names Claude Code gives our tools.
pub fn claude_tool_names() -> Vec<String> {
    cs_server::TOOL_NAMES
        .iter()
        .map(|t| format!("mcp__{MCP_SERVER_NAME}__{t}"))
        .collect()
}

/// The `--mcp-config` file for Claude Code: our server over HTTP, the
/// token as a variable the CLI expands from its environment.
pub fn claude_mcp_config(url: &str) -> String {
    serde_json::json!({
        "mcpServers": {
            MCP_SERVER_NAME: {
                "type": "http",
                "url": url,
                "headers": {"Authorization": format!("Bearer ${{{TOKEN_ENV}}}")},
            }
        }
    })
    .to_string()
}

/// opencode's agent the app writes and runs (`--agent`).
pub const OPENCODE_AGENT: &str = "clone-studio";

/// opencode's built-in agents, disabled in the app's configuration (2.5.1,
/// `opencode agent list`).
pub const OPENCODE_BUILTIN_AGENTS: [&str; 4] = ["build", "plan", "general", "explore"];

/// The `opencode.json` of a run: every permission denied, its own agents
/// off, ours the default, our MCP server alone with the token read from
/// the environment. No secret in it.
pub fn opencode_config(url: &str) -> String {
    let agents: serde_json::Map<String, Value> = OPENCODE_BUILTIN_AGENTS
        .iter()
        .map(|a| (a.to_string(), serde_json::json!({"disabled": true})))
        .collect();
    serde_json::json!({
        "update": "disable",
        "snapshots": false,
        "permissions": [{"action": "*", "resource": "*", "effect": "deny"}],
        "agents": agents,
        "default_agent": OPENCODE_AGENT,
        "mcp": {"servers": {MCP_SERVER_NAME: {
            "type": "remote",
            "url": url,
            "headers": {"Authorization": format!("Bearer {{env:{TOKEN_ENV}}}")},
        }}},
    })
    .to_string()
}

/// The prefix opencode gives our server's tools (`clone-studio_speak`).
pub fn opencode_tool_prefix() -> String {
    format!("{MCP_SERVER_NAME}_")
}

/// Our agent's file: everything denied, then our server's tools allowed
/// (the last matching rule wins), the system prompt as its body.
pub fn opencode_agent(system: &str) -> String {
    format!(
        "---\ndescription: Clone Studio's assistant\nmode: primary\npermissions:\n  - action: \"*\"\n    resource: \"*\"\n    effect: deny\n  - action: \"{}*\"\n    resource: \"*\"\n    effect: allow\n---\n{system}\n",
        opencode_tool_prefix()
    )
}

fn opencode_args(t: &TurnArgs<'_>) -> Result<Vec<OsString>, ProviderError> {
    let mut a: Vec<OsString> = [
        "run",
        "--standalone",
        "--archived",
        "--format",
        "json",
        "--agent",
        OPENCODE_AGENT,
    ]
    .iter()
    .map(OsString::from)
    .collect();
    let model = t
        .model
        .ok_or_else(|| ProviderError::NotConfigured("Choose a model for opencode (CLI).".into()))?;
    check_model(model)?;
    a.push("-m".into());
    a.push(model.into());
    if let Some(s) = t.resume {
        check_session(s)?;
        a.push("--session".into());
        a.push(s.into());
    }
    // The prompt comes from stdin (read to its end when it is not a
    // terminal); nothing positional.
    Ok(a)
}

fn claude_args(t: &TurnArgs<'_>) -> Result<Vec<OsString>, ProviderError> {
    let builtins = if t.web {
        CLAUDE_WEB_TOOLS.join(",")
    } else {
        String::new()
    };
    let mut a: Vec<OsString> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    if !t.images.is_empty() {
        // The words and the images come as one stream-json user message on
        // stdin ([`claude_stream_input`]); without images, plain text as
        // before.
        a.push("--input-format".into());
        a.push("stream-json".into());
    }
    a.extend(
        [
            "--tools",
            &builtins,
            "--restricted",
            "--strict-mcp-config",
            "--mcp-config",
        ]
        .iter()
        .map(OsString::from),
    );
    a.push(t.files.mcp_config.clone().into());
    a.push("--allowedTools".into());
    let mut allowed = claude_tool_names();
    if t.web {
        allowed.extend(CLAUDE_WEB_TOOLS.iter().map(|t| t.to_string()));
    }
    a.push(allowed.join(",").into());
    for s in [
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        "--system-prompt-snapshot",
        "off",
        "--system-prompt-file",
    ] {
        a.push(s.into());
    }
    a.push(t.files.system_prompt.clone().into());
    if let Some(m) = t.model {
        check_model(m)?;
        a.push("--model".into());
        a.push(m.into());
    }
    if let Some(e) = t.effort {
        check_effort(t.kind, e)?;
        a.push("--effort".into());
        a.push(e.into());
    }
    if let Some(s) = t.resume {
        check_session(s)?;
        a.push("--resume".into());
        a.push(s.into());
    }
    Ok(a)
}

pub(super) fn codex_args(
    t: &TurnArgs<'_>,
    developer: bool,
) -> Result<Vec<OsString>, ProviderError> {
    let mut a: Vec<OsString> = vec!["exec".into()];
    if t.resume.is_some() {
        a.push("resume".into());
    }
    for s in [
        "--json",
        "--skip-git-repo-check",
        "--ignore-user-config",
        "--ignore-rules",
    ] {
        a.push(s.into());
    }
    let mut config = vec![
        r#"approval_policy="never""#.to_string(),
        format!(
            "web_search={}",
            toml_str(if t.web {
                CODEX_WEB_SEARCH_ON
            } else {
                "disabled"
            })
        ),
        format!(
            "model_catalog_json={}",
            toml_str(&t.files.codex_catalog.to_string_lossy())
        ),
        "include_permissions_instructions=false".into(),
        "include_environment_context=false".into(),
        "include_collaboration_mode_instructions=false".into(),
        "include_apps_instructions=false".into(),
        "skills.include_instructions=false".into(),
        "project_doc_max_bytes=0".into(),
    ];
    if developer {
        config.extend([
            r#"sandbox_mode="workspace-write""#.into(),
            "sandbox_workspace_write.network_access=false".into(),
            "sandbox_workspace_write.exclude_tmpdir_env_var=true".into(),
            "sandbox_workspace_write.exclude_slash_tmp=true".into(),
        ]);
    } else {
        let srv = format!("mcp_servers.{MCP_SERVER_NAME}");
        let tools: Vec<_> = cs_server::TOOL_NAMES.iter().map(|t| toml_str(t)).collect();
        config.extend([
            r#"sandbox_mode="read-only""#.into(),
            format!("{srv}.url={}", toml_str(t.mcp_url)),
            format!("{srv}.bearer_token_env_var={}", toml_str(TOKEN_ENV)),
            format!("{srv}.required=true"),
            format!("{srv}.tool_timeout_sec={}", MCP_TOOL_TIMEOUT_MS / 1000),
            format!("{srv}.enabled_tools=[{}]", tools.join(",")),
        ]);
        // Codex 0.172.0 asks for an approval (its `auto` mode) before an
        // MCP call annotated destructive or open-world, which `codex exec`
        // with `approval_policy="never"` turns into a refusal ("MCP tool
        // call requires approval, but approval policy is never"). Our
        // server's tools are all guarded by our own code: requests the user
        // confirms on a trusted card, the web setting and the public
        // destination checked again when a page call arrives, the turn
        // required. So this server alone is pre-approved (values `auto`,
        // `prompt`, `writes`, `approve`, checked against 0.172.0's config
        // parser); never the global policy.
        config.push(format!(r#"{srv}.default_tools_approval_mode="approve""#));
    }
    if let Some(e) = t.effort {
        check_effort(t.kind, e)?;
        config.push(format!("model_reasoning_effort={}", toml_str(e)));
    }
    for c in config {
        a.push("-c".into());
        a.push(c.into());
    }
    for f in CODEX_DISABLED_FEATURES {
        if developer && matches!(f, "shell_tool" | "unified_exec") {
            continue;
        }
        a.push("--disable".into());
        a.push(f.into());
    }
    let model = t
        .model
        .ok_or_else(|| ProviderError::NotConfigured("Choose a model for Codex (CLI).".into()))?;
    check_model(model)?;
    for i in t.images {
        // Our own files under the app's data folder: absolute, so never
        // read as an option.
        if !i.path.is_absolute() {
            return Err(ProviderError::Local(
                "An image path is not absolute.".into(),
            ));
        }
        a.push("-i".into());
        a.push(i.path.clone().into());
    }
    a.push("-m".into());
    a.push(model.into());
    if let Some(s) = t.resume {
        check_session(s)?;
        a.push(s.into());
    }
    // The prompt comes from stdin.
    a.push("-".into());
    Ok(a)
}

/// Claude Code's stdin for a turn with images (`--input-format
/// stream-json`): one user message whose content is the image blocks then
/// the words, as the Messages API takes them (verified on 2026-11-25 with
/// Claude Code 2.1.331 against a local fake Messages API: the request it
/// sent carried this image block unchanged, with no tool).
pub fn claude_stream_input(text: &str, images: &[crate::message::ImagePart]) -> String {
    let mut content: Vec<Value> = images
        .iter()
        .map(|i| {
            serde_json::json!({"type": "image", "source": {
                "type": "base64", "media_type": i.media_type, "data": i.base64()}})
        })
        .collect();
    content.push(serde_json::json!({"type": "text", "text": text}));
    let mut line = serde_json::json!({
        "type": "user",
        "message": {"role": "user", "content": content},
    })
    .to_string();
    line.push('\n');
    line
}

/// The arguments of one turn.
pub fn args(t: &TurnArgs<'_>) -> Result<Vec<OsString>, ProviderError> {
    match t.kind {
        CliKind::Claude => claude_args(t),
        CliKind::Codex => codex_args(t, false),
        CliKind::Opencode => opencode_args(t),
        // Not a turn per command line: `acp::args`.
        CliKind::Agy => Err(ProviderError::Local(
            "Antigravity CLI runs through its protocol server.".into(),
        )),
    }
}

/// Variables passed through from the app's environment when set: locale,
/// temp dir, proxies and certificates (corporate networks), and each CLI's
/// own config-home variable. Everything else is dropped, notably any
/// `ANTHROPIC_*` / `OPENAI_*` key (the run must use the subscription
/// login, not API credits) and the app's own variables.
const PASSED: [&str; 16] = [
    "USER",
    "LOGNAME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "NODE_EXTRA_CA_CERTS",
];

/// Windows also needs these for a program to run at all (`SystemRoot`:
/// Winsock and the crypto libraries load from it; `PATHEXT`, `ComSpec`) and
/// for Node and the vendors' code to find the user's folders (`APPDATA`,
/// `LOCALAPPDATA`, `TEMP`...). No secret in any of them.
const WINDOWS_PASSED: [&str; 28] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "CommonProgramW6432",
    "PUBLIC",
    "ALLUSERSPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "COMPUTERNAME",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "NUMBER_OF_PROCESSORS",
    // Where Claude Code finds Git Bash on Windows when the user set it.
    "CLAUDE_CODE_GIT_BASH_PATH",
];

/// The longest MCP call a CLI waits for: a user's answer on the stage.
pub const MCP_TOOL_TIMEOUT_MS: u64 = 30 * 60 * 1000;

/// The system folders of a run's PATH: `/usr/bin` and the like on Unix; on
/// Windows `System32`, the Windows folder, WMI's and PowerShell's (from
/// `SystemRoot`: Windows is not always on `C:`).
fn system_dirs(get: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    if cfg!(windows) {
        let root = PathBuf::from(get("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
        vec![
            root.join("System32"),
            root.clone(),
            root.join(r"System32\Wbem"),
            root.join(r"System32\WindowsPowerShell\v1.0"),
        ]
    } else {
        ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
            .map(PathBuf::from)
            .to_vec()
    }
}

/// The whole environment of a run: HOME (and on Windows USERPROFILE, which
/// Node reads for the home folder), a PATH with the program's own folder
/// first (an npm install needs its `node` next to it) and the system
/// folders, the allow-listed variables, `NO_COLOR`, and the MCP token when
/// given.
pub fn environment(
    kind: CliKind,
    program: &Path,
    home: &Path,
    get: &dyn Fn(&str) -> Option<OsString>,
    token: Option<&str>,
) -> Vec<(OsString, OsString)> {
    let mut path = Vec::new();
    if let Some(dir) = program.parent() {
        path.push(dir.to_path_buf());
    }
    path.extend(system_dirs(get));
    let mut env: Vec<(OsString, OsString)> = vec![
        ("HOME".into(), home.as_os_str().to_owned()),
        (
            "PATH".into(),
            std::env::join_paths(path).unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
        ("NO_COLOR".into(), "1".into()),
        ("TERM".into(), "dumb".into()),
    ];
    if cfg!(windows) {
        env.push(("USERPROFILE".into(), home.as_os_str().to_owned()));
    }
    if kind == CliKind::Claude {
        // `ui_ask` and `workflow_answer` wait for the user: the MCP call may
        // last minutes (the turn bounds it, see `delegated.rs`).
        env.push((
            "MCP_TOOL_TIMEOUT".into(),
            MCP_TOOL_TIMEOUT_MS.to_string().into(),
        ));
    }
    let own = match kind {
        CliKind::Claude => Some("CLAUDE_CONFIG_DIR"),
        CliKind::Codex => Some("CODEX_HOME"),
        // Its folder is under the home folder; no variable moves it.
        CliKind::Agy => None,
        // Its configuration is the run's ([`opencode_environment`]).
        CliKind::Opencode => None,
    };
    let windows: &[&str] = if cfg!(windows) { &WINDOWS_PASSED } else { &[] };
    for k in PASSED.iter().chain(windows).copied().chain(own) {
        if let Some(v) = get(k) {
            env.push((k.into(), v));
        }
    }
    if let Some(t) = token {
        env.push((TOKEN_ENV.into(), t.into()));
    }
    env.extend(test_api(kind, get));
    env
}

/// opencode's variables, added to [`environment`] or
/// [`plain_environment`]: its configuration folder (`dir`, the app's), the
/// configuration file in it when a turn has one, and the switches that keep
/// the working directory's files, Claude Code's, updates and the model list
/// download away.
pub fn opencode_environment(dir: &Path, config: Option<&Path>) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = vec![("OPENCODE_CONFIG_DIR".into(), dir.into())];
    if let Some(c) = config {
        env.push(("OPENCODE_CONFIG".into(), c.into()));
    }
    for k in [
        "OPENCODE_DISABLE_PROJECT_CONFIG",
        "OPENCODE_DISABLE_CLAUDE_CODE",
        "OPENCODE_DISABLE_AUTOUPDATE",
        "OPENCODE_DISABLE_MODELS_FETCH",
    ] {
        env.push((k.into(), "1".into()));
    }
    env
}

/// The environment of a vendor's program that is not one of the brains
/// (its sign-in, its signed-in state): the same rebuilt one as
/// [`environment`] without what belongs to a turn (no token, no
/// configuration-folder variable of a brain, no test API).
pub fn plain_environment(
    program: &Path,
    home: &Path,
    get: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<(OsString, OsString)> {
    let mut path = Vec::new();
    if let Some(dir) = program.parent() {
        path.push(dir.to_path_buf());
    }
    path.extend(system_dirs(get));
    let mut env: Vec<(OsString, OsString)> = vec![
        ("HOME".into(), home.as_os_str().to_owned()),
        (
            "PATH".into(),
            std::env::join_paths(path).unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ),
        ("NO_COLOR".into(), "1".into()),
        ("TERM".into(), "dumb".into()),
    ];
    if cfg!(windows) {
        env.push(("USERPROFILE".into(), home.as_os_str().to_owned()));
    }
    let windows: &[&str] = if cfg!(windows) { &WINDOWS_PASSED } else { &[] };
    for k in PASSED.iter().chain(windows).copied() {
        if let Some(v) = get(k) {
            env.push((k.into(), v));
        }
    }
    env
}

/// Debug builds only: `CLONE_STUDIO_CLI_TEST_API=http://127.0.0.1:<port>`
/// points the CLI at a local fake API (the app's self-tests,
/// `CLONE_STUDIO_SELFTEST=turn` and `=turn-codex`), so a real turn of the
/// real CLI runs without reaching the vendor or spending a subscription.
/// Only a loopback `http` address is taken. Release builds never read the
/// variable.
///
/// Claude Code: `ANTHROPIC_BASE_URL`, a dummy key and no telemetry. Codex:
/// its API base is a config value, so [`test_config`] adds a provider of
/// its own on the command line; here it gets the provider's dummy key and
/// proxies on a dead loopback port for everything but loopback, so any
/// request Codex would make elsewhere (update check, model list refresh,
/// telemetry) fails instead of leaving the machine.
#[cfg(debug_assertions)]
fn test_api(kind: CliKind, get: &dyn Fn(&str) -> Option<OsString>) -> Vec<(OsString, OsString)> {
    let Some(url) = test_api_url(get) else {
        return Vec::new();
    };
    let pairs: &[(&str, &str)] = match kind {
        CliKind::Claude => &[
            ("ANTHROPIC_API_KEY", "sk-ant-selftest-not-a-key"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ],
        CliKind::Codex => &[
            (CODEX_TEST_KEY_ENV, "sk-selftest-not-a-key"),
            ("HTTPS_PROXY", DEAD_PROXY),
            ("HTTP_PROXY", DEAD_PROXY),
            ("ALL_PROXY", DEAD_PROXY),
            ("https_proxy", DEAD_PROXY),
            ("http_proxy", DEAD_PROXY),
            ("NO_PROXY", "127.0.0.1,localhost"),
            ("no_proxy", "127.0.0.1,localhost"),
        ],
        // No fake API for them: the self-tests do not run them.
        CliKind::Agy | CliKind::Opencode => &[],
    };
    let mut env: Vec<(OsString, OsString)> = pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
    if kind == CliKind::Claude {
        env.push(("ANTHROPIC_BASE_URL".into(), url.into()));
    }
    env
}

#[cfg(not(debug_assertions))]
fn test_api(_: CliKind, _: &dyn Fn(&str) -> Option<OsString>) -> Vec<(OsString, OsString)> {
    Vec::new()
}

/// The provider key variable of Codex's test provider.
#[cfg(debug_assertions)]
const CODEX_TEST_KEY_ENV: &str = "CLONE_STUDIO_CODEX_TEST_KEY";
/// A loopback port nothing listens on (discard).
#[cfg(debug_assertions)]
const DEAD_PROXY: &str = "http://127.0.0.1:9";

/// The fake API's address, when a debug build was given a loopback one.
#[cfg(debug_assertions)]
fn test_api_url(get: &dyn Fn(&str) -> Option<OsString>) -> Option<String> {
    let url = get("CLONE_STUDIO_CLI_TEST_API").and_then(|v| v.into_string().ok())?;
    url.strip_prefix("http://127.0.0.1:")
        .is_some_and(|port| port.parse::<u16>().is_ok())
        .then_some(url)
}

#[cfg(not(debug_assertions))]
fn test_api_url(_: &dyn Fn(&str) -> Option<OsString>) -> Option<String> {
    None
}

/// Whether the CLIs run against the fake API (debug builds only).
pub fn test_api_active(get: &dyn Fn(&str) -> Option<OsString>) -> bool {
    test_api_url(get).is_some()
}

/// Debug builds only, with the fake API: Codex's `-c` values making a
/// provider of its own the one used, Responses over HTTP to
/// `<fake>/v1`, its key from [`CODEX_TEST_KEY_ENV`], no update check.
/// Empty otherwise.
pub fn test_config(kind: CliKind, get: &dyn Fn(&str) -> Option<OsString>) -> Vec<String> {
    let Some(url) = test_api_url(get).filter(|_| kind == CliKind::Codex) else {
        return Vec::new();
    };
    #[cfg(debug_assertions)]
    let key = CODEX_TEST_KEY_ENV;
    #[cfg(not(debug_assertions))]
    let key = "";
    let p = "model_providers.clone-studio-selftest";
    vec![
        r#"model_provider="clone-studio-selftest""#.into(),
        format!(r#"{p}.name="Clone Studio self-test""#),
        format!("{p}.base_url={}", toml_str(&format!("{url}/v1"))),
        format!(r#"{p}.wire_api="responses""#),
        format!("{p}.env_key={}", toml_str(key)),
        format!("{p}.requires_openai_auth=false"),
        "check_for_update_on_startup=false".into(),
    ]
}

/// [`test_config`] spliced into a Codex command line, before its `-m`.
pub fn with_test_config(
    kind: CliKind,
    mut args: Vec<OsString>,
    get: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<OsString> {
    let extra = test_config(kind, get);
    if extra.is_empty() {
        return args;
    }
    let at = args.iter().position(|a| a == "-m").unwrap_or(args.len());
    let pairs = extra
        .into_iter()
        .flat_map(|c| [OsString::from("-c"), OsString::from(c)]);
    args.splice(at..at, pairs);
    args
}

/// Codex's model catalog (`codex debug models`) made safe for a run: for
/// every model, no `apply_patch` tool, no multi-agent tools, direct tool
/// calls (no JavaScript code mode, whose nested tools include the shell),
/// no extra experimental tools, and `system` as the base instructions
/// (Codex's own coding instructions are not sent).
pub fn codex_catalog(raw: &Value, system: &str) -> Result<Value, ProviderError> {
    let mut v = raw.clone();
    let models = v
        .get_mut("models")
        .and_then(Value::as_array_mut)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| ProviderError::Protocol("Codex listed no models".into()))?;
    for m in models.iter_mut() {
        let Some(o) = m.as_object_mut() else {
            return Err(ProviderError::Protocol(
                "unexpected Codex model entry".into(),
            ));
        };
        if !o.get("slug").is_some_and(Value::is_string) {
            return Err(ProviderError::Protocol("a Codex model has no slug".into()));
        }
        o.insert("apply_patch_tool_type".into(), Value::Null);
        o.remove("multi_agent_version");
        o.insert("tool_mode".into(), "direct".into());
        o.insert("experimental_supported_tools".into(), Value::Array(vec![]));
        o.insert("supports_search_tool".into(), false.into());
        o.insert("base_instructions".into(), system.into());
        o.remove("model_messages");
        for k in [
            "include_skills_usage_instructions",
            "include_plugin_usage_instructions",
            "include_apps_usage_instructions",
        ] {
            o.insert(k.into(), false.into());
        }
    }
    Ok(v)
}

/// Writes a private file (0600), replacing any previous one. On Windows
/// the file gets its folder's permissions: the run folder is under the
/// user's profile (`%APPDATA%`), which only the user and the system can
/// read.
pub fn write_private(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(contents.as_bytes())?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> RunFiles {
        RunFiles::in_dir(Path::new("/data/assistant-cli/run"))
    }

    fn shown(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    /// An absolute path on this OS.
    fn absolute(unix: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{}", unix.replace('/', "\\")))
        } else {
            PathBuf::from(unix)
        }
    }

    fn strings(a: &[OsString]) -> Vec<String> {
        a.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    fn turn(kind: CliKind, resume: Option<&'static str>) -> Vec<String> {
        let f = Box::leak(Box::new(files()));
        strings(
            &args(&TurnArgs {
                kind,
                model: Some(if kind == CliKind::Claude {
                    "sonnet"
                } else {
                    "gpt-6-luna"
                }),
                effort: Some("low"),
                resume,
                mcp_url: "http://127.0.0.1:50123/mcp",
                files: f,
                web: false,
                images: &[],
            })
            .unwrap(),
        )
    }

    fn turn_web(kind: CliKind) -> Vec<String> {
        let f = Box::leak(Box::new(files()));
        strings(
            &args(&TurnArgs {
                kind,
                model: Some(if kind == CliKind::Claude {
                    "sonnet"
                } else {
                    "gpt-6-luna"
                }),
                effort: None,
                resume: None,
                mcp_url: "http://127.0.0.1:50123/mcp",
                files: f,
                web: true,
                images: &[],
            })
            .unwrap(),
        )
    }

    #[test]
    fn images_go_as_stream_json_to_claude_and_as_files_to_codex() {
        let img = crate::message::ImagePart {
            media_type: "image/png".into(),
            path: absolute("/data/cache/pasted/pab.png"),
            data: std::sync::Arc::from(&b"\x89PNG"[..]),
        };
        let f = Box::leak(Box::new(files()));
        let images = std::slice::from_ref(&img);
        let mk = |kind| TurnArgs {
            kind,
            model: Some(if kind == CliKind::Claude {
                "sonnet"
            } else {
                "gpt-6-luna"
            }),
            effort: None,
            resume: None,
            mcp_url: "http://127.0.0.1:50123/mcp",
            files: f,
            web: false,
            images,
        };
        let c = strings(&args(&mk(CliKind::Claude)).unwrap());
        assert_eq!(after(&c, "--input-format"), Some("stream-json"));
        assert_never_unsafe(&c);
        assert_eq!(after(&c, "--tools"), Some(""), "still no built-in tool");
        let line = claude_stream_input("Que vois-tu ?", images);
        let v: Value = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["content"][0]["type"], "image");
        assert_eq!(
            v["message"]["content"][0]["source"]["media_type"],
            "image/png"
        );
        assert_eq!(v["message"]["content"][0]["source"]["data"], "iVBORw==");
        assert_eq!(v["message"]["content"][1]["text"], "Que vois-tu ?");
        let x = strings(&args(&mk(CliKind::Codex)).unwrap());
        assert_eq!(
            after(&x, "-i"),
            Some(shown(&absolute("/data/cache/pasted/pab.png")).as_str())
        );
        assert_never_unsafe(&x);
        assert_eq!(
            x.last().map(String::as_str),
            Some("-"),
            "prompt still from stdin"
        );
        // Without images nothing changes.
        assert!(
            !strings(
                &args(&TurnArgs {
                    images: &[],
                    ..mk(CliKind::Claude)
                })
                .unwrap()
            )
            .contains(&"--input-format".to_string())
        );
        let rel = crate::message::ImagePart {
            path: "-rf".into(),
            ..img.clone()
        };
        assert!(
            args(&TurnArgs {
                images: std::slice::from_ref(&rel),
                ..mk(CliKind::Codex)
            })
            .is_err()
        );
    }

    #[test]
    fn coding_turns_are_workspace_scoped_without_the_studio_mcp() {
        let files = files();
        let turn = TurnArgs {
            kind: CliKind::Codex,
            model: Some("gpt-6-luna"),
            effort: None,
            resume: None,
            mcp_url: "http://127.0.0.1:50123/mcp",
            files: &files,
            web: false,
            images: &[],
        };
        let args = strings(&codex_args(&turn, true).unwrap());
        assert!(
            args.iter()
                .any(|v| v == r#"sandbox_mode="workspace-write""#)
        );
        assert!(
            args.iter()
                .any(|v| v == "sandbox_workspace_write.network_access=false")
        );
        assert!(
            args.iter()
                .all(|v| !v.starts_with("mcp_servers.") && !v.contains("danger"))
        );
        assert!(!args.windows(2).any(|p| p == ["--disable", "shell_tool"]));
    }

    #[test]
    fn the_web_adds_only_the_clis_own_web_tools() {
        let a = turn_web(CliKind::Claude);
        assert_never_unsafe(&a);
        assert_eq!(after(&a, "--tools"), Some("WebSearch,WebFetch"));
        let allowed: Vec<&str> = after(&a, "--allowedTools").unwrap().split(',').collect();
        assert_eq!(allowed.len(), cs_server::TOOL_NAMES.len() + 2);
        let builtin: Vec<&&str> = allowed
            .iter()
            .filter(|t| !t.starts_with("mcp__clone-studio__"))
            .collect();
        assert_eq!(builtin, [&"WebSearch", &"WebFetch"]);
        // Everything else is as restricted as without the web.
        for f in [
            "--restricted",
            "--strict-mcp-config",
            "--disable-slash-commands",
        ] {
            assert!(a.contains(&f.to_string()), "{f}");
        }
        assert_eq!(after(&a, "--permission-mode"), Some("dontAsk"));
        let a = turn_web(CliKind::Codex);
        assert_never_unsafe(&a);
        let configs: Vec<&str> = a
            .iter()
            .enumerate()
            .filter(|(i, x)| *x == "-c" && *i + 1 < a.len())
            .map(|(i, _)| a[i + 1].as_str())
            .collect();
        assert!(configs.contains(&r#"web_search="live""#));
        assert_eq!(
            configs
                .iter()
                .copied()
                .filter(|c| c.contains("approval_mode"))
                .collect::<Vec<_>>(),
            [r#"mcp_servers.clone-studio.default_tools_approval_mode="approve""#],
        );
        assert!(!configs.iter().any(|c| c.contains(r#""disabled""#)));
        assert!(configs.contains(&r#"sandbox_mode="read-only""#));
        let disabled: Vec<&str> = a
            .iter()
            .enumerate()
            .filter(|(_, x)| *x == "--disable")
            .map(|(i, _)| a[i + 1].as_str())
            .collect();
        assert_eq!(disabled, CODEX_DISABLED_FEATURES);
        assert!(!a.contains(&"--search".to_string()));
    }

    /// The value after `flag`.
    fn after<'a>(a: &'a [String], flag: &str) -> Option<&'a str> {
        a.iter().position(|x| x == flag).map(|i| a[i + 1].as_str())
    }

    fn assert_never_unsafe(a: &[String]) {
        for x in a {
            for f in FORBIDDEN {
                assert!(!x.contains(f), "forbidden {f:?} in {x:?}");
            }
        }
    }

    #[test]
    fn claude_command_line_is_restricted() {
        for resume in [None, Some("010f26c4-7e69-4533-a0bf-6c825c93fb12")] {
            let a = turn(CliKind::Claude, resume);
            assert_never_unsafe(&a);
            assert_eq!(a[0], "-p");
            assert_eq!(after(&a, "--tools"), Some(""), "no built-in tool");
            assert!(a.contains(&"--restricted".to_string()));
            assert!(a.contains(&"--strict-mcp-config".to_string()));
            assert_eq!(
                after(&a, "--mcp-config"),
                Some(shown(&files().mcp_config).as_str())
            );
            assert_eq!(after(&a, "--setting-sources"), Some(""));
            assert!(a.contains(&"--disable-slash-commands".to_string()));
            assert_eq!(after(&a, "--permission-mode"), Some("dontAsk"));
            assert_eq!(after(&a, "--permission-prompts"), Some("none"));
            assert_eq!(after(&a, "--output-format"), Some("stream-json"));
            assert!(a.contains(&"--include-partial-messages".to_string()));
            let allowed: Vec<&str> = after(&a, "--allowedTools").unwrap().split(',').collect();
            assert_eq!(allowed.len(), cs_server::TOOL_NAMES.len());
            assert!(allowed.iter().all(|t| t.starts_with("mcp__clone-studio__")));
            assert!(allowed.contains(&"mcp__clone-studio__request_voice_clone"));
            assert!(!a.iter().any(|x| x.contains("disallowed")));
            assert_eq!(
                after(&a, "--system-prompt-file"),
                Some(shown(&files().system_prompt).as_str())
            );
            assert_eq!(
                (after(&a, "--model"), after(&a, "--effort")),
                (Some("sonnet"), Some("low"))
            );
            assert_eq!(after(&a, "--resume"), resume);
            // The prompt is not on the command line (stdin).
            assert!(!a.iter().any(|x| x.contains("Bonjour")));
        }
    }

    #[test]
    fn codex_command_line_is_restricted() {
        for resume in [None, Some("01a1fb34-9220-7592-bb2c-f96487441e02")] {
            let a = turn(CliKind::Codex, resume);
            assert_never_unsafe(&a);
            assert_eq!(a[0], "exec");
            assert_eq!(a[1] == "resume", resume.is_some());
            for flag in [
                "--json",
                "--skip-git-repo-check",
                "--ignore-user-config",
                "--ignore-rules",
            ] {
                assert!(a.contains(&flag.to_string()), "{flag}");
            }
            let configs: Vec<&str> = a
                .iter()
                .enumerate()
                .filter(|(i, x)| *x == "-c" && *i + 1 < a.len())
                .map(|(i, _)| a[i + 1].as_str())
                .collect();
            // Our server is the only one configured (user config ignored):
            // Codex's resource readers can reach nothing else
            // (`stream::CODEX_INERT_TOOLS`).
            assert!(
                configs
                    .iter()
                    .filter(|c| c.starts_with("mcp_servers."))
                    .all(|c| c.starts_with("mcp_servers.clone-studio.")),
                "{configs:?}"
            );
            assert_eq!(
                configs
                    .iter()
                    .copied()
                    .filter(|c| c.contains("approval_mode"))
                    .collect::<Vec<_>>(),
                [r#"mcp_servers.clone-studio.default_tools_approval_mode="approve""#],
            );
            for c in [
                r#"sandbox_mode="read-only""#,
                r#"approval_policy="never""#,
                r#"web_search="disabled""#,
                r#"mcp_servers.clone-studio.url="http://127.0.0.1:50123/mcp""#,
                r#"mcp_servers.clone-studio.bearer_token_env_var="CLONE_STUDIO_MCP_TOKEN""#,
                "mcp_servers.clone-studio.required=true",
                "project_doc_max_bytes=0",
                "skills.include_instructions=false",
                r#"model_reasoning_effort="low""#,
            ] {
                assert!(configs.contains(&c), "missing -c {c}");
            }
            let catalog = format!(
                "model_catalog_json={}",
                toml_str(&shown(&files().codex_catalog))
            );
            assert!(configs.contains(&catalog.as_str()), "missing -c {catalog}");
            let enabled = configs
                .iter()
                .find(|c| c.contains("enabled_tools"))
                .unwrap();
            for t in cs_server::TOOL_NAMES {
                assert!(enabled.contains(&format!("\"{t}\"")));
            }
            assert!(configs.iter().any(|c| c.ends_with("tool_timeout_sec=1800")));
            let disabled: Vec<&str> = a
                .iter()
                .enumerate()
                .filter(|(_, x)| *x == "--disable")
                .map(|(i, _)| a[i + 1].as_str())
                .collect();
            for f in [
                "shell_tool",
                "unified_exec",
                "multi_agent",
                "multi_agent_v2",
                "plugins",
                "apps",
                "browser_use",
                "computer_use",
                "code_mode_host",
                "hooks",
            ] {
                assert!(disabled.contains(&f), "{f} not disabled");
            }
            assert!(
                !a.iter()
                    .any(|x| x == "--enable" || x == "-s" || x == "--sandbox")
            );
            assert_eq!(after(&a, "-m"), Some("gpt-6-luna"));
            assert_eq!(a.last().map(String::as_str), Some("-"), "prompt from stdin");
            if let Some(r) = resume {
                assert_eq!(a[a.len() - 2], r);
            }
            // The token is never on the command line, only its variable name.
            assert!(!a.iter().any(|x| x.contains("Bearer")));
        }
    }

    #[test]
    fn option_injection_is_refused() {
        let f = files();
        let mk =
            |model: &'static str, resume: Option<&'static str>, effort: Option<&'static str>| {
                args(&TurnArgs {
                    kind: CliKind::Claude,
                    model: Some(model),
                    effort,
                    resume,
                    mcp_url: "http://127.0.0.1:1/mcp",
                    files: &f,
                    web: false,
                    images: &[],
                })
            };
        assert!(mk("--dangerously-skip-permissions", None, None).is_err());
        assert!(mk("sonnet --tools default", None, None).is_err());
        assert!(mk("sonnet", Some("--fork-session"), None).is_err());
        assert!(mk("sonnet", Some("not a session"), None).is_err());
        assert_eq!(
            mk("sonnet", None, Some("ultra")).unwrap_err().kind(),
            "unsupported-effort"
        );
        assert!(mk("claude-sonnet-5-5", None, Some("max")).is_ok());
        assert!(mk("sonnet[1m]", None, None).is_ok());
        let codex_no_model = args(&TurnArgs {
            kind: CliKind::Codex,
            model: None,
            effort: None,
            resume: None,
            mcp_url: "http://127.0.0.1:1/mcp",
            files: &f,
            web: false,
            images: &[],
        });
        assert_eq!(codex_no_model.unwrap_err().kind(), "not-configured");
    }

    #[test]
    fn environment_is_an_allow_list() {
        let parent = |k: &str| -> Option<OsString> {
            match k {
                "LANG" => Some("fr_FR.UTF-8".into()),
                "HTTPS_PROXY" => Some("http://proxy:3128".into()),
                "CODEX_HOME" => Some("/custom/codex".into()),
                "ANTHROPIC_API_KEY" | "OPENAI_API_KEY" | "AWS_SECRET_ACCESS_KEY" => {
                    Some("secret".into())
                }
                "CLONE_STUDIO_ZONOS3_BUILD" => Some("/x".into()),
                _ => None,
            }
        };
        let env = environment(
            CliKind::Codex,
            Path::new("/Users/u/.nvm/versions/node/v24/bin/codex"),
            Path::new("/Users/u"),
            &parent,
            Some("tok"),
        );
        let get = |k: &str| {
            env.iter()
                .find(|(a, _)| a == k)
                .map(|(_, v)| v.to_string_lossy().into_owned())
        };
        assert_eq!(get("HOME").as_deref(), Some("/Users/u"));
        if cfg!(windows) {
            let path = get("PATH").unwrap();
            let dirs: Vec<_> = std::env::split_paths(&path).collect();
            assert_eq!(dirs[0], Path::new("/Users/u/.nvm/versions/node/v24/bin"));
            assert_eq!(dirs[1], Path::new(r"C:\Windows\System32"));
            assert!(!path.contains("/usr/bin"));
            assert_eq!(get("USERPROFILE").as_deref(), Some("/Users/u"));
        } else {
            assert_eq!(
                get("PATH").as_deref(),
                Some("/Users/u/.nvm/versions/node/v24/bin:/usr/bin:/bin:/usr/sbin:/sbin")
            );
            assert_eq!(get("USERPROFILE"), None);
        }
        assert_eq!(get("LANG").as_deref(), Some("fr_FR.UTF-8"));
        assert_eq!(get("HTTPS_PROXY").as_deref(), Some("http://proxy:3128"));
        assert_eq!(get("CODEX_HOME").as_deref(), Some("/custom/codex"));
        assert_eq!(get(TOKEN_ENV).as_deref(), Some("tok"));
        for k in [
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "AWS_SECRET_ACCESS_KEY",
            "CLONE_STUDIO_ZONOS3_BUILD",
            "CLAUDE_CONFIG_DIR",
        ] {
            assert_eq!(get(k), None, "{k} must not pass");
        }
        let claude = environment(
            CliKind::Claude,
            Path::new("/b/claude"),
            Path::new("/h"),
            &|_| None,
            None,
        );
        assert!(!claude.iter().any(|(k, _)| k == TOKEN_ENV));
        // A user's answer on the stage may take minutes.
        assert!(
            claude
                .iter()
                .any(|(k, v)| k == "MCP_TOOL_TIMEOUT" && v == "1800000")
        );
    }

    /// Windows: what a program needs to run (and Node to find the user's
    /// folders) passes, from `SystemRoot`; still no key.
    #[test]
    fn windows_system_variables_pass_only_on_windows() {
        let parent = |k: &str| -> Option<OsString> {
            match k {
                "SystemRoot" => Some(r"D:\Win".into()),
                "APPDATA" => Some(r"C:\Users\u\AppData\Roaming".into()),
                "PATHEXT" => Some(".COM;.EXE;.BAT;.CMD".into()),
                "ANTHROPIC_API_KEY" => Some("secret".into()),
                _ => None,
            }
        };
        let env = environment(
            CliKind::Claude,
            Path::new(r"C:\Users\u\.local\bin\claude.exe"),
            Path::new(r"C:\Users\u"),
            &parent,
            None,
        );
        let get = |k: &str| env.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
        assert_eq!(get("ANTHROPIC_API_KEY"), None);
        if cfg!(windows) {
            assert_eq!(get("SystemRoot"), Some(r"D:\Win".into()));
            assert_eq!(get("APPDATA"), Some(r"C:\Users\u\AppData\Roaming".into()));
            assert_eq!(get("PATHEXT"), Some(".COM;.EXE;.BAT;.CMD".into()));
            let path = get("PATH").unwrap();
            let dirs: Vec<_> = std::env::split_paths(&path).collect();
            assert_eq!(dirs[0], Path::new(r"C:\Users\u\.local\bin"));
            assert!(dirs.contains(&PathBuf::from(r"D:\Win\System32")));
        } else {
            assert_eq!(get("SystemRoot"), None);
            assert_eq!(get("APPDATA"), None);
        }
    }

    #[test]
    fn claude_mcp_config_has_no_secret() {
        let c: Value = serde_json::from_str(&claude_mcp_config("http://127.0.0.1:5/mcp")).unwrap();
        let s = &c["mcpServers"]["clone-studio"];
        assert_eq!(s["type"], "http");
        assert_eq!(s["url"], "http://127.0.0.1:5/mcp");
        assert_eq!(
            s["headers"]["Authorization"],
            "Bearer ${CLONE_STUDIO_MCP_TOKEN}"
        );
        assert_eq!(c["mcpServers"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn codex_catalog_removes_every_extra_tool() {
        let raw = serde_json::json!({"models": [
            {"slug": "gpt-6-luna", "tool_mode": "code_mode_only", "apply_patch_tool_type": "freeform",
             "multi_agent_version": "v2", "experimental_supported_tools": ["clock"], "supports_search_tool": true,
             "base_instructions": "You are Codex...", "model_messages": {"x": 1},
             "include_skills_usage_instructions": true, "supported_reasoning_levels": [{"effort": "low"}]},
            {"slug": "gpt-5.6-sol", "tool_mode": "code_mode_only"}
        ]});
        let v = codex_catalog(&raw, "PROMPT").unwrap();
        for m in v["models"].as_array().unwrap() {
            assert_eq!(m["tool_mode"], "direct");
            assert!(m["apply_patch_tool_type"].is_null());
            assert!(m.get("multi_agent_version").is_none());
            assert_eq!(m["experimental_supported_tools"], serde_json::json!([]));
            assert_eq!(m["supports_search_tool"], false);
            assert_eq!(m["base_instructions"], "PROMPT");
            assert!(m.get("model_messages").is_none());
            assert_eq!(m["include_skills_usage_instructions"], false);
        }
        assert_eq!(
            v["models"][0]["supported_reasoning_levels"][0]["effort"],
            "low"
        );
        assert!(codex_catalog(&serde_json::json!({"models": []}), "p").is_err());
        assert!(codex_catalog(&serde_json::json!({"models": [{"x": 1}]}), "p").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_0600() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        write_private(&p, "a").unwrap();
        write_private(&p, "b").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "b");
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    /// Debug builds: the fake API points Codex at a provider of its own and
    /// blocks every other destination; nothing without it or off loopback.
    #[test]
    fn the_test_api_moves_codex_to_the_fake_only_on_loopback() {
        let fake = |k: &str| -> Option<OsString> {
            (k == "CLONE_STUDIO_CLI_TEST_API").then(|| "http://127.0.0.1:47699".into())
        };
        let base: Vec<OsString> = turn(CliKind::Codex, None)
            .into_iter()
            .map(OsString::from)
            .collect();
        for get in [
            &(|_: &str| None) as &dyn Fn(&str) -> Option<OsString>,
            &|k: &str| (k == "CLONE_STUDIO_CLI_TEST_API").then(|| "https://api.openai.com".into()),
        ] {
            assert!(!test_api_active(get));
            assert_eq!(with_test_config(CliKind::Codex, base.clone(), get), base);
            let env = environment(
                CliKind::Codex,
                Path::new("/b/codex"),
                Path::new("/h"),
                get,
                None,
            );
            assert!(!env.iter().any(|(k, _)| k == "HTTPS_PROXY"));
        }
        if !cfg!(debug_assertions) {
            assert!(!test_api_active(&fake));
            return;
        }
        assert!(test_api_active(&fake));
        let a = strings(&with_test_config(CliKind::Codex, base.clone(), &fake));
        assert_never_unsafe(&a);
        assert_eq!(a.len(), base.len() + 14);
        let m = a.iter().position(|x| x == "-m").unwrap();
        assert_eq!(a[m - 1], "check_for_update_on_startup=false");
        assert!(a.contains(&r#"model_provider="clone-studio-selftest""#.to_string()));
        assert!(
            a.contains(
                &r#"model_providers.clone-studio-selftest.base_url="http://127.0.0.1:47699/v1""#
                    .to_string()
            )
        );
        assert_eq!(a.last().map(String::as_str), Some("-"));
        let env = environment(
            CliKind::Codex,
            Path::new("/b/codex"),
            Path::new("/h"),
            &fake,
            None,
        );
        let get = |k: &str| {
            env.iter()
                .rev()
                .find(|(a, _)| a == k)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(get("HTTPS_PROXY"), Some("http://127.0.0.1:9".into()));
        assert_eq!(get("NO_PROXY"), Some("127.0.0.1,localhost".into()));
        assert_eq!(get("ANTHROPIC_BASE_URL"), None);
        assert!(test_config(CliKind::Claude, &fake).is_empty());
    }

    #[test]
    fn toml_strings_are_escaped() {
        assert_eq!(toml_str(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(toml_str("x\ny"), "\"x\\u000Ay\"");
    }
}
