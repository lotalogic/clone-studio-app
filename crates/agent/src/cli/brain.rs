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

//! [`DelegatedBrain`] over a vendor CLI: writes the run's private files,
//! builds the restricted command ([`super::command`]), runs it
//! ([`super::process`]), turns its stream into events
//! ([`super::stream`]), and stops it at the first sign of anything outside
//! Clone Studio's tools.

use async_trait::async_trait;
use serde_json::Value;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::command::{self, RunFiles, TurnArgs};
use super::process::{self, Spawn, Verdict};
use super::stream::{CliEvent, Parser, exit_error};
use super::{CliKind, models};
use crate::delegated::{DelegatedBrain, DelegatedEvent, DelegatedRequest, DelegatedResponse};
use crate::provider::{ProviderError, ProviderKind, Usage};
use cs_engine::children::ChildRegistry;

/// Reads a variable of the app's environment (injected in tests).
pub type EnvFn = Arc<dyn Fn(&str) -> Option<OsString> + Send + Sync>;

/// One configured CLI.
pub struct CliBrain {
    pub kind: CliKind,
    /// The program, as found by `discover::locate`.
    pub program: PathBuf,
    /// `None`: the CLI's default (Claude); Codex always has one.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub home: PathBuf,
    /// An empty folder of the app's: the CLI's working directory.
    pub cwd: PathBuf,
    pub developer: bool,
    /// A private folder of the app's for the run's files (0700).
    pub run_dir: PathBuf,
    /// Codex: its model catalog (`codex debug models`), required.
    pub codex_catalog: Option<Value>,
    pub registry: Option<Arc<ChildRegistry>>,
    /// Longest run of one turn.
    pub timeout: Duration,
    pub env: EnvFn,
}

/// Removes the run's private files, whatever happens.
struct Cleanup(Vec<PathBuf>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The run's folder, 0700 on Unix. On Windows it keeps the permissions it
/// inherits: under the user's profile, readable by the user and the system
/// only.
pub(super) fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

impl CliBrain {
    /// The command of one turn (and the files it reads, written).
    fn prepare(&self, req: &DelegatedRequest<'_>) -> Result<(Spawn, Cleanup), ProviderError> {
        let io =
            |e: std::io::Error| ProviderError::Local(format!("Could not prepare the run: {e}"));
        private_dir(&self.run_dir).map_err(io)?;
        std::fs::create_dir_all(&self.cwd).map_err(io)?;
        let files = RunFiles::in_dir(&self.run_dir);
        let cleanup = Cleanup(files.all().iter().map(|p| p.to_path_buf()).collect());
        match self.kind {
            CliKind::Claude => {
                command::write_private(&files.system_prompt, req.system).map_err(io)?;
                command::write_private(
                    &files.mcp_config,
                    &command::claude_mcp_config(&req.mcp.url),
                )
                .map_err(io)?;
            }
            CliKind::Codex => {
                let raw = self.codex_catalog.as_ref().ok_or_else(|| {
                    ProviderError::Local("Codex's model list could not be read.".into())
                })?;
                let model = self.model.as_deref().unwrap_or_default();
                if !models::codex_has_model(raw, model) {
                    // The restrictions are applied through the catalog: a
                    // model outside it would run with Codex's defaults.
                    return Err(ProviderError::ModelNotFound(format!(
                        "{model:?} is not in Codex's model list"
                    )));
                }
                // Codex still offers its own MCP resource readers (0.172.0):
                // the model is told plainly there is nothing to list.
                let system = format!(
                    "{}\n\n{}",
                    req.system,
                    crate::lang::line("cli.tools_only", &[])
                );
                let mut patched = command::codex_catalog(raw, &system)?;
                if self.developer {
                    for model in patched["models"].as_array_mut().expect("validated catalog") {
                        model["apply_patch_tool_type"] = "freeform".into();
                    }
                }
                command::write_private(&files.codex_catalog, &patched.to_string()).map_err(io)?;
            }
            CliKind::Opencode => {
                let agents = files
                    .opencode_agent
                    .parent()
                    .expect("the agent file is inside its folder");
                // The folder is the run's alone: whatever else lies in it
                // (a rule file, a plugin, a command) would be read as
                // opencode's global configuration.
                let _ = std::fs::remove_dir_all(&files.opencode_dir);
                private_dir(agents).map_err(io)?;
                command::write_private(
                    &files.opencode_config,
                    &command::opencode_config(&req.mcp.url),
                )
                .map_err(io)?;
                command::write_private(&files.opencode_agent, &command::opencode_agent(req.system))
                    .map_err(io)?;
            }
            // Its turn is not a command line and an output to parse
            // (`run`): nothing to prepare here.
            CliKind::Agy => {
                return Err(ProviderError::Local(
                    "Antigravity CLI runs through its protocol server.".into(),
                ));
            }
        }
        let turn = TurnArgs {
            kind: self.kind,
            model: self.model.as_deref().filter(|m| !m.is_empty()),
            effort: self.effort.as_deref(),
            resume: req.resume,
            mcp_url: &req.mcp.url,
            files: &files,
            web: req.web,
            images: req.images,
        };
        let args = if self.developer && self.kind == CliKind::Codex {
            command::codex_args(&turn, true)?
        } else {
            command::args(&turn)?
        };
        // Debug builds with the self-test's fake API only; unchanged otherwise.
        let args = command::with_test_config(self.kind, args, &|k| (self.env)(k));
        let mut env = command::environment(
            self.kind,
            &self.program,
            &self.home,
            &|k| (self.env)(k),
            (!self.developer).then_some(req.mcp.token.as_str()),
        );
        if self.kind == CliKind::Opencode {
            env.extend(command::opencode_environment(
                &files.opencode_dir,
                Some(&files.opencode_config),
            ));
        }
        Ok((
            Spawn {
                program: self.program.clone(),
                args,
                env,
                cwd: self.cwd.clone(),
                stdin: Some(if req.images.is_empty() || self.kind != CliKind::Claude {
                    req.user_text.to_string()
                } else {
                    command::claude_stream_input(req.user_text, req.images)
                }),
            },
            cleanup,
        ))
    }
}

#[async_trait]
impl DelegatedBrain for CliBrain {
    fn kind(&self) -> ProviderKind {
        self.kind.provider()
    }

    fn sees_images(&self) -> bool {
        // Developer mode is a coding session: no pastes there. Antigravity
        // CLI's image blocks and opencode's attachments were not tried.
        !self.developer && !matches!(self.kind, CliKind::Agy | CliKind::Opencode)
    }

    fn model(&self) -> &str {
        self.model.as_deref().unwrap_or_default()
    }

    async fn run(
        &self,
        req: &DelegatedRequest<'_>,
        on_event: &(dyn Fn(DelegatedEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<DelegatedResponse, ProviderError> {
        if self.kind == CliKind::Agy {
            return super::acp::run_turn(self, req, on_event, cancel).await;
        }
        let (spawn, _cleanup) = self.prepare(req)?;
        let kind = self.kind;
        let mut parser = Parser::new(kind, req.web);
        if self.developer {
            parser.allow_workspace_edits();
        }
        let mut session: Option<String> = None;
        let mut usage: Option<(Usage, bool)> = None;
        let mut done: Option<Option<String>> = None;
        let label = match kind {
            CliKind::Claude => "claude-cli",
            CliKind::Codex => "codex-cli",
            CliKind::Agy => "agy-cli",
            CliKind::Opencode => "opencode-cli",
        };
        let on_line = |line: &str| {
            for ev in parser.line(line) {
                match ev {
                    CliEvent::Session(id) => {
                        if command::check_session(&id).is_ok() && session.as_deref() != Some(&id) {
                            session = Some(id.clone());
                            on_event(DelegatedEvent::Session(id));
                        }
                    }
                    CliEvent::Init { mcp_connected, .. } => {
                        if !mcp_connected {
                            return Verdict::Abort(ProviderError::Local(
                                "Claude Code could not connect to Clone Studio's tools.".into(),
                            ));
                        }
                    }
                    CliEvent::Text(t) => on_event(DelegatedEvent::Text(t)),
                    CliEvent::ToolUse { .. } => {}
                    CliEvent::WebTool(_) => {
                        on_event(DelegatedEvent::ServerTool("web_search".into()))
                    }
                    CliEvent::Sources(s) => on_event(DelegatedEvent::Sources(s)),
                    CliEvent::Violation(why) => {
                        log::warn!("assistant (CLI): stopped: {why}");
                        return Verdict::Abort(ProviderError::CliUnsafe(why));
                    }
                    CliEvent::Usage {
                        usage: u,
                        cumulative,
                    } => usage = Some((u, cumulative)),
                    CliEvent::Notice(n) => on_event(DelegatedEvent::Notice(n)),
                    CliEvent::Done { text } => done = Some(text),
                    CliEvent::Failed(e) => return Verdict::Abort(e),
                }
            }
            Verdict::Continue
        };
        let exit = process::stream(
            &spawn,
            self.registry.as_ref(),
            label,
            on_line,
            cancel,
            self.timeout,
        )
        .await?;
        let Some(text) = done else {
            let error = exit_error(kind, exit.code, &exit.stderr);
            if let Some(info) = parser.quota_notice()
                && matches!(
                    error,
                    ProviderError::QuotaExceeded(_)
                        | ProviderError::Local(_)
                        | ProviderError::RateLimited { .. }
                )
            {
                return Err(ProviderError::QuotaExceeded(info.to_owned()));
            }
            return Err(error);
        };
        Ok(DelegatedResponse {
            text: text.unwrap_or_default(),
            session,
            usage: usage.map(|(u, _)| u),
            usage_cumulative: usage.is_some_and(|(_, c)| c),
        })
    }
}
