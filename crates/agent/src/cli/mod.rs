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

//! Delegated agents: the vendors' own command-line agents, run in their
//! non-interactive mode on the user's subscription login (no API key in
//! Clone Studio), as the assistant's brain.
//!
//! | Kind | Program | Run | Stream |
//! |---|---|---|---|
//! | `claude-cli` | Claude Code (`claude`) | `claude -p`, one process per turn, `--resume <session>` | `--output-format stream-json --include-partial-messages` |
//! | `codex-cli` | OpenAI Codex (`codex`) | `codex exec`, one process per turn, `exec resume <thread>` | `--json` (JSONL items) |
//! | `agy-cli` | Antigravity CLI (`agy`) | `agy acp`, one process per turn, `session/resume` | Agent Client Protocol (JSON-RPC lines on stdio, both ways) |
//! | `opencode-cli` | opencode (`opencode`) | `opencode run --standalone`, one process per turn, `--session <id>` | `--format json` (JSONL parts) |
//!
//! These programs are coding agents: they can run shell commands, edit
//! files and browse. Here they must only reach Clone Studio's tools, which
//! they call over MCP on a private instance of the local server (own port
//! and token, see `crate::delegated`). How each restriction is enforced
//! (every flag verified against the installed versions) is in
//! [`command`]; `cs-agent/README.md` has the table.
//!
//! - [`catalog`]: declarative JSON table (`cli-installers.json`) of vendor
//!   CLIs, per-OS install methods and per-platform binary directories.
//! - [`discover`]: finding the program (Finder's PATH is not the shell's),
//!   its version, whether it is signed in.
//! - [`command`]: the command line, environment and private files of a run.
//! - [`stream`]: parsing the output into common events, typed errors.
//! - [`process`]: spawning, streaming, cancelling (process group; a Job
//!   Object on Windows), timeouts.
//! - [`launch`]: on Windows, running an npm `.cmd` shim through its target.
//! - [`platform`]: program names, the home folder, the registry PATH.
//! - [`models`]: the models and effort levels each CLI offers.
//! - [`signin`]: a vendor's own sign-in run by the app (link, codes).
//! - [`brain`]: the [`crate::delegated::DelegatedBrain`] over all of that.
//! - [`acp`]: the Agent Client Protocol client (Antigravity CLI): the
//!   restricted agent it runs, the permission answers, the turn.
//! - [`screen`]: a terminal's text screen rebuilt from the bytes a program
//!   writes, and what can be read on it (numbered choices, links).
//! - [`mirror`]: a vendor program's own sign-in screen as the sign-in step
//!   shows it, and the user's controls on it.
//! - [`pty`]: a program run in a pseudo-terminal, its screen mirrored and
//!   keys sent to it (the sign-in step).

pub mod acp;
pub mod brain;
pub mod catalog;
pub mod code_watch;
pub mod command;
pub mod discover;
pub mod install;
#[cfg(windows)]
mod job;
pub mod launch;
pub mod mirror;
pub mod models;
pub mod platform;
pub mod process;
pub mod pty;
pub mod quota;
pub mod screen;
pub mod signin;
pub mod stream;

use crate::provider::ProviderKind;

/// The MCP server's name in the CLIs' configuration: Claude Code calls its
/// tools `mcp__clone-studio__<tool>`, Codex reports `server: clone-studio`.
pub const MCP_SERVER_NAME: &str = "clone-studio";

/// The environment variable that carries the private MCP token to the CLI
/// (never the command line, which other processes can read with `ps`).
pub const TOKEN_ENV: &str = "CLONE_STUDIO_MCP_TOKEN";

/// `x.y.z`, compared numerically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// The first `x.y.z` in `s` ("2.1.330 (Claude Code)", "codex-cli 0.163.0").
    pub fn find(s: &str) -> Option<Self> {
        s.split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|w| {
                let mut it = w.split('.').map(|p| p.parse::<u32>().ok());
                Some(Version(it.next()??, it.next()??, it.next()??))
            })
            .next()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// Which vendor CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliKind {
    Claude,
    Codex,
    /// Antigravity CLI, through `agy acp` ([`acp`]).
    Agy,
    /// opencode, through `opencode run` with a configuration of the app's.
    Opencode,
}

impl CliKind {
    pub fn from_provider(k: ProviderKind) -> Option<Self> {
        match k {
            ProviderKind::ClaudeCli => Some(Self::Claude),
            ProviderKind::CodexCli => Some(Self::Codex),
            ProviderKind::AgyCli => Some(Self::Agy),
            ProviderKind::OpencodeCli => Some(Self::Opencode),
            _ => None,
        }
    }

    pub fn provider(self) -> ProviderKind {
        match self {
            Self::Claude => ProviderKind::ClaudeCli,
            Self::Codex => ProviderKind::CodexCli,
            Self::Agy => ProviderKind::AgyCli,
            Self::Opencode => ProviderKind::OpencodeCli,
        }
    }

    /// The command's name.
    pub fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Agy => "agy",
            Self::Opencode => "opencode",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Agy => "Antigravity CLI",
            Self::Opencode => "opencode",
        }
    }

    /// What the user runs in a terminal to sign in (from each CLI's help).
    pub fn login_command(self) -> &'static str {
        match self {
            Self::Claude => "claude auth login",
            Self::Codex => "codex login",
            Self::Agy => "agy acp --login",
            Self::Opencode => "opencode auth login",
        }
    }

    pub fn update_command(self) -> &'static str {
        match self {
            Self::Claude => "claude update",
            Self::Codex => "codex update",
            Self::Agy => "agy update",
            // Pinned to the tested series ([`Self::untested_from`]).
            Self::Opencode => "opencode upgrade 2.5.1",
        }
    }

    /// The versions every flag and behaviour this module relies on was
    /// verified with (2026-11-20; Antigravity CLI 2026-12-04). Older
    /// versions are refused: several of the restricting flags are recent.
    pub fn minimum_version(self) -> Version {
        match self {
            Self::Claude => Version(2, 1, 330),
            Self::Codex => Version(0, 163, 0),
            Self::Agy => Version(1, 5, 24),
            Self::Opencode => Version(2, 5, 0),
        }
    }

    /// The first version that was not verified, when later versions are
    /// refused too: opencode's configuration schema (the permission rules,
    /// the agents, the MCP servers) changed between its major series, and
    /// a rule it no longer reads would leave its built-in tools on. Its
    /// 2.5 series was verified (2.5.1, 2026-12-11).
    pub fn untested_from(self) -> Option<Version> {
        match self {
            Self::Opencode => Some(Version(2, 6, 0)),
            Self::Claude | Self::Codex | Self::Agy => None,
        }
    }

    /// The tested series, as said to the user (`2.5.x`).
    pub fn tested_series(self) -> String {
        let v = self.minimum_version();
        format!("{}.{}.x", v.0, v.1)
    }
}

/// Windows tests: a Python interpreter for fake CLIs (`CLONE_STUDIO_TEST_PYTHON`,
/// else the first `python.exe` on PATH that is not the Store's stub).
#[cfg(all(test, windows))]
pub(crate) fn test_python() -> Option<std::path::PathBuf> {
    if let Some(p) = std::env::var_os("CLONE_STUDIO_TEST_PYTHON") {
        return Some(p.into());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| !d.to_string_lossy().contains("WindowsApps"))
        .map(|d| d.join("python.exe"))
        .find(|p| p.is_file())
}

/// Windows tests: `<dir>\<name>.cmd` running `<name>.py` with `python`,
/// in the plain shim shape [`launch`] reads (as an npm install would be).
#[cfg(all(test, windows))]
pub(crate) fn fake_program(
    python: &std::path::Path,
    dir: &std::path::Path,
    name: &str,
    source: &str,
) -> std::path::PathBuf {
    let script = dir.join(format!("{name}.py"));
    std::fs::write(&script, source).unwrap();
    let cmd = dir.join(format!("{name}.cmd"));
    std::fs::write(
        &cmd,
        format!(
            "@\"{}\" -I \"{}\" %*\r\n",
            python.display(),
            script.display()
        ),
    )
    .unwrap();
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(
            Version::find("2.1.330 (Claude Code)"),
            Some(Version(2, 1, 330))
        );
        assert_eq!(
            Version::find("codex-cli 0.163.0\n"),
            Some(Version(0, 163, 0))
        );
        assert_eq!(Version::find("no version"), None);
        assert_eq!(Version::find("v1.2"), None);
        assert!(Version(2, 1, 330) > Version(2, 1, 99));
        assert!(Version(0, 163, 0) < Version(1, 0, 0));
        assert_eq!(Version(0, 163, 0).to_string(), "0.163.0");
    }
}
