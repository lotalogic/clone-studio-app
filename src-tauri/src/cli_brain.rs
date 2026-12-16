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

//! The assistant's CLI providers (`claude-cli`, `codex-cli`, `agy-cli`,
//! `opencode-cli`) wired into the
//! app: the private MCP instance they reach Clone Studio's tools through,
//! the status of each CLI (found, version, signed in), Codex's model
//! catalog, and one turn. The logic is in cs-agent (`cli`, `delegated`).
//!
//! The private instance is not the user-facing local API: own port and
//! token (random, never shown, never saved), started at the first CLI turn
//! and stopped when another provider is chosen. Its tools are an instance
//! of their own over the app (same engine, same clone queue, so the
//! consent rule and the approval dialog are the same).
//!
//! Folders under the app data directory: `assistant-cli/claude`,
//! `assistant-cli/codex` and `assistant-cli/agy` (each CLI's working
//! directory, kept empty; Antigravity CLI's holds its agent's file during a
//! turn),
//! `assistant-cli/run` (0700: a run's private files, deleted after it;
//! opencode's configuration folder of a turn is `run/opencode`),
//! `assistant-cli/opencode-empty` (opencode's configuration folder when it
//! lists its models or deletes a session: nothing in it), and
//! `assistant-cli/opencode-sessions.json` (the opencode sessions the app
//! started and has not deleted yet: ids only).
//!
//! opencode keeps every session in the user's own database. The app's are
//! archived (out of the user's lists) and deleted once their conversation is
//! over: after each opencode turn, every session the app started but the
//! current conversation's and those a project keeps to resume; and all of
//! them but a project's when the app closes. A session left by a crash is
//! still in the file, so the next turn deletes it.

use cs_agent::cli::brain::CliBrain;
use cs_agent::cli::discover::{self, CliStatus};
use cs_agent::cli::{CliKind, models};
use cs_agent::delegated::{McpAccess, TurnBridge, run_delegated_turn, start_private_mcp};
use cs_agent::provider::catalog::ProviderModel;
use cs_agent::{
    AgentConfig, Conversation, EventSink, ProviderConfig, ProviderError, ProviderKind,
    ToolRegistry, TurnInput, TurnReport,
};
use cs_engine::children::ChildRegistry;
use cs_server::{LocalServer, Tools};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// How long a CLI's status is trusted by the settings and the brain lists
/// (a `--version` and a sign-in check per copy found: 0.15 to 0.4 s for a
/// current Claude Code, several seconds for an old copy that is probed
/// before the usable one).
const STATUS_TTL: Duration = Duration::from_secs(60);
/// How long a turn trusts a *usable* status. A turn used to re-probe once
/// the minute above had passed, i.e. before nearly every hands-free request,
/// paying that time before the CLI even started. What would make the copy
/// unusable meanwhile is seen otherwise: a turn failing with a CLI or
/// sign-in error forgets the status (`forget_status_after`), changing the
/// path, installing, and the "check again" actions force a probe, and an
/// unusable status is always probed again.
const TURN_STATUS_TTL: Duration = Duration::from_secs(30 * 60);
/// How long Codex's model catalog is reused.
const CATALOG_TTL: Duration = Duration::from_secs(600);
/// The CLI process's own limit. The turn's deadline (`run_delegated_turn`:
/// 10 min of the CLI's own time, plus the time spent waiting for the user in
/// `ui_ask` / `workflow_answer`) is what normally ends a stuck turn.
const RUN_TIMEOUT: Duration = Duration::from_secs(2 * 60 * 60);

/// A status, for the path it was checked with, and when, with the
/// program file's identity then ([`file_id`]).
type Checked = (Option<String>, CliStatus, Instant, Option<FileId>);

/// A program file's cheap identity: its size and modification time. A copy
/// replaced or updated in place changes it, so a status kept beyond
/// [`STATUS_TTL`] is still about the same program.
type FileId = (u64, std::time::SystemTime);

fn file_id(path: Option<&str>) -> Option<FileId> {
    let m = std::fs::metadata(path?).ok()?;
    Some((m.len(), m.modified().ok()?))
}

/// Whether a kept status answers without probing again: the same configured
/// path, and either younger than [`STATUS_TTL`] or usable, about the same
/// program file and younger than `ttl`. Version and sign-in checks spawn the
/// program (seconds for some), so a settings document rebuilt after each
/// change, or a model switch within one program, must not pay them again.
fn trust_kept(
    same_path: bool,
    usable: bool,
    same_file: bool,
    age: Duration,
    ttl: Duration,
) -> bool {
    same_path && (age < STATUS_TTL || (usable && same_file && age < ttl))
}

/// Managed by Tauri next to the assistant.
pub struct CliBrains {
    pub developer: crate::developer::Developer,
    tools: Tools,
    bridge: Arc<TurnBridge>,
    server: tokio::sync::Mutex<Option<(LocalServer, McpAccess)>>,
    status: Mutex<HashMap<ProviderKind, Checked>>,
    catalogs: Mutex<HashMap<PathBuf, (Value, Instant)>>,
    root: PathBuf,
    home: PathBuf,
    /// Where discovery looks: the whole system, or (tests) only `home`.
    scope: discover::Scope,
    registry: Arc<ChildRegistry>,
    /// Preserve project-owned sessions during opencode cleanup.
    projects: cs_server::projects::ProjectStore,
    /// Known names kept from the CLI's model (`crate::privacy`).
    guard: Option<cs_agent::privacy::NameGuard>,
    /// The opencode sessions the app started and has not deleted yet (kept
    /// in `opencode-sessions.json`).
    opencode_sessions: Arc<Mutex<Vec<String>>>,
    /// Dynamic CLI providers (`agy-cli`, `opencode-cli`) whose model list has
    /// already been probed automatically once in this session.
    models_probed: Mutex<std::collections::HashSet<ProviderKind>>,
}

/// The file of the opencode sessions to delete.
const OPENCODE_SESSIONS: &str = "opencode-sessions.json";

fn load_sessions(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|s| cs_agent::cli::command::check_session(s).is_ok())
        .collect()
}

fn save_sessions(path: &Path, ids: &[String]) {
    let text = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
    if let Err(e) = std::fs::write(path, text) {
        log::warn!("opencode: the list of sessions to delete was not saved: {e}");
    }
}

/// The sessions of `tracked` to delete now: all but `keep`.
fn sessions_to_delete(tracked: &[String], keep: &[String]) -> Vec<String> {
    tracked
        .iter()
        .filter(|s| !keep.contains(s))
        .cloned()
        .collect()
}

fn status_error(kind: CliKind, st: &CliStatus) -> ProviderError {
    match st.problem.as_deref() {
        Some("cli-too-old") => ProviderError::CliTooOld {
            name: kind.name().into(),
            found: st.version.clone().unwrap_or_default(),
            minimum: st.minimum_version.clone(),
            update: kind.update_command().into(),
        },
        Some("cli-untested") => ProviderError::CliUntested {
            name: kind.name().into(),
            found: st.version.clone().unwrap_or_default(),
            tested: kind.tested_series(),
        },
        Some("cli-not-logged-in") => ProviderError::CliNotLoggedIn {
            name: kind.name().into(),
            login: kind.login_command().into(),
        },
        _ => ProviderError::CliNotFound {
            program: kind.program().into(),
        },
    }
}

impl CliBrains {
    pub fn new(
        tools: Tools,
        data_dir: &Path,
        registry: Arc<ChildRegistry>,
        projects: cs_server::projects::ProjectStore,
    ) -> Self {
        let bridge = TurnBridge::new(ToolRegistry::studio(tools.clone()));
        let root = data_dir.join("assistant-cli");
        let opencode_sessions = Arc::new(Mutex::new(load_sessions(&root.join(OPENCODE_SESSIONS))));
        Self {
            developer: crate::developer::Developer::new(data_dir),
            tools,
            bridge,
            server: tokio::sync::Mutex::new(None),
            status: Mutex::new(HashMap::new()),
            catalogs: Mutex::new(HashMap::new()),
            opencode_sessions,
            root,
            home: cs_agent::cli::platform::user_home().unwrap_or_default(),
            scope: discover::Scope::System,
            registry,
            projects,
            guard: None,
            models_probed: Mutex::new(std::collections::HashSet::new()),
        }
    }

    /// Returns `true` the first time this session asks to auto-probe `kind`'s
    /// dynamic model list (prevents repeated retries on offline failures).
    pub(crate) fn take_first_model_probe(&self, kind: ProviderKind) -> bool {
        self.models_probed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(kind)
    }

    /// Home and run directories for isolated tool-less one-shot CLI calls.
    pub(crate) fn draft_dirs(&self) -> (PathBuf, PathBuf) {
        (self.home.clone(), self.root.join("run"))
    }

    /// The CLIs read pseudonyms, never the names the app knows.
    pub fn with_guard(mut self, guard: Option<cs_agent::privacy::NameGuard>) -> Self {
        self.guard = guard;
        self
    }

    /// Another home for discovery, and discovery confined to it (tests:
    /// fake copies of the CLIs in a temporary folder; a real copy on the
    /// machine is never found, so never run).
    #[cfg(test)]
    fn with_home(mut self, home: &Path) -> Self {
        self.home = home.to_path_buf();
        self.scope = discover::Scope::HomeOnly;
        self
    }

    /// The app's child registry: a vendor's sign-in the app runs is
    /// recorded there like a turn, so that it dies with the app.
    pub fn registry(&self) -> Arc<ChildRegistry> {
        self.registry.clone()
    }

    /// Where a vendor's own sign-in screen runs: a folder of the app's
    /// that holds nothing, never the user's home (once signed in, such a
    /// program starts its session in the folder it was started in).
    pub fn sign_in_dir(&self) -> PathBuf {
        self.root.join("sign-in")
    }

    fn workdir(&self, kind: CliKind) -> PathBuf {
        self.root.join(kind.program())
    }

    /// opencode's configuration folder outside a turn: emptied, so that no
    /// file there is read as its configuration.
    fn opencode_empty_dir(&self) -> PathBuf {
        let dir = self.root.join("opencode-empty");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// The sessions projects keep to resume with opencode.
    async fn opencode_kept_by_projects(&self) -> Vec<String> {
        self.projects
            .list()
            .await
            .iter()
            .filter_map(|p| p.session_for(ProviderKind::OpencodeCli.as_str()))
            .map(str::to_string)
            .collect()
    }

    /// Records `current` (the session a turn ran in) and deletes the
    /// app's other opencode sessions but the projects' ones, in the
    /// background. `wait`: done before returning (the app closing).
    async fn clean_opencode_sessions(&self, program: &Path, current: Option<&str>, wait: bool) {
        let file = self.root.join(OPENCODE_SESSIONS);
        let mut keep = self.opencode_kept_by_projects().await;
        let doomed = {
            let mut tracked = self
                .opencode_sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(c) = current.filter(|c| cs_agent::cli::command::check_session(c).is_ok()) {
                if !tracked.iter().any(|t| t == c) {
                    tracked.push(c.to_string());
                    save_sessions(&file, &tracked);
                }
                keep.push(c.to_string());
            }
            sessions_to_delete(&tracked, &keep)
        };
        if doomed.is_empty() {
            return;
        }
        let (program, home, cwd, config) = (
            program.to_path_buf(),
            self.home.clone(),
            self.workdir(CliKind::Opencode),
            self.opencode_empty_dir(),
        );
        let tracked = self.opencode_sessions.clone();
        let job = async move {
            let _ = std::fs::create_dir_all(&cwd);
            let left =
                models::delete_opencode_sessions(&program, &home, &cwd, &config, &doomed, &|k| {
                    std::env::var_os(k)
                })
                .await;
            log::info!(
                "opencode: {} session(s) of the app deleted, {} left to try again",
                doomed.len() - left.len(),
                left.len()
            );
            let mut t = tracked.lock().unwrap_or_else(|e| e.into_inner());
            t.retain(|s| !doomed.contains(s) || left.contains(s));
            save_sessions(&file, &t);
        };
        if wait {
            job.await;
        } else {
            tauri::async_runtime::spawn(job);
        }
    }

    /// The app is closing: its opencode sessions are deleted but those a
    /// project keeps, within `limit`.
    pub async fn close_opencode_sessions(&self, limit: Duration) {
        if self
            .opencode_sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
        {
            return;
        }
        // The copy the turns ran: its status is kept from them.
        let Some(st) = self
            .cached_status(ProviderKind::OpencodeCli)
            .filter(|s| s.usable)
        else {
            return;
        };
        let Some(program) = st.path.map(PathBuf::from) else {
            return;
        };
        if tokio::time::timeout(limit, self.clean_opencode_sessions(&program, None, true))
            .await
            .is_err()
        {
            log::warn!("opencode: the app's sessions were not all deleted before closing");
        }
    }

    /// The status of `kind`'s CLI, checked again when older than a minute,
    /// when the configured path changed, or when `force`.
    pub async fn status(
        &self,
        kind: ProviderKind,
        configured: Option<&str>,
        force: bool,
    ) -> Option<CliStatus> {
        self.status_within(kind, configured, force, TURN_STATUS_TTL)
            .await
    }

    /// [`Self::status`] with the turn's longer trust in a usable status.
    async fn turn_status(
        &self,
        kind: ProviderKind,
        configured: Option<&str>,
        force: bool,
    ) -> Option<CliStatus> {
        self.status_within(kind, configured, force, TURN_STATUS_TTL)
            .await
    }

    /// A turn failed in a way the status may explain (the program gone,
    /// signed out, too old): the next turn probes again.
    fn forget_status_after(&self, kind: ProviderKind, report: &TurnReport) {
        let stale = report.error.as_ref().is_some_and(|e| {
            matches!(
                e.kind.as_str(),
                "cli-not-found" | "cli-not-logged-in" | "cli-too-old" | "cli-untested" | "auth"
            )
        });
        if stale {
            self.status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&kind);
        }
    }

    async fn status_within(
        &self,
        kind: ProviderKind,
        configured: Option<&str>,
        force: bool,
        ttl: Duration,
    ) -> Option<CliStatus> {
        let cli = CliKind::from_provider(kind)?;
        let configured = configured
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(String::from);
        if !force {
            let kept = self
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&kind)
                .cloned();
            if let Some((path, st, at, id)) = kept
                && trust_kept(
                    path == configured,
                    st.usable,
                    id.is_some() && id == file_id(st.path.as_deref()),
                    at.elapsed(),
                    ttl,
                )
            {
                return Some(st);
            }
        }
        let cwd = self.workdir(cli);
        let _ = std::fs::create_dir_all(&cwd);
        // Boxed: discovery spawns several programs and stays off the turn's
        // own future.
        let st = Box::pin(discover::probe_in(
            cli,
            configured.as_deref(),
            &self.home,
            &cwd,
            self.scope,
        ))
        .await;
        log::info!(
            "assistant: {} {} at {} (usable: {})",
            cli.name(),
            st.version.as_deref().unwrap_or("?"),
            st.path.as_deref().unwrap_or("(not found)"),
            st.usable
        );
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                kind,
                (
                    configured,
                    st.clone(),
                    Instant::now(),
                    file_id(st.path.as_deref()),
                ),
            );
        Some(st)
    }

    /// The last known status, without checking (for building DTOs).
    pub fn cached_status(&self, kind: ProviderKind) -> Option<CliStatus> {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&kind)
            .map(|(_, s, _, _)| s.clone())
    }

    /// Non-interactive quota check for Antigravity CLI (`agy usage`).
    /// Never runs interactively and returns `None` if unavailable or unparseable.
    pub async fn check_agy_quota(
        &self,
        configured: Option<&str>,
    ) -> Option<cs_server::quota::QuotaSnapshot> {
        let st = self
            .status(ProviderKind::AgyCli, configured, false)
            .await
            .filter(|s| s.usable)?;
        let program = PathBuf::from(st.path?);
        if self.scope == discover::Scope::HomeOnly && !program.starts_with(&self.home) {
            return None;
        }
        let cwd = self.workdir(CliKind::Agy);
        let _ = std::fs::create_dir_all(&cwd);
        cs_agent::cli::quota::check_agy_usage(&program, &self.home, &cwd, &|k| std::env::var_os(k))
            .await
    }

    async fn codex_catalog(&self, program: &Path, force: bool) -> Result<Value, ProviderError> {
        if !force
            && let Some((v, at)) = self
                .catalogs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(program)
            && at.elapsed() < CATALOG_TTL
        {
            return Ok(v.clone());
        }
        let cwd = self.workdir(CliKind::Codex);
        let _ = std::fs::create_dir_all(&cwd);
        let v = models::fetch_codex_catalog(program, &self.home, &cwd, &|k| std::env::var_os(k))
            .await?;
        self.catalogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(program.to_path_buf(), (v.clone(), Instant::now()));
        Ok(v)
    }

    /// A chooser uses the cached runtime catalog or the offline copy bundled with Codex.
    pub(crate) async fn chooser_models(&self, program: &Path) -> Vec<ProviderModel> {
        if let Some((catalog, _)) = self
            .catalogs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(program)
        {
            return models::codex_models(catalog);
        }
        models::read_codex_catalog(
            program,
            &self.home,
            &self.workdir(CliKind::Codex),
            &|k| std::env::var_os(k),
            true,
        )
        .await
        .map(|v| models::codex_models(&v))
        .unwrap_or_default()
    }

    pub(crate) fn codex_default_model(&self) -> Option<String> {
        let path = self.cached_status(ProviderKind::CodexCli)?.path?;
        let catalogs = self.catalogs.lock().unwrap_or_else(|e| e.into_inner());
        models::codex_models(&catalogs.get(Path::new(&path))?.0)
            .first()
            .map(|m| m.id.clone())
    }

    /// The models a CLI offers: Codex's catalog; for Claude Code, which
    /// cannot list its models, the app's table of them.
    pub async fn models(
        &self,
        kind: ProviderKind,
        configured: Option<&str>,
        refresh: bool,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        let Some(cli) = CliKind::from_provider(kind) else {
            return Ok(vec![]);
        };
        let st = self
            .status(kind, configured, refresh)
            .await
            .ok_or_else(|| ProviderError::NotConfigured("not a CLI provider".into()))?;
        let Some(path) = st.path.as_deref().filter(|_| st.installed) else {
            return Err(status_error(cli, &st));
        };
        match cli {
            // It cannot list them: the app's table (`cli::models`).
            CliKind::Claude => Ok(models::claude_code_models()),
            CliKind::Codex => Ok(models::codex_models(
                &self.codex_catalog(Path::new(path), refresh).await?,
            )),
            // The models of the providers the user connected in it, in its
            // own order.
            CliKind::Opencode => {
                let cwd = self.workdir(cli);
                let _ = std::fs::create_dir_all(&cwd);
                models::fetch_opencode_models(
                    Path::new(path),
                    &self.home,
                    &cwd,
                    &self.opencode_empty_dir(),
                    &|k| std::env::var_os(k),
                )
                .await
            }
            // The account's own list, asked from the program.
            CliKind::Agy => {
                let cwd = self.workdir(cli);
                let _ = std::fs::create_dir_all(&cwd);
                models::fetch_agy_models(Path::new(path), &self.home, &cwd, &|k| {
                    std::env::var_os(k)
                })
                .await
            }
        }
    }

    /// The private MCP instance, started if needed (or restarted if it
    /// stopped).
    async fn mcp(&self) -> Result<McpAccess, ProviderError> {
        let mut slot = self.server.lock().await;
        if let Some((s, access)) = slot.as_ref()
            && s.is_running()
        {
            return Ok(access.clone());
        }
        if let Some((s, _)) = slot.take() {
            s.stop().await;
        }
        let (server, access) = start_private_mcp(self.tools.clone(), self.bridge.clone())
            .await
            .map_err(|e| {
                ProviderError::Local(format!(
                    "Clone Studio's tools could not be served to the CLI: {e}"
                ))
            })?;
        log::info!("assistant: private MCP instance started for the CLI provider");
        *slot = Some((server, access.clone()));
        Ok(access)
    }

    /// Stops the private instance (another provider was chosen).
    pub async fn stop_mcp(&self) {
        if let Some((s, _)) = self.server.lock().await.take() {
            s.stop().await;
            log::info!("assistant: private MCP instance stopped");
        }
    }

    /// Runs one turn with `cfg` (a CLI provider). `Err`: nothing ran (not
    /// CLI missing, signed out, too old, no model).
    pub async fn run_turn(
        &self,
        cfg: &ProviderConfig,
        configured: Option<&str>,
        conv: &mut Conversation,
        mut input: TurnInput,
        emit: EventSink,
        cancel: &CancellationToken,
    ) -> Result<TurnReport, ProviderError> {
        let cli = CliKind::from_provider(cfg.kind)
            .ok_or_else(|| ProviderError::NotConfigured("not a CLI provider".into()))?;
        let workspace = if cli == CliKind::Codex {
            self.developer.workspace.lock().await.clone()
        } else {
            None
        };
        let mut coding_conversation = if let Some(ws) = &workspace {
            let access = ws
                .conversation
                .try_lock()
                .map_err(|_| ProviderError::Local("The developer worktree is busy.".into()))?;
            if ws.cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            ws.validate().map_err(ProviderError::Local)?;
            input.system_prompt = format!(
                "You are the user's coding assistant in Clone Studio developer mode. You can edit your own application's source: this is Clone Studio's source code. The user selected the repository shared with their editor at {} on branch {}. Preserve existing staged, unstaged and untracked work while making the requested edits there. Follow the repository's AGENTS.md. Answer in the user's language. The user can build and run the native preview in Assistant settings. Do not claim a build or launch unless verified.",
                ws.path.display(),
                ws.branch
            );
            input.web = false;
            Some(access)
        } else {
            None
        };
        let prepare = async {
            let mut st = self.turn_status(cfg.kind, configured, false).await;
            if !st.as_ref().is_some_and(|s| s.usable) {
                // The user may have just signed in or installed it.
                st = self.turn_status(cfg.kind, configured, true).await;
            }
            let st = st.ok_or_else(|| ProviderError::NotConfigured("not a CLI provider".into()))?;
            if !st.usable {
                return Err(status_error(cli, &st));
            }
            let program = PathBuf::from(st.path.clone().unwrap_or_default());
            // Confined discovery (tests) runs only what is under its home:
            // checked again here, before the turn's program is spawned.
            if self.scope == discover::Scope::HomeOnly && !program.starts_with(&self.home) {
                return Err(ProviderError::Local(format!(
                    "{} is outside the discovery home; not run",
                    program.display()
                )));
            }
            let chosen = Some(cfg.model.trim())
                .filter(|m| !m.is_empty())
                .map(String::from);
            let (catalog, model) = match cli {
                // No model chosen: Antigravity CLI's own default.
                CliKind::Claude | CliKind::Agy => (None, chosen),
                // No model chosen: the first it lists.
                CliKind::Opencode => {
                    let m = match chosen {
                        Some(m) => Some(m),
                        None => self
                            .models(cfg.kind, configured, false)
                            .await?
                            .first()
                            .map(|m| m.id.clone()),
                    };
                    (None, m)
                }
                CliKind::Codex => {
                    let c = self.codex_catalog(&program, false).await?;
                    let m =
                        chosen.or_else(|| models::codex_models(&c).first().map(|m| m.id.clone()));
                    (Some(c), m)
                }
            };
            Ok((program, catalog, model))
        };
        let (program, catalog, model) = tokio::select! {
            biased;
            _ = async { match &workspace {Some(ws)=>ws.cancel.cancelled().await,None=>std::future::pending().await} } => return Err(ProviderError::Cancelled),
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            prepared = prepare => prepared?,
        };
        let effort = cfg
            .effort
            .clone()
            .or_else(|| models::default_effort(cli).map(String::from));
        let mcp = if workspace.is_some() {
            self.stop_mcp().await;
            McpAccess {
                url: String::new(),
                token: String::new(),
            }
        } else {
            self.mcp().await?
        };
        let brain = CliBrain {
            kind: cli,
            program,
            model,
            effort,
            home: self.home.clone(),
            developer: workspace.is_some(),
            cwd: workspace
                .as_ref()
                .map(|w| w.path.clone())
                .unwrap_or_else(|| self.workdir(cli)),
            run_dir: self.root.join("run"),
            codex_catalog: catalog,
            registry: Some(self.registry.clone()),
            timeout: RUN_TIMEOUT,
            env: Arc::new(|k| std::env::var_os(k)),
        };
        let turn_cancel = cancel.child_token();
        let config = AgentConfig::default();
        // In a block: the turn's borrow of the conversation ends with it.
        let guarded = self.guard.as_ref().map(|g| g.brain(&brain));
        let turn_brain: &dyn cs_agent::DelegatedBrain = match &guarded {
            Some(g) => g,
            None => &brain,
        };
        let report = {
            let call = run_delegated_turn(
                turn_brain,
                &self.bridge,
                &mcp,
                &config,
                coding_conversation.as_deref_mut().unwrap_or(conv),
                input,
                emit,
                &turn_cancel,
            );
            tokio::pin!(call);
            if let Some(ws) = &workspace {
                tokio::select! {
                    report=&mut call => report,
                    _=ws.cancel.cancelled()=>{ turn_cancel.cancel(); call.await }
                }
            } else {
                call.await
            }
        };
        self.forget_status_after(cfg.kind, &report);
        if cli == CliKind::Opencode {
            let current = conv.delegated.as_ref().map(|d| d.session.clone());
            self.clean_opencode_sessions(&brain.program, current.as_deref(), false)
                .await;
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use cs_agent::{PromptLanguage, TurnOutcome};
    use cs_engine::stt::registry::STT_MODELS;
    use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
    use cs_server::clone_queue::{CloneQueue, Notify};
    use cs_server::{AgentCloneQueue, ApiResult, Generated, Studio};

    #[test]
    fn a_kept_status_is_trusted_while_the_program_file_is_the_same() {
        let min = Duration::from_secs(60);
        // Young: trusted whatever it says.
        assert!(trust_kept(true, false, false, min / 2, TURN_STATUS_TTL));
        // Older than the minute: a usable status of the same file is kept.
        assert!(trust_kept(true, true, true, min * 5, TURN_STATUS_TTL));
        // The file changed (updated, replaced), or the status was unusable,
        // or the path set changed: probed again.
        assert!(!trust_kept(true, true, false, min * 5, TURN_STATUS_TTL));
        assert!(!trust_kept(true, false, true, min * 5, TURN_STATUS_TTL));
        assert!(!trust_kept(false, true, true, min / 2, TURN_STATUS_TTL));
        // Past the long trust: probed again.
        assert!(!trust_kept(
            true,
            true,
            true,
            TURN_STATUS_TTL * 2,
            TURN_STATUS_TTL
        ));
    }

    #[test]
    fn a_program_file_rewritten_has_another_identity() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("prog");
        std::fs::write(&p, b"one").unwrap();
        let path = p.to_string_lossy().to_string();
        let a = file_id(Some(&path));
        assert!(a.is_some());
        assert_eq!(a, file_id(Some(&path)));
        std::fs::write(&p, b"a longer program").unwrap();
        assert_ne!(a, file_id(Some(&path)));
        assert_eq!(file_id(None), None);
        assert_eq!(file_id(Some("")), None);
    }

    /// The stack tokio gives its threads by default, which overflowed.
    const TOKIO_DEFAULT_STACK: usize = 2 * 1024 * 1024;
    const AGENT_TESTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../crates/agent/tests");

    struct NoStudio;

    #[async_trait]
    impl Studio for NoStudio {
        async fn voices(&self) -> Vec<VoiceMeta> {
            vec![]
        }
        async fn models(&self) -> Vec<ModelInfo> {
            ModelId::BUILT_IN.map(|m| ModelInfo::new(m, true)).to_vec()
        }
        async fn stt_models(&self) -> Vec<SttModelInfo> {
            vec![SttModelInfo::new(&STT_MODELS[0], true, true)]
        }
        async fn last_voice_id(&self) -> Option<String> {
            None
        }
        async fn generate(&self, _: &str, _: &str) -> ApiResult<Generated> {
            unreachable!("the scripted turn speaks through no tool")
        }
        async fn transcribe(&self, _: Vec<f32>, _: Option<String>) -> ApiResult<Transcription> {
            unreachable!("the scripted turn transcribes nothing")
        }
    }

    /// Four copies of Claude Code in search order, each logging its run in
    /// `runs`: one that does not run, one too old, one signed out, then the
    /// usable one (the fake CLI of cs-agent's tests, recording to `record`).
    /// `None`: they cannot be made here (Windows without a `python.exe`).
    #[cfg(unix)]
    fn fake_copies(home: &Path, runs: &Path, record: &Path) -> Option<()> {
        use std::os::unix::fs::PermissionsExt;
        let script = |path: &Path, body: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let log_run = format!("echo \"$0 $*\" >> '{}'\n", runs.display());
        script(
            &home.join(".local/bin/claude"),
            &format!("{log_run}echo 'Error: spawn claude ENOENT' >&2\nexit 1\n"),
        );
        script(
            &home.join(".claude/local/claude"),
            &format!("{log_run}echo '2.0.32 (Claude Code)'\n"),
        );
        script(
            &home.join(".nvm/versions/node/v24.14.1/bin/claude"),
            &format!(
                "{log_run}if [ \"$1\" = --version ]; then echo '9.9.9 (Claude Code)'; exit 0; fi\n\
                 echo '{{\"loggedIn\": false, \"authMethod\": \"none\"}}'\n"
            ),
        );
        script(
            &home.join(".npm-global/bin/claude"),
            &format!(
                "{log_run}exec python3 -I '{AGENT_TESTS}/fake_cli.py' claude 9.9.9 \
                 '{AGENT_TESTS}/fixtures/cli/claude_text.jsonl' '{}' \
                 '{AGENT_TESTS}/fixtures/cli/codex_models.json' \"$@\"\n",
                record.display()
            ),
        );
        Some(())
    }

    /// Windows: `.cmd` and `.bat` shims (as npm writes) running Python, in
    /// the first two folders of the search (confined to the temporary home
    /// by `with_home`: a real copy on the machine is never a candidate). In
    /// each folder `.cmd` is tried before `.bat`. A shim is the one line the
    /// launcher accepts (`cli::launch`), so each script logs its own run.
    #[cfg(windows)]
    fn fake_copies(home: &Path, runs: &Path, record: &Path) -> Option<()> {
        let python = std::env::var_os("CLONE_STUDIO_TEST_PYTHON")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::split_paths(&std::env::var_os("PATH")?)
                    // The Store's stub opens the Store instead of running.
                    .filter(|d| !d.to_string_lossy().contains("WindowsApps"))
                    .map(|d| d.join("python.exe"))
                    .find(|p| p.is_file())
            })?;
        let scripts = home.join("fake-scripts");
        std::fs::create_dir_all(&scripts).unwrap();
        let copy = |shim: &Path, name: &str, action: &str| {
            let py = scripts.join(format!("{name}.py"));
            std::fs::write(
                &py,
                format!(
                    "import sys\nopen(r'{r}', 'a').write('{name} ' + ' '.join(sys.argv[1:]) + '\\n')\n{action}",
                    r = runs.display(),
                ),
            )
            .unwrap();
            std::fs::create_dir_all(shim.parent().unwrap()).unwrap();
            std::fs::write(
                shim,
                format!(
                    "@\"{p}\" -I \"{py}\" %*\r\n",
                    p = python.display(),
                    py = py.display(),
                ),
            )
            .unwrap();
        };
        copy(
            &home.join(r".local\bin\claude.cmd"),
            "broken",
            "import sys\nsys.stderr.write('Error: spawn claude ENOENT\\n')\nsys.exit(1)\n",
        );
        copy(
            &home.join(r".local\bin\claude.bat"),
            "old",
            "print('2.0.32 (Claude Code)')\n",
        );
        copy(
            &home.join(r".claude\local\claude.cmd"),
            "signed_out",
            "import sys\nif sys.argv[1:2] == ['--version']:\n    print('9.9.9 (Claude Code)'); sys.exit(0)\n\
             print('{\"loggedIn\": false, \"authMethod\": \"none\"}')\n",
        );
        let usable = format!(
            "import runpy, sys\nsys.argv = [r'{t}/fake_cli.py', 'claude', '9.9.9', \
             r'{t}/fixtures/cli/claude_text.jsonl', r'{rec}', \
             r'{t}/fixtures/cli/codex_models.json'] + sys.argv[1:]\n\
             runpy.run_path(sys.argv[0], run_name='__main__')\n",
            t = AGENT_TESTS,
            rec = record.display(),
        );
        copy(&home.join(r".claude\local\claude.bat"), "usable", &usable);
        Some(())
    }

    /// The path of the crash (a CLI turn: status, discovery over several
    /// copies, each run for its version and sign-in, then the delegated
    /// turn through the private MCP instance), polled on a thread with
    /// tokio's default 2 MiB stack, as a worker polls it. In a debug build
    /// (`cargo test`) this is where the frames are largest. Also: the next
    /// turn does not probe again (the usable status is kept).
    #[test]
    fn a_cli_turn_with_several_copies_fits_a_default_tokio_stack() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let runs = dir.path().join("runs.log");
        let record = dir.path().join("record.json");
        if fake_copies(&home, &runs, &record).is_none() {
            eprintln!("skipped: no python.exe for the fake CLI");
            return;
        }
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let notify: Notify = Arc::new(|_| {});
        let queue = Arc::new(CloneQueue::new(data.join("clone-requests"), notify));
        let tools = Tools::new(Arc::new(NoStudio), None, AgentCloneQueue::new(queue));
        let registry = Arc::new(ChildRegistry::new(data.join("run/children.json")));
        let brains = CliBrains::new(
            tools,
            &data,
            registry,
            cs_server::projects::ProjectStore::new(&data),
        )
        .with_home(&home);
        let cfg = ProviderConfig {
            kind: ProviderKind::ClaudeCli,
            model: "sonnet".into(),
            effort: Some("low".into()),
            api_key: None,
            base_url: None,
            vision: false,
        };
        let input = || TurnInput {
            user_text: "Réponds juste: ok".into(),
            system_prompt: "Tu es l'assistant vocal de Clone Studio.".into(),
            language: PromptLanguage::French,
            speech: None,
            web: false,
            images: Vec::new(),
            app_state: None,
        };
        let probes = move || {
            std::fs::read_to_string(&runs)
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains("--version"))
                .count()
        };
        let turn = std::thread::Builder::new()
            .name("small-stack".into())
            .stack_size(TOKIO_DEFAULT_STACK)
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
                    let mut conv = Conversation::new();
                    let cancel = CancellationToken::new();
                    let mut reports = Vec::new();
                    let mut probed = Vec::new();
                    for _ in 0..2 {
                        let report = brains
                            .run_turn(&cfg, None, &mut conv, input(), Arc::new(|_| {}), &cancel)
                            .await
                            .map_err(|e| e.to_string());
                        reports.push(report);
                        probed.push(probes());
                    }
                    brains.stop_mcp().await;
                    let used = brains
                        .cached_status(ProviderKind::ClaudeCli)
                        .and_then(|s| s.path);
                    (reports, probed, used)
                })
            })
            .unwrap()
            .join()
            .expect("the turn ran to its end on a 2 MiB stack");
        let (reports, probed, used) = turn;
        // The copy the turns ran is the usable fake, inside the temporary
        // home (discovery is confined to it: `with_home`).
        let used = PathBuf::from(used.expect("a copy was chosen"));
        assert!(used.starts_with(&home), "{}", used.display());
        let fake = if cfg!(windows) {
            home.join(r".claude\local\claude.bat")
        } else {
            home.join(".npm-global/bin/claude")
        };
        assert_eq!(
            used.components().collect::<PathBuf>(),
            fake.components().collect::<PathBuf>()
        );
        for r in reports {
            let r = r.expect("a usable copy was found");
            assert_eq!(
                (r.outcome, r.answer.as_str()),
                (TurnOutcome::Complete, "ok"),
                "{:?}",
                r.error
            );
        }
        // The fake answered (it records each run), not a real copy found
        // further along the PATH.
        assert!(record.exists(), "the fake CLI did not run");
        assert_eq!(
            probed,
            [4, 4],
            "every copy asked its version once, then the status kept"
        );
    }
}
