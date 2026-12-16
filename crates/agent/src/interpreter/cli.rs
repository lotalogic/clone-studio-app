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

//! The interpreter on the vendors' CLIs, on the user's own sign-in
//! (`docs/interpreter.md`, "Measurements"):
//!
//! - [`ClaudeKept`]: one Claude Code process kept open (`--input-format
//!   stream-json`), each utterance one user message, the answer read up to
//!   its `result` line. Its conversation grows with every message, so the
//!   process is replaced every [`RESTART_EVERY`] requests by a spare started
//!   in the background (and after any request cut short: its answer may
//!   still come).
//! - [`ClaudeOneShot`]: `claude -p` spawned for each utterance (the baseline).
//! - [`CodexExec`]: `codex exec` spawned for each utterance (Codex 0.172.0
//!   has no kept-open mode usable here: `app-server` is experimental and
//!   would need its own protocol and isolation review).
//!
//! The restrictions are the CLI brains' (`cli/command.rs`), with no MCP
//! server at all: Claude `--tools ""` (no built-in tool), `--restricted`,
//! `--strict-mcp-config` with no `--mcp-config` (no server), `--setting-
//! sources ""`, `--disable-slash-commands`, `--permission-mode dontAsk
//! --permission-prompts none`, `--no-session-persistence`, our prompt as
//! `--system-prompt-file`; Codex read-only, approvals never, every tool
//! feature disabled, the web off, the patched model catalog (no
//! `apply_patch`, our prompt as base instructions), no MCP server. Never a
//! bypass flag ([`super::super::cli::command::FORBIDDEN`], tested). The
//! environment is the app's allow-list; the working folder an empty one.
//! Any tool use or foreign item in the stream ends the request.

use async_trait::async_trait;
use serde_json::json;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::{Backend, BackendError, Prompt};
use crate::cli::command::{self, CODEX_DISABLED_FEATURES, check_model};
use crate::cli::process::{self, Session, Spawn, Verdict};
use crate::cli::stream::{ClaudeParser, CliEvent, CodexParser};
use crate::cli::{CliKind, discover};
use crate::provider::ProviderError;
use cs_engine::children::ChildRegistry;

/// A kept-open process answers this many requests, then a fresh one takes
/// over (its history is the previous requests and their contexts).
pub const RESTART_EVERY: usize = 6;

/// The longest a one-shot run may take (the caller's deadline is shorter).
const RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// The environment variables of the app's own process, by name.
pub type EnvFn = Arc<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// Claude Code's arguments for the interpreter.
pub fn claude_args(
    system_prompt: &Path,
    model: &str,
    effort: Option<&str>,
    kept_open: bool,
) -> Result<Vec<OsString>, ProviderError> {
    check_model(model)?;
    let mut a: Vec<OsString> = ["-p", "--output-format", "stream-json", "--verbose"]
        .iter()
        .map(OsString::from)
        .collect();
    if kept_open {
        a.push("--input-format".into());
        a.push("stream-json".into());
    }
    for s in [
        "--tools",
        "",
        "--restricted",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--permission-mode",
        "dontAsk",
        "--permission-prompts",
        "none",
        "--no-session-persistence",
        "--system-prompt-file",
    ] {
        a.push(s.into());
    }
    a.push(system_prompt.into());
    a.push("--model".into());
    a.push(model.into());
    if let Some(e) = effort {
        if !command::CLAUDE_EFFORTS.contains(&e) {
            return Err(ProviderError::NotConfigured(format!("effort {e:?}")));
        }
        a.push("--effort".into());
        a.push(e.into());
    }
    Ok(a)
}

/// Codex's arguments for the interpreter: `codex exec` with no MCP server.
pub fn codex_args(
    catalog: &Path,
    model: &str,
    effort: Option<&str>,
) -> Result<Vec<OsString>, ProviderError> {
    check_model(model)?;
    let mut a: Vec<OsString> = [
        "exec",
        "--json",
        "--skip-git-repo-check",
        "--ignore-user-config",
        "--ignore-rules",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    let mut config = vec![
        r#"approval_policy="never""#.to_string(),
        r#"sandbox_mode="read-only""#.into(),
        r#"web_search="disabled""#.into(),
        format!(
            "model_catalog_json=\"{}\"",
            catalog
                .to_string_lossy()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
        ),
        "include_permissions_instructions=false".into(),
        "include_environment_context=false".into(),
        "include_collaboration_mode_instructions=false".into(),
        "include_apps_instructions=false".into(),
        "skills.include_instructions=false".into(),
        "project_doc_max_bytes=0".into(),
    ];
    if let Some(e) = effort {
        if !command::CODEX_EFFORTS.contains(&e) {
            return Err(ProviderError::NotConfigured(format!("effort {e:?}")));
        }
        config.push(format!("model_reasoning_effort=\"{e}\""));
    }
    for c in config {
        a.push("-c".into());
        a.push(c.into());
    }
    for f in CODEX_DISABLED_FEATURES {
        a.push("--disable".into());
        a.push(f.into());
    }
    a.push("-m".into());
    a.push(model.into());
    a.push("-".into());
    Ok(a)
}

/// One user message on Claude Code's stream-json input.
pub fn claude_message(text: &str) -> String {
    json!({
        "type": "user",
        "message": {"role": "user", "content": [{"type": "text", "text": text}]},
    })
    .to_string()
}

fn backend_error(e: ProviderError) -> BackendError {
    match e {
        ProviderError::Cancelled => BackendError::Cancelled,
        ProviderError::RateLimited { .. } | ProviderError::QuotaExceeded(_) => {
            BackendError::RateLimited(e.to_string())
        }
        ProviderError::CliNotFound { .. } | ProviderError::CliNotLoggedIn { .. } => {
            BackendError::Unavailable(e.to_string())
        }
        e => BackendError::Failed(e.to_string()),
    }
}

/// What a stream's events give: the answer, a refusal, or nothing yet.
enum Read {
    More,
    Answer(String),
    Fail(BackendError),
}

/// Follows a CLI's events: text kept, any tool or foreign item fatal.
#[derive(Default)]
struct Answer {
    text: String,
}

impl Answer {
    fn take(&mut self, events: Vec<CliEvent>) -> Read {
        for e in events {
            match e {
                CliEvent::Text(t) => self.text.push_str(&t),
                // The interpreter has no tool: any is a violation.
                CliEvent::ToolUse { name, .. } => {
                    return Read::Fail(BackendError::Failed(format!("tool use {name}")));
                }
                CliEvent::WebTool(n) | CliEvent::Violation(n) => {
                    return Read::Fail(BackendError::Failed(format!("not allowed: {n}")));
                }
                CliEvent::Init { tools, .. } => {
                    if let Some(t) = tools.iter().find(|t| !INERT_TOOLS.contains(&t.as_str())) {
                        return Read::Fail(BackendError::Failed(format!("tool offered: {t}")));
                    }
                }
                CliEvent::Failed(e) => return Read::Fail(backend_error(e)),
                CliEvent::Done { text } => {
                    return Read::Answer(text.unwrap_or_else(|| std::mem::take(&mut self.text)));
                }
                _ => {}
            }
        }
        Read::More
    }
}

/// Tool names Claude Code lists at `init` with `--tools ""` that are no
/// tool the model can call (its deferred-tool placeholder, seen with
/// Claude Code 2.1.330 to 2.1.332).
const INERT_TOOLS: [&str; 1] = ["DeferredToolPlaceholder"];

/// The private folder of a backend: the system prompt (0600) and an empty
/// working directory.
struct Folder {
    dir: tempfile::TempDir,
}

impl Folder {
    fn new() -> Result<Self, BackendError> {
        let dir = tempfile::Builder::new()
            .prefix("cs-interpreter-")
            .tempdir()
            .map_err(|e| BackendError::Unavailable(e.to_string()))?;
        std::fs::create_dir_all(dir.path().join("cwd"))
            .map_err(|e| BackendError::Unavailable(e.to_string()))?;
        Ok(Self { dir })
    }
    fn prompt_file(&self) -> PathBuf {
        self.dir.path().join("system-prompt.txt")
    }
    fn cwd(&self) -> PathBuf {
        self.dir.path().join("cwd")
    }
    /// Writes the system text when it changed; true when it did.
    fn system(&self, text: &str) -> Result<bool, BackendError> {
        let p = self.prompt_file();
        if std::fs::read_to_string(&p).is_ok_and(|t| t == text) {
            return Ok(false);
        }
        command::write_private(&p, text).map_err(|e| BackendError::Unavailable(e.to_string()))?;
        Ok(true)
    }
}

fn home(env: &EnvFn) -> PathBuf {
    env("HOME")
        .or_else(|| env("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The settings shared by the Claude backends.
#[derive(Clone)]
pub struct ClaudeConfig {
    pub program: PathBuf,
    pub model: String,
    pub effort: Option<String>,
    pub env: EnvFn,
    pub registry: Option<Arc<ChildRegistry>>,
}

impl ClaudeConfig {
    fn spawn(
        &self,
        folder: &Folder,
        kept_open: bool,
        stdin: Option<String>,
    ) -> Result<Spawn, BackendError> {
        let args = claude_args(
            &folder.prompt_file(),
            &self.model,
            self.effort.as_deref(),
            kept_open,
        )
        .map_err(|e| BackendError::Unavailable(e.to_string()))?;
        let get = self.env.clone();
        let env = command::environment(
            CliKind::Claude,
            &self.program,
            &home(&self.env),
            &move |k| get(k),
            None,
        );
        Ok(Spawn {
            program: self.program.clone(),
            args,
            env,
            cwd: folder.cwd(),
            stdin,
        })
    }
}

/// `claude -p` for each utterance.
pub struct ClaudeOneShot {
    cfg: ClaudeConfig,
    folder: Folder,
}

impl ClaudeOneShot {
    pub fn new(cfg: ClaudeConfig) -> Result<Self, BackendError> {
        Ok(Self {
            cfg,
            folder: Folder::new()?,
        })
    }
}

#[async_trait]
impl Backend for ClaudeOneShot {
    fn name(&self) -> String {
        format!("claude-oneshot/{}", self.cfg.model)
    }

    async fn interpret(
        &self,
        prompt: &Prompt,
        cancel: &CancellationToken,
    ) -> Result<String, BackendError> {
        self.folder.system(&prompt.system)?;
        let spawn = self
            .cfg
            .spawn(&self.folder, false, Some(prompt.user.clone()))?;
        let mut parser = ClaudeParser::new();
        let mut answer = Answer::default();
        let mut out: Option<Result<String, BackendError>> = None;
        let exit = process::stream(
            &spawn,
            self.cfg.registry.as_ref(),
            "interpreter",
            |line| match answer.take(parser.line(line)) {
                Read::More => Verdict::Continue,
                Read::Answer(t) => {
                    out = Some(Ok(t));
                    Verdict::Continue
                }
                Read::Fail(e) => {
                    let msg = e.to_string();
                    out = Some(Err(e));
                    Verdict::Abort(ProviderError::Local(msg))
                }
            },
            cancel,
            RUN_TIMEOUT,
        )
        .await;
        match (out, exit) {
            (Some(r), _) => r,
            (None, Err(e)) => Err(backend_error(e)),
            (None, Ok(x)) => Err(BackendError::Failed(format!(
                "no answer (exit {:?})",
                x.code
            ))),
        }
    }
}

/// A kept-open process and how it stands.
struct Kept {
    session: Session,
    used: usize,
    /// No request is half-way through it (one cut short may still answer).
    clean: bool,
    /// The system text it was started with.
    system: String,
}

#[derive(Default)]
struct KeptState {
    current: Option<Kept>,
    spare: Option<tokio::task::JoinHandle<Result<Kept, BackendError>>>,
}

/// One Claude Code process kept open, replaced every [`RESTART_EVERY`]
/// requests by a spare started ahead.
pub struct ClaudeKept {
    cfg: ClaudeConfig,
    folder: Arc<Folder>,
    state: Mutex<KeptState>,
    restart_every: usize,
}

impl ClaudeKept {
    pub fn new(cfg: ClaudeConfig) -> Result<Self, BackendError> {
        Ok(Self {
            cfg,
            folder: Arc::new(Folder::new()?),
            state: Mutex::new(KeptState::default()),
            restart_every: RESTART_EVERY,
        })
    }

    pub fn restart_every(mut self, n: usize) -> Self {
        self.restart_every = n.max(1);
        self
    }

    fn start(&self, system: &str) -> tokio::task::JoinHandle<Result<Kept, BackendError>> {
        let cfg = self.cfg.clone();
        let folder = self.folder.clone();
        let system = system.to_string();
        tokio::spawn(async move {
            folder.system(&system)?;
            let spawn = cfg.spawn(&folder, true, None)?;
            let session = Session::open(&spawn, cfg.registry.as_ref(), "interpreter")
                .await
                .map_err(backend_error)?;
            Ok(Kept {
                session,
                used: 0,
                clean: true,
                system,
            })
        })
    }

    /// Starts a process now and keeps it as the spare (the app calls it
    /// when the interpreter is turned on, so the first utterance does not
    /// pay for the start).
    pub async fn warm(&self, system: &str) {
        let mut st = self.state.lock().await;
        if st.current.is_none() && st.spare.is_none() {
            st.spare = Some(self.start(system));
        }
    }

    /// Ends every process.
    pub async fn shutdown(&self) {
        let mut st = self.state.lock().await;
        if let Some(k) = st.current.take() {
            k.session.close().await;
        }
        if let Some(s) = st.spare.take() {
            s.abort();
        }
    }
}

#[async_trait]
impl Backend for ClaudeKept {
    fn name(&self) -> String {
        format!("claude-kept/{}", self.cfg.model)
    }

    async fn interpret(
        &self,
        prompt: &Prompt,
        cancel: &CancellationToken,
    ) -> Result<String, BackendError> {
        let mut st = self.state.lock().await;
        // A process cut short, worn out or started with another prompt is
        // replaced.
        let stale = st
            .current
            .as_ref()
            .is_some_and(|k| !k.clean || k.used >= self.restart_every || k.system != prompt.system);
        if stale && let Some(k) = st.current.take() {
            tokio::spawn(k.session.close());
        }
        if st.current.is_none() {
            let spare = st
                .spare
                .take()
                .unwrap_or_else(|| self.start(&prompt.system));
            let kept = spare
                .await
                .map_err(|e| BackendError::Failed(e.to_string()))??;
            if kept.system != prompt.system {
                tokio::spawn(kept.session.close());
                let k = self
                    .start(&prompt.system)
                    .await
                    .map_err(|e| BackendError::Failed(e.to_string()))??;
                st.current = Some(k);
            } else {
                st.current = Some(kept);
            }
        }
        if st.spare.is_none() {
            st.spare = Some(self.start(&prompt.system));
        }
        let Some(k) = st.current.as_mut() else {
            return Err(BackendError::Unavailable("no process".into()));
        };
        k.clean = false;
        k.used += 1;
        k.session
            .send(&claude_message(&prompt.user))
            .await
            .map_err(backend_error)?;
        let mut parser = ClaudeParser::new();
        let mut answer = Answer::default();
        loop {
            let line = tokio::select! {
                _ = cancel.cancelled() => return Err(BackendError::Cancelled),
                l = k.session.line() => l.map_err(backend_error)?,
            };
            let Some(line) = line else {
                let k = st.current.take();
                let why = match k {
                    Some(k) => k.session.close().await,
                    None => String::new(),
                };
                return Err(BackendError::Failed(format!(
                    "the process ended: {}",
                    why.lines().last().unwrap_or_default()
                )));
            };
            match answer.take(parser.line(&line)) {
                Read::More => {}
                Read::Answer(t) => {
                    k.clean = true;
                    return Ok(t);
                }
                Read::Fail(e) => {
                    if let Some(k) = st.current.take() {
                        tokio::spawn(k.session.close());
                    }
                    return Err(e);
                }
            }
        }
    }
}

/// Codex's settings.
#[derive(Clone)]
pub struct CodexConfig {
    pub program: PathBuf,
    pub model: String,
    pub effort: Option<String>,
    pub env: EnvFn,
    pub registry: Option<Arc<ChildRegistry>>,
}

/// `codex exec` for each utterance, our prompt as the catalog's base
/// instructions.
pub struct CodexExec {
    cfg: CodexConfig,
    folder: Folder,
    catalog: serde_json::Value,
    /// The system text the patched catalog on disk holds.
    written: Mutex<Option<String>>,
}

impl CodexExec {
    /// Reads Codex's model catalog (`codex debug models`) once.
    pub async fn new(cfg: CodexConfig) -> Result<Self, BackendError> {
        let folder = Folder::new()?;
        let get = cfg.env.clone();
        let env = move |k: &str| get(k);
        let catalog = crate::cli::models::fetch_codex_catalog(
            &cfg.program,
            &home(&cfg.env),
            &folder.cwd(),
            &env,
        )
        .await
        .map_err(backend_error)?;
        if !crate::cli::models::codex_has_model(&catalog, &cfg.model) {
            return Err(BackendError::Unavailable(format!(
                "{} is not in Codex's model list",
                cfg.model
            )));
        }
        Ok(Self {
            cfg,
            folder,
            catalog,
            written: Mutex::new(None),
        })
    }

    fn catalog_file(&self) -> PathBuf {
        self.folder.dir.path().join("codex-models.json")
    }
}

#[async_trait]
impl Backend for CodexExec {
    fn name(&self) -> String {
        format!("codex-exec/{}", self.cfg.model)
    }

    async fn interpret(
        &self,
        prompt: &Prompt,
        cancel: &CancellationToken,
    ) -> Result<String, BackendError> {
        {
            let mut w = self.written.lock().await;
            if w.as_deref() != Some(prompt.system.as_str()) {
                let patched =
                    command::codex_catalog(&self.catalog, &prompt.system).map_err(backend_error)?;
                command::write_private(&self.catalog_file(), &patched.to_string())
                    .map_err(|e| BackendError::Unavailable(e.to_string()))?;
                *w = Some(prompt.system.clone());
            }
        }
        let args = codex_args(
            &self.catalog_file(),
            &self.cfg.model,
            self.cfg.effort.as_deref(),
        )
        .map_err(|e| BackendError::Unavailable(e.to_string()))?;
        let get = self.cfg.env.clone();
        let env = command::environment(
            CliKind::Codex,
            &self.cfg.program,
            &home(&self.cfg.env),
            &move |k| get(k),
            None,
        );
        let spawn = Spawn {
            program: self.cfg.program.clone(),
            args,
            env,
            cwd: self.folder.cwd(),
            stdin: Some(prompt.user.clone()),
        };
        let mut parser = CodexParser::new();
        let mut answer = Answer::default();
        let mut out: Option<Result<String, BackendError>> = None;
        let exit = process::stream(
            &spawn,
            self.cfg.registry.as_ref(),
            "interpreter",
            |line| match answer.take(parser.line(line)) {
                Read::More => Verdict::Continue,
                Read::Answer(t) => {
                    out = Some(Ok(t));
                    Verdict::Continue
                }
                Read::Fail(e) => {
                    let msg = e.to_string();
                    out = Some(Err(e));
                    Verdict::Abort(ProviderError::Local(msg))
                }
            },
            cancel,
            RUN_TIMEOUT,
        )
        .await;
        match (out, exit) {
            (Some(r), _) => r,
            (None, Err(e)) => Err(backend_error(e)),
            // Codex ends a turn without a `Done` carrying text: the text
            // gathered is the answer.
            (None, Ok(_)) if !answer.text.is_empty() => Ok(answer.text),
            (None, Ok(x)) => Err(BackendError::Failed(format!(
                "no answer (exit {:?})",
                x.code
            ))),
        }
    }
}

/// A backend by name, for the evaluation harness: `claude-cli` (kept
/// open), `claude-oneshot`, `codex-cli`. `program`: the CLI's path (else
/// found where the app looks for it).
pub async fn backend(
    name: &str,
    program: Option<PathBuf>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<Box<dyn Backend>, BackendError> {
    let env: EnvFn = Arc::new(|k: &str| std::env::var_os(k));
    let kind = if name.starts_with("codex") {
        CliKind::Codex
    } else {
        CliKind::Claude
    };
    let program = match program {
        Some(p) => p,
        None => discover::locate(kind, None, &home(&env))
            .await
            .ok_or_else(|| BackendError::Unavailable(format!("{} not found", kind.name())))?,
    };
    match name {
        "claude-cli" | "claude-kept" => Ok(Box::new(ClaudeKept::new(ClaudeConfig {
            program,
            model: model.unwrap_or("haiku").into(),
            effort: effort.map(String::from),
            env,
            registry: None,
        })?)),
        "claude-oneshot" => Ok(Box::new(ClaudeOneShot::new(ClaudeConfig {
            program,
            model: model.unwrap_or("haiku").into(),
            effort: effort.map(String::from),
            env,
            registry: None,
        })?)),
        "codex-cli" => Ok(Box::new(
            CodexExec::new(CodexConfig {
                program,
                model: model.unwrap_or("gpt-6-luna").into(),
                effort: effort.map(String::from),
                env,
                registry: None,
            })
            .await?,
        )),
        other => Err(BackendError::Unavailable(format!("no backend {other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(a: &[OsString]) -> Vec<String> {
        a.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    fn after<'a>(a: &'a [String], flag: &str) -> Option<&'a str> {
        a.iter()
            .position(|x| x == flag)
            .and_then(|i| a.get(i + 1))
            .map(String::as_str)
    }

    fn never_unsafe(a: &[String]) {
        for f in command::FORBIDDEN {
            assert!(!a.iter().any(|x| x.contains(f)), "{f} in {a:?}");
        }
    }

    #[test]
    fn claudes_command_line_has_no_tool_no_server_no_settings() {
        for kept in [false, true] {
            let a =
                strings(&claude_args(Path::new("/x/p.txt"), "haiku", Some("low"), kept).unwrap());
            never_unsafe(&a);
            assert_eq!(after(&a, "--tools"), Some(""));
            assert_eq!(after(&a, "--setting-sources"), Some(""));
            assert_eq!(after(&a, "--permission-mode"), Some("dontAsk"));
            assert_eq!(after(&a, "--permission-prompts"), Some("none"));
            assert_eq!(after(&a, "--system-prompt-file"), Some("/x/p.txt"));
            for f in [
                "--restricted",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--no-session-persistence",
            ] {
                assert!(a.iter().any(|x| x == f), "{f}");
            }
            // No server at all, no tool allowed, no session to resume.
            for f in ["--mcp-config", "--allowedTools", "--resume", "--continue"] {
                assert!(!a.iter().any(|x| x == f), "{f}");
            }
            assert_eq!(after(&a, "--input-format").is_some(), kept);
        }
        assert!(
            claude_args(
                Path::new("/p"),
                "--dangerously-skip-permissions",
                None,
                true
            )
            .is_err()
        );
        assert!(claude_args(Path::new("/p"), "haiku", Some("ultra"), true).is_err());
    }

    #[test]
    fn codexs_command_line_is_read_only_with_every_tool_off_and_no_server() {
        let a = strings(&codex_args(Path::new("/x/c.json"), "gpt-6-luna", Some("low")).unwrap());
        never_unsafe(&a);
        for c in [
            r#"approval_policy="never""#,
            r#"sandbox_mode="read-only""#,
            r#"web_search="disabled""#,
            "project_doc_max_bytes=0",
        ] {
            assert!(a.iter().any(|x| x == c), "{c}");
        }
        assert!(!a.iter().any(|x| x.contains("mcp_servers")));
        for f in CODEX_DISABLED_FEATURES {
            assert!(
                a.windows(2).any(|w| w[0] == "--disable" && w[1] == f),
                "{f}"
            );
        }
        for f in ["--ignore-user-config", "--ignore-rules"] {
            assert!(a.iter().any(|x| x == f), "{f}");
        }
        assert_eq!(a.last().map(String::as_str), Some("-"));
        assert!(codex_args(Path::new("/c"), "-m", None).is_err());
    }

    #[test]
    fn a_message_is_one_json_line() {
        let m = claude_message("a \"quoted\"\nline");
        assert!(!m.contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&m).unwrap();
        assert_eq!(v["message"]["content"][0]["text"], "a \"quoted\"\nline");
    }

    #[test]
    fn any_tool_in_the_stream_ends_the_request() {
        let mut a = Answer::default();
        assert!(matches!(
            a.take(vec![CliEvent::ToolUse {
                id: "1".into(),
                name: "Bash".into(),
                ours: false
            }]),
            Read::Fail(_)
        ));
        assert!(matches!(
            a.take(vec![CliEvent::Init {
                model: None,
                tools: vec!["Read".into()],
                mcp_connected: false
            }]),
            Read::Fail(_)
        ));
        assert!(matches!(
            a.take(vec![CliEvent::Init {
                model: None,
                tools: vec!["DeferredToolPlaceholder".into()],
                mcp_connected: false
            }]),
            Read::More
        ));
        assert!(matches!(
            a.take(vec![CliEvent::Text("{".into()), CliEvent::Done { text: None }]),
            Read::Answer(t) if t == "{"
        ));
    }
}
