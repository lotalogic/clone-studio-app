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

//! Installing a vendor CLI from the app, with the vendor's own official
//! per-user method for the OS, chosen in code from `crates/agent/cli-installers.json`
//! ([`super::catalog`]) and shown to the user before anything runs.
//!
//! Sources, read 2026-12-03, opencode's Windows archive 2026-12-11 (refresh
//! by reading the same pages again):
//!
//! | CLI | macOS / Linux | Windows | Fallbacks | Docs |
//! |---|---|---|---|---|
//! | Antigravity (`agy`) | `https://antigravity.google/cli/install.sh` (bash) | `https://antigravity.google/cli/install.ps1` | none | antigravity.google/docs |
//! | Codex | `https://chatgpt.com/codex/install.sh` (sh; redirects to `releases.openai.com`; `CODEX_NON_INTERACTIVE=1`) | `https://chatgpt.com/codex/install.ps1` | `brew install --cask codex` (macOS), `npm install -g @openai/codex` | github.com/openai/codex README |
//! | Claude Code | `https://claude.ai/install.sh` (bash; redirects to `downloads.claude.ai`) | `https://claude.ai/install.ps1`, `winget install Anthropic.ClaudeCode` | `brew install --cask claude-code` (macOS), `npm install -g @anthropic-ai/claude-code` (Node 22+) | code.claude.com/docs/en/setup |
//! | Grok | `https://x.ai/cli/install.sh` (bash) | `https://x.ai/cli/install.ps1` | none official | docs.x.ai/build/overview |
//! | Gemini | `npm install -g @google/gemini-cli` (Node 20+) | same | `brew install gemini-cli` | github.com/google-gemini/gemini-cli |
//! | opencode | `https://opencode.ai/v2/install` (bash) | `https://opencode.ai/update/api/latest/cli/opencode/opencode-windows-x64.zip` (an archive: redirects to `opencode.ai/files/bin/<version>/`; 2.5.1 was 135743746 bytes holding `opencode.exe` alone; no checksum published; the docs say Windows package managers are not supported), then npm | `brew install anomalyco/tap/opencode-v2`, `npm install -g @opencode/cli` | opencode.ai/docs |
//! | GitHub Copilot CLI (`copilot`) | `brew install --cask copilot-cli`, then `npm install -g @github/copilot` (Node 22+), then `https://gh.io/copilot-install` (bash) | `winget install GitHub.Copilot`, then npm | (in order, left) | docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli |
//!
//! GitHub Copilot CLI's script comes last, for a computer with neither
//! Homebrew nor npm: its link redirects to `raw.githubusercontent.com`, a
//! host that serves every account's files, so that script is also pinned
//! to its vendor's folder of the host ([`Script::final_path_prefix`]). It
//! runs with `PREFIX` and `GITHUB_TOKEN` emptied and `VERSION=latest`: the
//! script then installs the latest release into `$HOME/.local/bin`, which
//! [`login_path`] always puts on the PATH it runs with, so its question
//! about adding that folder to the PATH (read from `/dev/tty`) is never
//! reached; no token of the user's environment is sent.
//!
//! The same table gives the commands shown to a user who installs it
//! themselves ([`Vendor::manual`]): a script as the one-liner its vendor
//! documents ([`Script::doc_line`]: `curl -fsSL <url> | sh` or `| bash`,
//! `irm <url> | iex` in PowerShell), the package managers as their usual
//! command. One source for both paths; a test checks they agree.
//!
//! The order is the fewest prerequisites first: a vendor script needs only
//! `sh`/`bash` and `curl` or `wget` (present on macOS); Homebrew and npm
//! must be installed already. None needs `sudo`; none is run with it.
//!
//! A script is never piped into a shell: the app downloads it over HTTPS
//! from the vendor's pinned host (redirects only to the vendor's own hosts),
//! logs its size and SHA-256, writes it to a temporary folder and runs that
//! file. What runs is exactly [`InstallPlan::command`], which the user saw
//! and confirmed on a trusted control (cs-server `choose_brain`).
//!
//! An archive ([`Method::Archive`], for a vendor that publishes a program
//! and no installer for the OS) runs nothing: it is downloaded the same way
//! (pinned hosts, size and SHA-256 logged), refused unless its root holds
//! the program the catalogue names, and that one file is extracted (in
//! Rust) into the per-user folder the catalogue names. The confirm card
//! shows the URL, the file and the folder; the host then adds that folder
//! to the user's PATH when it is not there yet (`ensure_path`), as it does
//! for every installer, and the card says so.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use cs_lang::mt;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::process::{Spawn, StreamOptions, Verdict, stream_with};
use crate::provider::ProviderError;

/// How long an installer may run.
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// A vendor's install script is a few tens of KB.
const MAX_SCRIPT_BYTES: usize = 1024 * 1024;
/// A vendor's program archive (opencode 2.5.1 for Windows: 136 MB).
const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;
/// The program extracted from it (opencode.exe 2.5.1: 276 MB); a bound
/// against an archive that inflates without end.
const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024;
/// Output lines kept for the progress view and the error.
const TAIL_LINES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor {
    Agy,
    Claude,
    Codex,
    Grok,
    /// Google's Gemini CLI (`@google/gemini-cli`): detected and installable,
    /// not yet a delegated brain (no isolation verified against it).
    Gemini,
    /// opencode (anomalyco): a brain through `opencode run` (`cli::command`).
    Opencode,
    /// GitHub Copilot CLI (`copilot`): detected and installable, not a brain.
    Copilot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// What runs a downloaded script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpreter {
    Sh,
    Bash,
    PowerShell,
}

/// A vendor's install script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// The official URL, as the vendor's docs give it.
    pub url: String,
    /// The only hosts it may be served from (the URL's own and the hosts
    /// it redirects to).
    pub hosts: Vec<String>,
    /// For a script served from a host its vendor shares with others (a
    /// code host's raw files): the folder of that host the script must
    /// come from once redirects are followed. A host alone would not say
    /// whose script it is.
    pub final_path_prefix: Option<String>,
    pub interpreter: Interpreter,
    /// Variables the vendor documents for unattended runs.
    pub env: Vec<(String, String)>,
    /// The one-liner the vendor documents for a user to paste in a
    /// terminal (the app itself never pipes a script into a shell).
    pub doc_line: String,
}

/// A vendor's official program archive (a zip), for an OS it publishes no
/// installer for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Archive {
    pub url: String,
    /// The vendor's hosts; every redirect must stay on them.
    pub hosts: Vec<String>,
    /// As [`Script::final_path_prefix`].
    pub final_path_prefix: Option<String>,
    /// The program taken from the archive's root (`opencode.exe`), a plain
    /// file name (checked when the catalogue is read).
    pub file: String,
    /// The folder it is extracted into, a catalogue template under the
    /// user's home (`%USERPROFILE%\.opencode\bin`), expanded at run time.
    pub into: String,
    /// The commands the vendor's docs amount to, for a user to paste.
    pub doc_line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Method {
    Script(Script),
    /// Download, then extract one program: nothing is run.
    Archive(Archive),
    /// `brew install <args>`.
    Homebrew(Vec<String>),
    /// `npm install -g <package>`.
    Npm(String),
    /// `winget install <id>`.
    Winget(String),
}

impl Method {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Script(_) => "official install script",
            Self::Archive(_) => "official archive",
            Self::Homebrew(_) => "Homebrew",
            Self::Npm(_) => "npm",
            Self::Winget(_) => "WinGet",
        }
    }

    /// The command a user types to install it themselves, as documented.
    pub fn manual_line(&self) -> String {
        match self {
            Self::Script(s) => s.doc_line.clone(),
            Self::Archive(a) => a.doc_line.clone(),
            Self::Homebrew(a) => format!("brew {}", a.join(" ")),
            Self::Npm(pkg) => format!("npm install -g {pkg}"),
            Self::Winget(id) => format!("winget install {id}"),
        }
    }
}

/// One way to install a CLI by hand, for one OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManualCommand {
    /// [`Method::name`]: "official install script", "Homebrew", "npm".
    pub method: &'static str,
    pub line: String,
}

impl Os {
    pub const ALL: [Os; 3] = [Os::MacOs, Os::Linux, Os::Windows];

    pub fn name(self) -> &'static str {
        match self {
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        }
    }
}

/// The tools a method may need, found on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prereqs {
    /// `curl` or `wget` (the vendor scripts download with them).
    pub downloader: bool,
    pub sh: Option<PathBuf>,
    pub bash: Option<PathBuf>,
    pub powershell: Option<PathBuf>,
    pub brew: Option<PathBuf>,
    pub npm: Option<PathBuf>,
    pub winget: Option<PathBuf>,
}

impl Prereqs {
    /// Looks for each tool in `dirs` (the login shell's PATH, then the
    /// usual places).
    pub fn find(dirs: &[PathBuf]) -> Self {
        let find = |names: &[&str]| -> Option<PathBuf> {
            dirs.iter().find_map(|d| {
                names
                    .iter()
                    .map(|n| d.join(n))
                    .find(|p| super::discover::is_executable(p))
            })
        };
        Self {
            downloader: find(&["curl", "wget", "curl.exe"]).is_some(),
            sh: find(&["sh"]),
            bash: find(&["bash"]),
            powershell: find(&["powershell.exe", "pwsh.exe", "pwsh"]),
            brew: find(&["brew"]),
            // On Windows the extension-less `npm` beside `npm.cmd` is a sh
            // script, not a program (`is_executable` says so).
            npm: find(&["npm", "npm.cmd", "npm.exe"]),
            winget: find(&["winget.exe"]),
        }
    }
}

/// What will be run, exactly as shown to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallPlan {
    pub vendor: Vendor,
    pub method: Method,
    /// The program spawned (for a script, its interpreter; for an archive,
    /// the file it writes, as a template).
    pub program: PathBuf,
    /// Its arguments; a script's path is appended at run time.
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The script's official URL (downloaded first), for a script.
    pub download: Option<String>,
    /// The command line, as shown: `CODEX_NON_INTERACTIVE=1 /bin/sh install.sh`
    /// (for an archive, the file it writes: `%USERPROFILE%\.opencode\bin\opencode.exe`).
    pub command: String,
    /// The vendor's install page.
    pub docs: &'static str,
    /// Preferred methods passed over, with why ("Homebrew: not installed").
    pub skipped: Vec<String>,
}

impl Vendor {
    /// Every CLI the app looks for.
    pub const ALL: [Vendor; 7] = [
        Self::Agy,
        Self::Claude,
        Self::Codex,
        Self::Opencode,
        Self::Grok,
        Self::Copilot,
        Self::Gemini,
    ];

    pub fn catalog_key(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Grok => "grok",
            Self::Gemini => "gemini",
            Self::Opencode => "opencode",
            Self::Copilot => "copilot",
        }
    }

    pub fn for_choice(provider: &str) -> Option<Self> {
        match provider {
            "agy-cli" => Some(Self::Agy),
            "claude-cli" => Some(Self::Claude),
            "codex-cli" => Some(Self::Codex),
            "grok-cli" => Some(Self::Grok),
            "gemini-cli" => Some(Self::Gemini),
            "opencode-cli" => Some(Self::Opencode),
            "copilot-cli" => Some(Self::Copilot),
            _ => None,
        }
    }

    pub fn program(self) -> &'static str {
        super::catalog::entry(self).program.as_str()
    }

    pub fn name(self) -> &'static str {
        super::catalog::entry(self).name.as_str()
    }

    /// Whether the app should add the installed binary's directory to the
    /// user's PATH when the vendor installer did not do so.
    pub fn ensure_path(self) -> bool {
        super::catalog::entry(self).ensure_path
    }

    /// The CLIs the assistant can use as a brain.
    pub fn kind(self) -> Option<super::CliKind> {
        match self {
            Self::Claude => Some(super::CliKind::Claude),
            Self::Codex => Some(super::CliKind::Codex),
            Self::Agy => Some(super::CliKind::Agy),
            Self::Opencode => Some(super::CliKind::Opencode),
            _ => None,
        }
    }

    pub fn docs(self) -> &'static str {
        super::catalog::entry(self).docs.as_str()
    }

    /// The official methods for `os`, preferred first, read from
    /// `crates/agent/cli-installers.json`.
    pub fn methods(self, os: Os) -> Vec<Method> {
        use super::catalog::MethodSpec;
        super::catalog::entry(self)
            .methods
            .for_os(os)
            .iter()
            .map(|spec| match spec {
                MethodSpec::Script {
                    url,
                    hosts,
                    final_path_prefix,
                    env,
                    doc_line,
                    ..
                } => Method::Script(Script {
                    url: url.clone(),
                    hosts: hosts.clone(),
                    final_path_prefix: final_path_prefix.clone(),
                    interpreter: spec
                        .interpreter()
                        .expect("validated by cli-installers.json catalog"),
                    env: env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                    doc_line: doc_line.clone(),
                }),
                MethodSpec::Archive {
                    url,
                    hosts,
                    final_path_prefix,
                    file,
                    into,
                    doc_line,
                } => Method::Archive(Archive {
                    url: url.clone(),
                    hosts: hosts.clone(),
                    final_path_prefix: final_path_prefix.clone(),
                    file: file.clone(),
                    into: into.clone(),
                    doc_line: doc_line.clone(),
                }),
                MethodSpec::Homebrew { args } => Method::Homebrew(args.clone()),
                MethodSpec::Npm { package } => Method::Npm(package.clone()),
                MethodSpec::Winget { id } => Method::Winget(id.clone()),
            })
            .collect()
    }

    /// The commands a user runs to install it themselves on `os`, in the
    /// same order as the automatic methods.
    pub fn manual(self, os: Os) -> Vec<ManualCommand> {
        self.methods(os)
            .into_iter()
            .map(|m| ManualCommand {
                method: m.name(),
                line: m.manual_line(),
            })
            .collect()
    }

    /// Every OS's manual commands, `this` OS first.
    pub fn manual_all(self, this: Os) -> Vec<(Os, Vec<ManualCommand>)> {
        let mut out: Vec<_> = Os::ALL
            .into_iter()
            .map(|os| (os, self.manual(os)))
            .filter(|(_, c)| !c.is_empty())
            .collect();
        out.sort_by_key(|(os, _)| *os != this);
        out
    }

    /// The vendor's own sign-in command, for the CLIs the app checks.
    pub fn sign_in_command(self) -> Option<&'static str> {
        self.kind().map(super::CliKind::login_command)
    }

    /// Its npm package, when npm is one of its methods.
    pub fn npm_package(self) -> Option<&'static str> {
        use super::catalog::MethodSpec;
        let entry = super::catalog::entry(self);
        Os::ALL.into_iter().find_map(|os| {
            entry.methods.for_os(os).iter().find_map(|m| match m {
                MethodSpec::Npm { package } => Some(package.as_str()),
                _ => None,
            })
        })
    }

    fn build_plan(
        self,
        method: Method,
        pre: &Prereqs,
        downloader: &str,
        skipped: &[String],
    ) -> Result<InstallPlan, String> {
        let found = match &method {
            Method::Script(s) => match s.interpreter {
                Interpreter::PowerShell => pre.powershell.clone().ok_or("PowerShell"),
                _ if !pre.downloader => Err(downloader),
                Interpreter::Sh => pre.sh.clone().ok_or("sh"),
                Interpreter::Bash => pre.bash.clone().ok_or("bash"),
            },
            // Downloaded and extracted by the app itself: nothing needed.
            Method::Archive(a) => Ok(PathBuf::from(archive_target(a))),
            Method::Homebrew(_) => pre.brew.clone().ok_or("Homebrew"),
            Method::Npm(_) => pre.npm.clone().ok_or("npm (Node.js)"),
            Method::Winget(_) => pre.winget.clone().ok_or("WinGet"),
        };
        let program = found.map_err(|missing| format!("{}: {missing} not found", method.name()))?;
        let (args, env, download, shown): (Vec<String>, Vec<(String, String)>, _, String) =
            match &method {
                Method::Script(s) => {
                    let file = script_file(s.interpreter);
                    let mut args = Vec::new();
                    if s.interpreter == Interpreter::PowerShell {
                        args.extend(
                            [
                                "-NoProfile",
                                "-NonInteractive",
                                "-ExecutionPolicy",
                                "Bypass",
                            ]
                            .map(String::from),
                        );
                        args.push("-File".into());
                    }
                    let env = s.env.clone();
                    // Shown in the syntax of the shell that runs it.
                    let prefix: String = if s.interpreter == Interpreter::PowerShell {
                        env.iter()
                            .map(|(k, v)| format!("$env:{k}='{v}'; "))
                            .collect()
                    } else {
                        env.iter().map(|(k, v)| format!("{k}={v} ")).collect()
                    };
                    let mut words = vec![program.display().to_string()];
                    words.extend(args.iter().cloned());
                    words.push(file.into());
                    (
                        args,
                        env,
                        Some(s.url.clone()),
                        format!("{prefix}{}", words.join(" ")),
                    )
                }
                Method::Archive(a) => (vec![], vec![], Some(a.url.clone()), archive_target(a)),
                Method::Homebrew(a) => {
                    let args = a.clone();
                    let shown = format!("brew {}", args.join(" "));
                    (
                        args,
                        vec![("HOMEBREW_NO_AUTO_UPDATE".into(), "1".into())],
                        None,
                        shown,
                    )
                }
                Method::Npm(pkg) => (
                    vec!["install".into(), "-g".into(), pkg.clone()],
                    vec![],
                    None,
                    format!("npm install -g {pkg}"),
                ),
                Method::Winget(id) => (
                    vec![
                        "install".into(),
                        "--exact".into(),
                        "--id".into(),
                        id.clone(),
                        "--accept-source-agreements".into(),
                        "--accept-package-agreements".into(),
                    ],
                    vec![],
                    None,
                    format!("winget install --exact --id {id}"),
                ),
            };
        Ok(InstallPlan {
            vendor: self,
            method,
            program,
            args,
            env,
            download,
            command: shown,
            docs: self.docs(),
            skipped: skipped.to_vec(),
        })
    }

    /// Available automatic plans for `os`. On macOS, when both the primary
    /// method (typically the official install script) and Homebrew have their
    /// prerequisites satisfied, both are returned `[primary, homebrew]` so the
    /// user can choose between standard install and Homebrew. On other OSes,
    /// returns the single best available plan.
    pub fn plans(self, os: Os, pre: &Prereqs) -> Result<Vec<InstallPlan>, String> {
        let mut skipped = Vec::new();
        let downloader = mt!(cli_install::NEED_DOWNLOADER);
        let mut plans = Vec::new();
        for method in self.methods(os) {
            let is_homebrew = matches!(method, Method::Homebrew(_));
            if !plans.is_empty() && !(os == Os::MacOs && is_homebrew) {
                continue;
            }
            match self.build_plan(method, pre, &downloader, &skipped) {
                Ok(plan) => {
                    plans.push(plan);
                    if os != Os::MacOs || is_homebrew {
                        break;
                    }
                }
                Err(reason) => {
                    if plans.is_empty() {
                        skipped.push(reason);
                    }
                }
            }
        }
        if !plans.is_empty() {
            return Ok(plans);
        }
        Err(if skipped.is_empty() {
            mt!(
                cli_install::NO_METHOD,
                name = self.name(),
                docs = self.docs()
            )
        } else {
            mt!(
                cli_install::CANNOT_INSTALL,
                name = self.name(),
                skipped = skipped.join("; "),
                docs = self.docs()
            )
        })
    }

    /// The first official method whose prerequisites are here.
    pub fn plan(self, os: Os, pre: &Prereqs) -> Result<InstallPlan, String> {
        self.plans(os, pre).map(|mut ps| ps.remove(0))
    }

    /// Picks the plan matching `method` (`Method::name`, e.g. `"Homebrew"` or
    /// `"official install script"`), or the default plan when `method` is `None`.
    pub fn plan_for_method(
        self,
        os: Os,
        pre: &Prereqs,
        method: Option<&str>,
    ) -> Result<InstallPlan, String> {
        let plans = self.plans(os, pre)?;
        match method {
            None => Ok(plans.into_iter().next().unwrap()),
            Some(wanted) => plans
                .into_iter()
                .find(|p| p.method.name() == wanted)
                .ok_or_else(|| {
                    mt!(
                        cli_install::CANNOT_INSTALL,
                        name = self.name(),
                        skipped = wanted,
                        docs = self.docs()
                    )
                }),
        }
    }

    /// Which CLIs are on this computer, with their paths.
    pub async fn detect_all(home: &Path) -> Vec<(Vendor, Option<PathBuf>)> {
        let mut out = Vec::new();
        for v in Self::ALL {
            out.push((v, v.locate(home, None).await));
        }
        out
    }

    pub async fn locate(self, home: &Path, configured: Option<&str>) -> Option<PathBuf> {
        if let Some(kind) = self.kind() {
            return super::discover::locate(kind, configured, home).await;
        }
        if let Some(c) = configured.map(str::trim).filter(|c| !c.is_empty()) {
            let p = PathBuf::from(c);
            return (p.is_absolute() && super::discover::is_executable(&p)).then_some(p);
        }
        self.candidates(home).into_iter().next()
    }

    /// Every copy of the program found in the usual places (from the JSON
    /// catalog for this OS/architecture) and on PATH, in search order (no
    /// login shell): an old npm global under another Node is listed next to a
    /// fresh install.
    pub fn candidates(self, home: &Path) -> Vec<PathBuf> {
        if let Some(kind) = self.kind() {
            return super::discover::candidates(kind, home);
        }
        let names = super::platform::program_names(self.program());
        let path = std::env::var_os("PATH").unwrap_or_default();
        let nvm: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("bin"))
            .collect();
        let mut dirs = super::catalog::install_dirs(self, home, super::discover::Scope::System);
        let mut push_unique = |p: PathBuf| {
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        };
        for fallback in [home.join(".local/bin"), home.join(".npm-global/bin")] {
            push_unique(fallback);
        }
        if cfg!(windows) {
            if let Some(roaming) = std::env::var_os("APPDATA") {
                push_unique(PathBuf::from(roaming).join("npm"));
            }
        } else {
            for d in ["/opt/homebrew/bin", "/usr/local/bin"] {
                push_unique(PathBuf::from(d));
            }
        }
        let found = dirs
            .into_iter()
            .chain(nvm)
            .chain(std::env::split_paths(&path).filter(|d| d.is_absolute()))
            .chain(super::platform::registry_path())
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)).collect::<Vec<_>>())
            .filter(|p| super::discover::is_executable(p));
        super::discover::distinct(found)
    }

    /// After an installation that started at `since`: the copy it wrote
    /// (its file or its link is newer), even when an older copy comes first
    /// in the search order; else the first found.
    pub async fn installed_since(
        self,
        home: &Path,
        since: std::time::SystemTime,
    ) -> Option<PathBuf> {
        // npm packs files with a fixed old date: the link it makes is new.
        let changed = |p: &Path| {
            [std::fs::metadata(p), std::fs::symlink_metadata(p)]
                .into_iter()
                .flatten()
                .filter_map(|m| m.modified().ok())
                .max()
        };
        let since = since - Duration::from_secs(5);
        if let Some(p) = self
            .candidates(home)
            .into_iter()
            .find(|p| changed(p).is_some_and(|t| t >= since))
        {
            return Some(p);
        }
        self.locate(home, None).await
    }
}

/// How to remove an old copy installed as an npm global (`path` under a
/// Node's `bin`), with that Node's own npm first on PATH, so that it is
/// uninstalled from that Node and not from the active one. Text shown to
/// the user only; the app never runs it.
pub fn uninstall_hint(vendor: Vendor, path: &Path) -> Option<String> {
    let pkg = vendor.npm_package()?;
    if cfg!(windows) {
        return windows_uninstall_hint(pkg, path);
    }
    let real = std::fs::canonicalize(path).ok()?;
    if !real.components().any(|c| c.as_os_str() == "node_modules") {
        return None;
    }
    let bin = path.parent()?.to_string_lossy().into_owned();
    let quoted: String = bin
        .chars()
        .flat_map(|c| {
            let esc = matches!(c, '"' | '$' | '`' | '\\').then_some('\\');
            esc.into_iter().chain(std::iter::once(c))
        })
        .collect();
    Some(format!("PATH=\"{quoted}:$PATH\" npm uninstall -g {pkg}"))
}

/// Windows: npm's global shim (`<prefix>\codex.cmd`) sits beside the
/// prefix's `node_modules`, not in it (no link to follow). The line is for
/// PowerShell, the terminal the app opens: that Node's folder first on
/// PATH for this one command, so its own npm removes it.
fn windows_uninstall_hint(pkg: &str, path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "cmd" {
        return None;
    }
    let bin = path.parent()?;
    if !bin.join("node_modules").join(pkg).is_dir() {
        return None;
    }
    let quoted = bin.to_string_lossy().replace('\'', "''");
    Some(format!(
        "$env:Path = '{quoted};' + $env:Path; npm uninstall -g {pkg}"
    ))
}

/// The first copy of `program` a terminal would run (the login PATH's
/// order), to tell the user when it is not the one the app installed.
pub fn first_on_path(program: &str, path_dirs: &[PathBuf]) -> Option<PathBuf> {
    super::platform::find_in(program, path_dirs)
}

/// The file an archive writes, in its folder template's own separator.
fn archive_target(a: &Archive) -> String {
    let sep = if a.into.contains('\\') { '\\' } else { '/' };
    format!("{}{sep}{}", a.into.trim_end_matches(['/', '\\']), a.file)
}

fn script_file(i: Interpreter) -> &'static str {
    if i == Interpreter::PowerShell {
        "install.ps1"
    } else {
        "install.sh"
    }
}

/// Whether `url` is HTTPS on one of `hosts` (exactly; no subdomain, no
/// user info, default port).
pub fn pinned(url: &url::Url, hosts: &[&str]) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|h| hosts.contains(&h))
}

/// Whether the address a script was finally served from is the vendor's:
/// on one of its hosts and, when the script declares one, under its folder
/// of that host.
pub fn served_from_vendor(url: &url::Url, script: &Script) -> bool {
    served_from(url, &script.hosts, script.final_path_prefix.as_deref())
}

fn served_from(url: &url::Url, hosts: &[String], final_path_prefix: Option<&str>) -> bool {
    let hosts: Vec<&str> = hosts.iter().map(String::as_str).collect();
    pinned(url, &hosts) && final_path_prefix.is_none_or(|p| url.path().starts_with(p))
}

/// Why an installation did not happen, in plain words (English; the
/// caller may translate by kind).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    Network(String),
    /// The script came from (or redirected to) a host that is not the
    /// vendor's.
    NotPinned(String),
    Permission(String),
    Timeout,
    Cancelled,
    Failed {
        code: Option<i32>,
        tail: String,
    },
    /// Ran fine, but the program is not where the vendor puts it.
    Missing(String),
}

impl InstallError {
    pub fn message(&self, lang: cs_lang::Lang) -> String {
        use cs_lang::tr;
        match self {
            Self::Network(e) => tr!(lang, cli_install::error::NETWORK, error = e),
            Self::NotPinned(h) => tr!(lang, cli_install::error::NOT_PINNED, host = h),
            Self::Permission(t) => tr!(lang, cli_install::error::PERMISSION, tail = t),
            Self::Timeout => tr!(lang, cli_install::error::TIMEOUT),
            Self::Cancelled => tr!(lang, cli_install::error::CANCELLED),
            Self::Failed { code, tail } => tr!(
                lang,
                cli_install::error::FAILED,
                code = code.map_or(tr!(lang, cli_install::error::BY_SIGNAL), |c| c.to_string()),
                tail = tail
            ),
            Self::Missing(p) => tr!(lang, cli_install::error::MISSING, program = p),
        }
    }
}

/// Reads the end of an installer's output for the usual causes.
pub fn classify(code: Option<i32>, tail: &str) -> InstallError {
    let low = tail.to_ascii_lowercase();
    // The installers' own words (curl, npm, PowerShell's Invoke-WebRequest:
    // "Access to the path '...' is denied." is `unauthorizedaccess`).
    let any = |signs: String| {
        signs
            .lines()
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .any(|w| low.contains(w))
    };
    if any(mt!(cli_install::signs::NETWORK)) {
        return InstallError::Network(last_line(tail));
    }
    if any(mt!(cli_install::signs::PERMISSION)) {
        return InstallError::Permission(last_line(tail));
    }
    InstallError::Failed {
        code,
        tail: last_line(tail),
    }
}

fn last_line(tail: &str) -> String {
    tail.lines()
        .rev()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" / ")
        .chars()
        .take(400)
        .collect()
}

/// A downloaded script.
pub struct Fetched {
    pub bytes: Vec<u8>,
    pub sha256: String,
}

/// Downloads `script` from its pinned host; any redirect must stay on the
/// vendor's hosts. Nothing is sent before the URL itself is checked.
pub async fn fetch_script(script: &Script) -> Result<Fetched, InstallError> {
    let client = reqwest::Client::builder().timeout(Duration::from_secs(60));
    let resp = get_pinned(
        client,
        &script.url,
        &script.hosts,
        script.final_path_prefix.as_deref(),
    )
    .await?;
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| InstallError::Network(e.to_string()))?;
    if bytes.len() > MAX_SCRIPT_BYTES || bytes.is_empty() {
        return Err(InstallError::Failed {
            code: None,
            tail: format!("unexpected installer size ({} bytes)", bytes.len()),
        });
    }
    if bytes.trim_ascii_start().starts_with(b"<") {
        return Err(InstallError::Failed {
            code: None,
            tail: mt!(cli_install::WEB_PAGE_NOT_INSTALLER),
        });
    }
    Ok(Fetched {
        sha256: hex(&Sha256::digest(&bytes)),
        bytes: bytes.to_vec(),
    })
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// GETs `url` from its pinned `hosts`: any redirect must stay on them, and
/// the final address under `final_path_prefix` when there is one. Nothing
/// is sent before the URL itself is checked. A success status only.
async fn get_pinned(
    client: reqwest::ClientBuilder,
    url: &str,
    hosts: &[String],
    final_path_prefix: Option<&str>,
) -> Result<reqwest::Response, InstallError> {
    let url = url::Url::parse(url).map_err(|e| InstallError::Network(e.to_string()))?;
    let host_refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    if !pinned(&url, &host_refs) {
        return Err(InstallError::NotPinned(
            url.host_str().unwrap_or("?").to_string(),
        ));
    }
    let hosts = hosts.to_vec();
    let hosts_kept = hosts.clone();
    let policy = reqwest::redirect::Policy::custom(move |a| {
        let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
        if a.previous().len() >= 5 {
            a.error("too many redirects")
        } else if pinned(a.url(), &refs) {
            a.follow()
        } else {
            let host = a.url().host_str().unwrap_or("?").to_string();
            a.error(format!("redirected to {host}"))
        }
    });
    let client = client
        .https_only(true)
        .redirect(policy)
        .no_proxy()
        .build()
        .map_err(|e| InstallError::Network(e.to_string()))?;
    let resp = client.get(url).send().await.map_err(|e| {
        let text = format!("{e:?}");
        match text.split_once("redirected to ") {
            Some((_, h)) => InstallError::NotPinned(
                h.split(|c: char| c == '"' || c == ')' || c.is_whitespace())
                    .next()
                    .unwrap_or("?")
                    .to_string(),
            ),
            None => InstallError::Network(e.to_string()),
        }
    })?;
    if !served_from(resp.url(), &hosts_kept, final_path_prefix) {
        let host = resp.url().host_str().unwrap_or("?");
        // A download pinned to a folder: the path says what was refused
        // (never the query, which could hold anything).
        return Err(InstallError::NotPinned(match final_path_prefix {
            Some(_) => format!("{host}{}", resp.url().path()),
            None => host.to_string(),
        }));
    }
    resp.error_for_status()
        .map_err(|e| InstallError::Network(e.to_string()))
}

/// A downloaded archive, written to a file.
pub struct Saved {
    pub bytes: u64,
    pub sha256: String,
}

/// Downloads `archive` from its pinned hosts into `to`, streamed (never
/// held in memory), bounded by [`MAX_ARCHIVE_BYTES`], hashed on the way.
/// Refused when what came is not a zip (a web page, an error text).
pub async fn fetch_archive(
    archive: &Archive,
    to: &Path,
    on_line: &(dyn Fn(&str) + Send + Sync),
) -> Result<Saved, InstallError> {
    use tokio::io::AsyncWriteExt;
    // No whole-request timeout: a slow line may need minutes for a large
    // archive; a stalled one is caught by the read timeout.
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60));
    let mut resp = get_pinned(
        client,
        &archive.url,
        &archive.hosts,
        archive.final_path_prefix.as_deref(),
    )
    .await?;
    let too_large = |n: u64| InstallError::Failed {
        code: None,
        tail: format!("unexpected archive size ({n} bytes)"),
    };
    if let Some(n) = resp.content_length().filter(|n| *n > MAX_ARCHIVE_BYTES) {
        return Err(too_large(n));
    }
    let failed = |e: std::io::Error| InstallError::Failed {
        code: None,
        tail: e.to_string(),
    };
    let mut file = tokio::fs::File::create(to).await.map_err(failed)?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut head: Vec<u8> = Vec::with_capacity(4);
    let mut shown_mb = 0;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| InstallError::Network(e.to_string()))?
    {
        total += chunk.len() as u64;
        if total > MAX_ARCHIVE_BYTES {
            return Err(too_large(total));
        }
        if head.len() < 4 {
            head.extend(chunk.iter().take(4 - head.len()));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).await.map_err(failed)?;
        let mb = total / (32 * 1024 * 1024);
        if mb > shown_mb {
            shown_mb = mb;
            on_line(&format!("{} MB", total / (1024 * 1024)));
        }
    }
    file.flush().await.map_err(failed)?;
    if head != b"PK\x03\x04" {
        return Err(InstallError::Failed {
            code: None,
            tail: mt!(cli_install::NOT_AN_ARCHIVE),
        });
    }
    Ok(Saved {
        bytes: total,
        sha256: hex(&hasher.finalize()),
    })
}

/// Takes `file` from the root of the zip `archive` into `into` (created if
/// needed): written beside it first, then moved over any older copy, so a
/// failure leaves the old copy whole. Refused when the archive does not
/// hold it. Blocking: run off the async runtime.
pub fn unpack(
    archive: &Path,
    file: &str,
    into: &Path,
    cancel: &CancellationToken,
) -> Result<PathBuf, InstallError> {
    use std::io::{Read, Write};
    let failed = |tail: String| InstallError::Failed { code: None, tail };
    let io = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::PermissionDenied => InstallError::Permission(e.to_string()),
        _ => failed(e.to_string()),
    };
    let zip_file = std::fs::File::open(archive).map_err(io)?;
    let mut zip = zip::ZipArchive::new(zip_file).map_err(|e| failed(e.to_string()))?;
    let missing = || failed(mt!(cli_install::ARCHIVE_WITHOUT_PROGRAM, program = file));
    // `by_name` matches the whole stored name: a copy in a sub-folder of
    // the archive is not the program the catalogue names.
    let mut entry = zip.by_name(file).map_err(|_| missing())?;
    if entry.is_dir() {
        return Err(missing());
    }
    if entry.size() > MAX_UNPACKED_BYTES {
        return Err(failed(format!(
            "unexpected program size ({} bytes)",
            entry.size()
        )));
    }
    std::fs::create_dir_all(into).map_err(io)?;
    let target = into.join(file);
    let part = into.join(format!("{file}.part"));
    let written = (|| {
        let mut out = std::fs::File::create(&part).map_err(io)?;
        let mut buf = vec![0u8; 1024 * 1024];
        let mut total: u64 = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(InstallError::Cancelled);
            }
            // The reader checks the entry's CRC-32 at its end.
            let n = entry.read(&mut buf).map_err(io)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_UNPACKED_BYTES {
                return Err(failed(format!("unexpected program size ({total} bytes)")));
            }
            out.write_all(&buf[..n]).map_err(io)?;
        }
        out.sync_all().map_err(io)?;
        Ok(())
    })()
    .and_then(|()| std::fs::rename(&part, &target).map_err(io));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map(|()| target)
}

/// Downloads `plan`'s archive, then extracts its program (nothing runs).
async fn run_archive(
    plan: &InstallPlan,
    archive: &Archive,
    home: &Path,
    on_line: &(dyn Fn(&str) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<PathBuf, InstallError> {
    let started = std::time::SystemTime::now();
    let failed = |tail: String| InstallError::Failed { code: None, tail };
    let into = super::catalog::expand_dir(&archive.into, home, super::discover::Scope::System)
        .ok_or_else(|| failed(format!("no folder for {}", archive.into)))?;
    let dir = tempfile::tempdir().map_err(|e| failed(e.to_string()))?;
    let zip_path = dir.path().join("archive.zip");
    on_line(&format!("Downloading {}", archive.url));
    let saved = tokio::select! {
        r = fetch_archive(archive, &zip_path, on_line) => r?,
        _ = cancel.cancelled() => return Err(InstallError::Cancelled),
    };
    log::info!(
        "cli install: {} archive {} ({} bytes, sha256 {})",
        plan.vendor.program(),
        archive.url,
        saved.bytes,
        saved.sha256
    );
    on_line(&format!(
        "{} bytes, SHA-256 {}",
        saved.bytes,
        &saved.sha256[..16]
    ));
    on_line(&format!("{} -> {}", archive.file, into.display()));
    let (file, stop) = (archive.file.clone(), cancel.clone());
    let target = tokio::task::spawn_blocking(move || unpack(&zip_path, &file, &into, &stop))
        .await
        .map_err(|e| failed(e.to_string()))??;
    log::info!(
        "cli install: {} extracted to {}",
        plan.vendor.program(),
        target.display()
    );
    Ok(plan
        .vendor
        .installed_since(home, started)
        .await
        .unwrap_or(target))
}

/// The real persistent `PATH` a new terminal gets on this computer, without
/// adding fallback folders:
/// - Windows: machine + user `Path` read fresh from the registry (expanded).
/// - macOS / Linux: `$PATH` reported by the user's login shell.
pub async fn persistent_path(home: &Path) -> Vec<PathBuf> {
    let mut dirs = super::platform::registry_path();
    if !cfg!(windows) {
        let shell = std::env::var_os("SHELL")
            .filter(|s| Path::new(s).is_absolute())
            .unwrap_or_else(|| OsString::from("/bin/zsh"));
        let spawn = Spawn {
            program: PathBuf::from(shell),
            args: vec!["-l".into(), "-c".into(), "printf %s \"$PATH\"".into()],
            env: vec![
                ("HOME".into(), home.as_os_str().to_owned()),
                ("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into()),
                ("USER".into(), std::env::var_os("USER").unwrap_or_default()),
            ],
            cwd: home.to_path_buf(),
            stdin: None,
        };
        if let Ok((Some(0), out, _)) =
            super::process::output(&spawn, Duration::from_secs(5), 64 * 1024).await
        {
            dirs.extend(std::env::split_paths(out.trim()).filter(|d| d.is_absolute()));
        }
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// The user's login-shell PATH (an app started from the Finder has a
/// minimal one), with the usual per-user folders the installers use. On
/// Windows the PATH a new terminal would get, from the registry (an
/// installer writes it there; the app's own is from its launch), then the
/// app's, then the per-user folders.
pub async fn login_path(home: &Path) -> Vec<PathBuf> {
    let mut dirs = persistent_path(home).await;
    if let Some(p) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&p).filter(|d| d.is_absolute()));
    }
    for d in [".local/bin", ".npm-global/bin", ".volta/bin"] {
        dirs.push(home.join(d));
    }
    if let Ok(rd) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        dirs.extend(rd.flatten().map(|e| e.path().join("bin")));
    }
    if cfg!(windows) {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        if let Some(root) = env("SystemRoot") {
            dirs.push(root.join("System32"));
            dirs.push(root.join(r"System32\WindowsPowerShell\v1.0"));
        }
        if let Some(local) = env("LOCALAPPDATA") {
            dirs.push(local.join(r"Microsoft\WindowsApps"));
            dirs.push(local.join(r"Microsoft\WinGet\Links"));
            dirs.push(local.join(r"Programs\OpenAI\Codex\bin"));
            dirs.push(local.join(r"agy\bin"));
        }
        if let Some(roaming) = env("APPDATA") {
            dirs.push(roaming.join("npm"));
        }
        if let Some(nvm) = env("NVM_SYMLINK") {
            dirs.push(nvm);
        }
        if let Some(pf) = env("ProgramFiles") {
            dirs.push(pf.join("nodejs"));
        }
    } else {
        for d in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ] {
            dirs.push(PathBuf::from(d));
        }
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// Runs `plan` (after the user confirmed it): downloads the script if
/// there is one, then streams the output lines to `on_line`. Cancellable,
/// bounded by [`INSTALL_TIMEOUT`]. On success, the program's path.
pub async fn run<'a>(
    plan: &InstallPlan,
    home: &Path,
    path_dirs: &[PathBuf],
    on_line: &'a (dyn Fn(&str) + Send + Sync + 'a),
    cancel: &CancellationToken,
) -> Result<PathBuf, InstallError> {
    if let Method::Archive(a) = &plan.method {
        return match tokio::time::timeout(
            INSTALL_TIMEOUT,
            run_archive(plan, a, home, on_line, cancel),
        )
        .await
        {
            Ok(r) => r,
            Err(_) => Err(InstallError::Timeout),
        };
    }
    let started = std::time::SystemTime::now();
    let dir = tempfile::tempdir().map_err(|e| InstallError::Failed {
        code: None,
        tail: e.to_string(),
    })?;
    let mut args: Vec<OsString> = plan.args.iter().map(OsString::from).collect();
    if let Method::Script(s) = &plan.method {
        on_line(&format!("Downloading {}", s.url));
        let fetched = tokio::select! {
            r = fetch_script(s) => r?,
            _ = cancel.cancelled() => return Err(InstallError::Cancelled),
        };
        log::info!(
            "cli install: {} script {} ({} bytes, sha256 {})",
            plan.vendor.program(),
            s.url,
            fetched.bytes.len(),
            fetched.sha256
        );
        on_line(&format!(
            "{} bytes, SHA-256 {}",
            fetched.bytes.len(),
            &fetched.sha256[..16]
        ));
        let file = dir.path().join(script_file(s.interpreter));
        tokio::fs::write(&file, &fetched.bytes)
            .await
            .map_err(|e| InstallError::Failed {
                code: None,
                tail: e.to_string(),
            })?;
        args.push(file.into_os_string());
    }
    log::info!(
        "cli install: {} by {} ({})",
        plan.vendor.program(),
        plan.method.name(),
        plan.command
    );
    // Case-insensitive on Windows, where the app's variable is `Path`.
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| !super::platform::same_key(k, "PATH"))
        .collect();
    env.push((
        "PATH".into(),
        std::env::join_paths(path_dirs).unwrap_or_default(),
    ));
    env.push(("HOME".into(), home.as_os_str().to_owned()));
    env.push(("NO_COLOR".into(), "1".into()));
    env.extend(
        plan.env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v))),
    );
    // stderr is where installers write their progress: merge it into
    // stdout on Unix so every line reaches the progress view (on Windows
    // the stream reads both pipes, see below).
    let (program, args) = if cfg!(unix) {
        let mut a: Vec<OsString> = vec![
            "-c".into(),
            "exec 2>&1; exec \"$0\" \"$@\"".into(),
            plan.program.clone().into_os_string(),
        ];
        a.extend(args);
        (PathBuf::from("/bin/sh"), a)
    } else {
        (plan.program.clone(), args)
    };
    let spawn = Spawn {
        program,
        args,
        env,
        cwd: dir.path().to_path_buf(),
        stdin: None,
    };
    let tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let t = tail.clone();
    let exit = stream_with(
        &spawn,
        None,
        "cli-install",
        move |line| {
            let line: String = line.chars().take(300).collect();
            on_line(&line);
            let mut t = t.lock().unwrap_or_else(|e| e.into_inner());
            t.push(line);
            if t.len() > TAIL_LINES {
                t.remove(0);
            }
            Verdict::Continue
        },
        cancel,
        INSTALL_TIMEOUT,
        StreamOptions {
            merge_stderr: cfg!(windows),
            // What an installer that succeeded started (a shell
            // integration, an updater) is not killed with it.
            keep_survivors: true,
        },
    )
    .await
    .map_err(|e| match e {
        ProviderError::Cancelled => InstallError::Cancelled,
        ProviderError::Timeout(_) => InstallError::Timeout,
        other => InstallError::Failed {
            code: None,
            tail: other.to_string(),
        },
    })?;
    let lines = tail.lock().unwrap_or_else(|e| e.into_inner()).join("\n");
    if exit.code != Some(0) {
        return Err(classify(exit.code, &format!("{lines}\n{}", exit.stderr)));
    }
    plan.vendor
        .installed_since(home, started)
        .await
        .ok_or_else(|| InstallError::Missing(plan.vendor.program().into()))
}

/// Whether `program` is reachable through `path_dirs` (case-insensitive and
/// trailing-slash-insensitive on Windows).
pub fn on_path(program: &Path, path_dirs: &[PathBuf]) -> bool {
    let Some(dir) = program.parent() else {
        return false;
    };
    let same_dir = |a: &Path, b: &Path| {
        if a == b {
            return true;
        }
        if cfg!(windows) {
            let norm = |p: &Path| {
                p.to_string_lossy()
                    .trim_end_matches(['\\', '/'])
                    .to_ascii_lowercase()
            };
            if norm(a) == norm(b) {
                return true;
            }
        }
        std::fs::canonicalize(a)
            .ok()
            .zip(std::fs::canonicalize(b).ok())
            .is_some_and(|(ca, cb)| ca == cb)
    };
    path_dirs.iter().any(|d| same_dir(d, dir))
}

/// Opens a terminal window running `<program> <args>` (the vendor's own
/// sign-in: the app never sees credentials). `program` is the absolute
/// path the app found; `args` are constants. The window stays open on the
/// user's shell once the program ends or fails, so what it printed can be
/// read and the command typed again.
pub fn open_terminal(program: &Path, args: &[&str]) -> std::io::Result<()> {
    let program_text = program.to_string_lossy();
    if cfg!(target_os = "macos") {
        return open_command_file(&posix_script(&program_text, args));
    }
    if cfg!(windows) {
        return windows_console(&["-NoExit", "-Command", &powershell_line(&program_text, args)])
            .map(|_| ());
    }
    linux_terminal(Some((program, args)))
}

/// Opens a terminal window on the user's own shell, in their home folder,
/// for the commands they run themselves (nothing is typed for them).
pub fn open_shell() -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        return open_command_file(&format!("cd \"$HOME\"\n{POSIX_STAY}\n"));
    }
    if cfg!(windows) {
        return windows_console(&["-NoExit"]).map(|_| ());
    }
    linux_terminal(None)
}

/// What a POSIX script ends with so that its window goes on with the
/// user's login shell instead of closing with the program.
const POSIX_STAY: &str = "exec \"${SHELL:-/bin/sh}\" -l";

/// `<program> <args>` as one PowerShell line: the call operator and
/// single-quoted strings (a quote doubled), so a path with spaces or a
/// `$` is taken as it is.
fn powershell_line(program: &str, args: &[&str]) -> String {
    let quoted = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let mut line = format!("& {}", quoted(program));
    for a in args {
        line.push(' ');
        line.push_str(&quoted(a));
    }
    line
}

/// The body of the macOS `.command` file: `<program> <args>` with every
/// word single-quoted, then the user's shell.
fn posix_script(program: &str, args: &[&str]) -> String {
    let quoted = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut line = quoted(program);
    for a in args {
        line.push(' ');
        line.push_str(&quoted(a));
    }
    format!("cd \"$HOME\"\n{line}\n{POSIX_STAY}\n")
}

/// What a Linux terminal emulator is given after its "run this" flag: a
/// shell that runs `<program> <args>` (as arguments, never as script
/// text), then becomes the user's shell.
fn linux_argv(program: &Path, args: &[&str]) -> Vec<std::ffi::OsString> {
    let mut argv: Vec<std::ffi::OsString> = vec![
        "/bin/sh".into(),
        "-c".into(),
        format!("\"$0\" \"$@\"; {POSIX_STAY}").into(),
        program.into(),
    ];
    argv.extend(args.iter().map(Into::into));
    argv
}

/// `program` and `args` as one Windows command line, quoted by the rules
/// the C runtime and PowerShell read it back with: a word with a space, a
/// tab or a quote is put in double quotes, a quote is escaped with a
/// backslash, and the backslashes before a quote are doubled.
fn windows_command_line(program: &str, args: &[&str]) -> String {
    let mut line = String::new();
    for (i, word) in std::iter::once(program)
        .chain(args.iter().copied())
        .enumerate()
    {
        if i > 0 {
            line.push(' ');
        }
        // The program is always quoted: its first word is read by another
        // rule, which stops at a space.
        if i > 0 && !word.is_empty() && !word.contains([' ', '\t', '"']) {
            line.push_str(word);
            continue;
        }
        line.push('"');
        let mut backslashes = 0;
        for c in word.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    line.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                    backslashes = 0;
                }
                _ => {
                    line.extend(std::iter::repeat_n('\\', backslashes));
                    backslashes = 0;
                }
            }
            if c != '\\' {
                line.push(c);
            }
        }
        line.extend(std::iter::repeat_n('\\', backslashes * 2));
        line.push('"');
    }
    line
}

/// `powershell.exe <args>` in a new console window, in the user's home.
/// Returns the process id.
///
/// The process is created with `CreateProcessW` and no standard handles of
/// ours: `std::process::Command` always hands the child the parent's
/// standard input and output when it has any (a build started from a
/// terminal, or by a tool that pipes them), and a PowerShell whose input is
/// not its own console reads the end of that input and exits at once,
/// `-NoExit` or not: the window closed as soon as it opened.
#[cfg(windows)]
fn windows_console(args: &[&str]) -> std::io::Result<u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, PROCESS_INFORMATION,
        STARTUPINFOW,
    };
    use windows::core::{PCWSTR, PWSTR};

    // By its full path when it is where Windows ships it; else by its
    // name, which the system then looks for.
    let found = std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|p| p.is_file());
    let ps = found
        .clone()
        .unwrap_or_else(|| PathBuf::from("powershell.exe"));
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain([0]).collect() };
    let application = found.map(|p| wide(p.as_os_str()));
    let mut line = wide(windows_command_line(&ps.to_string_lossy(), args).as_ref());
    let home = super::platform::user_home().map(|h| wide(h.as_os_str()));
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: every string is a NUL-terminated UTF-16 buffer alive for the
    // call (the command line is mutable, as the function requires);
    // `startup` is zeroed but for its size, so no handle of ours is given;
    // no handle is inherited; `made` receives two handles, closed below.
    unsafe {
        CreateProcessW(
            application
                .as_ref()
                .map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT,
            None,
            home.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr())),
            &raw const startup,
            &raw mut made,
        )
    }
    .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xFFFF))?;
    // SAFETY: both handles were just returned to us and are used nowhere
    // else; the process goes on without them.
    unsafe {
        let _ = CloseHandle(made.hThread);
        let _ = CloseHandle(made.hProcess);
    }
    Ok(made.dwProcessId)
}

#[cfg(not(windows))]
fn windows_console(_args: &[&str]) -> std::io::Result<u32> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// A `.command` file opens in Terminal without asking for the Automation
/// permission that AppleScript would need; it deletes itself first.
fn open_command_file(body: &str) -> std::io::Result<()> {
    let file = tempfile::Builder::new()
        .prefix("clone-studio-terminal-")
        .suffix(".command")
        .tempfile()?;
    std::fs::write(file.path(), format!("#!/bin/sh\nrm -f \"$0\"\n{body}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o700))?;
    }
    let (_, path) = file.keep().map_err(|e| e.error)?;
    std::process::Command::new("/usr/bin/open")
        .args(["-a", "Terminal"])
        .arg(path)
        .spawn()?;
    Ok(())
}

fn linux_terminal(run: Option<(&Path, &[&str])>) -> std::io::Result<()> {
    for (term, flag) in [
        ("x-terminal-emulator", "-e"),
        ("gnome-terminal", "--"),
        ("konsole", "-e"),
        ("xterm", "-e"),
    ] {
        let mut c = std::process::Command::new(term);
        if let Some((program, args)) = run {
            // The emulator closes its window with the program it was
            // given: that program is a shell which stays.
            c.arg(flag).args(linux_argv(program, args));
        }
        if let Some(home) = super::platform::user_home() {
            c.current_dir(home);
        }
        // The window is its own terminal: nothing of ours is its input.
        c.stdin(std::process::Stdio::null());
        if c.spawn().is_ok() {
            return Ok(());
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        mt!(cli_install::NO_TERMINAL),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_command_keeps_a_path_with_spaces_whole_on_every_system() {
        let program = r"C:\Users\John Taylor\AppData\Local\Programs\Example CLI\example.exe";
        let args = ["acp", "--login"];
        // Windows: one PowerShell line, itself one word of the command line.
        let line = powershell_line(program, &args);
        assert_eq!(
            line,
            r"& 'C:\Users\John Taylor\AppData\Local\Programs\Example CLI\example.exe' 'acp' '--login'"
        );
        assert_eq!(powershell_line("it's", &[]), "& 'it''s'");
        let ps = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
        assert_eq!(
            windows_command_line(ps, &["-NoExit", "-Command", &line]),
            format!("\"{ps}\" -NoExit -Command \"{line}\"")
        );
        // Quotes and the backslashes before them, as the C runtime reads
        // them back; a trailing backslash does not escape the closing quote.
        assert_eq!(
            windows_command_line("p", &[r#"a "b" c"#, r"d e\", "", r"f\g"]),
            r#""p" "a \"b\" c" "d e\\" "" f\g"#
        );
        // macOS: the script of the `.command` file, then the user's shell.
        let unix = "/Users/john/Library/Application Support/example cli/bin/example";
        assert_eq!(
            posix_script(unix, &args),
            format!("cd \"$HOME\"\n'{unix}' 'acp' '--login'\n{POSIX_STAY}\n")
        );
        assert_eq!(posix_script("it's", &[]).lines().nth(1), Some(r"'it'\''s'"));
        // Linux: the program and its arguments are words of their own,
        // never part of the script text.
        let argv = linux_argv(Path::new(unix), &args);
        assert_eq!(argv[0], "/bin/sh");
        assert_eq!(argv[1], "-c");
        assert!(
            argv[2]
                .to_string_lossy()
                .starts_with("\"$0\" \"$@\"; exec ")
        );
        assert_eq!(argv[3], unix);
        assert_eq!(&argv[4..], ["acp", "--login"]);
    }

    /// Opens a real console window for a few seconds: run by hand
    /// (`--ignored`). The stand-in program ends at once; the window must
    /// stay, whatever the standard handles of the test process are.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn the_console_window_stays_open_after_the_program_ends() {
        let cmd = std::env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join(r"System32\cmd.exe"))
            .unwrap();
        let line = powershell_line(&cmd.to_string_lossy(), &["/c", "echo hello"]);
        let pid = windows_console(&["-NoExit", "-Command", &line]).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(5));
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .unwrap();
        let alive = String::from_utf8_lossy(&out.stdout).contains(&pid.to_string());
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .output();
        assert!(alive, "the console closed by itself");
    }

    fn all() -> Prereqs {
        Prereqs {
            downloader: true,
            sh: Some("/bin/sh".into()),
            bash: Some("/bin/bash".into()),
            powershell: Some("C:/ps/powershell.exe".into()),
            brew: Some("/opt/homebrew/bin/brew".into()),
            npm: Some("/usr/local/bin/npm".into()),
            winget: Some("C:/winget.exe".into()),
        }
    }

    #[test]
    fn codex_on_a_mac_uses_the_official_script() {
        let p = Vendor::Codex.plan(Os::MacOs, &all()).unwrap();
        assert_eq!(
            p.download.as_deref(),
            Some("https://chatgpt.com/codex/install.sh")
        );
        assert_eq!(p.command, "CODEX_NON_INTERACTIVE=1 /bin/sh install.sh");
        assert!(p.skipped.is_empty());
    }

    #[test]
    fn macos_offers_choice_between_standard_and_homebrew() {
        let plans = Vendor::Claude.plans(Os::MacOs, &all()).unwrap();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].method.name(), "official install script");
        assert_eq!(plans[1].method.name(), "Homebrew");
        assert_eq!(plans[1].command, "brew install --cask claude-code");

        let codex_plans = Vendor::Codex.plans(Os::MacOs, &all()).unwrap();
        assert_eq!(codex_plans.len(), 2);
        assert_eq!(codex_plans[0].method.name(), "official install script");
        assert_eq!(codex_plans[1].method.name(), "Homebrew");

        let chosen = Vendor::Codex
            .plan_for_method(Os::MacOs, &all(), Some("Homebrew"))
            .unwrap();
        assert_eq!(chosen.command, "brew install --cask codex");

        // Without Homebrew installed, only the standard script is offered.
        let no_brew = Prereqs {
            brew: None,
            ..all()
        };
        assert_eq!(Vendor::Claude.plans(Os::MacOs, &no_brew).unwrap().len(), 1);
        // On Linux and Windows, only the single primary plan is returned.
        assert_eq!(Vendor::Claude.plans(Os::Linux, &all()).unwrap().len(), 1);
        assert_eq!(Vendor::Claude.plans(Os::Windows, &all()).unwrap().len(), 1);
        // Agy has no Homebrew formula, so only one plan on macOS.
        assert_eq!(Vendor::Agy.plans(Os::MacOs, &all()).unwrap().len(), 1);
    }

    #[test]
    fn selection_table_per_os_with_missing_prerequisites() {
        let none = Prereqs {
            sh: Some("/bin/sh".into()),
            bash: Some("/bin/bash".into()),
            ..Default::default()
        };
        let brew_only = Prereqs {
            brew: Some("/opt/homebrew/bin/brew".into()),
            ..none.clone()
        };
        let npm_only = Prereqs {
            npm: Some("/usr/bin/npm".into()),
            ..none.clone()
        };
        let cases: &[(Vendor, Os, &Prereqs, Option<&str>)] = &[
            (
                Vendor::Codex,
                Os::MacOs,
                &all(),
                Some("CODEX_NON_INTERACTIVE=1 /bin/sh install.sh"),
            ),
            (
                Vendor::Codex,
                Os::MacOs,
                &brew_only,
                Some("brew install --cask codex"),
            ),
            (Vendor::Codex, Os::Linux, &brew_only, None),
            (
                Vendor::Codex,
                Os::Linux,
                &npm_only,
                Some("npm install -g @openai/codex"),
            ),
            (
                Vendor::Codex,
                Os::Windows,
                &all(),
                Some(
                    "$env:CODEX_NON_INTERACTIVE='1'; C:/ps/powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File install.ps1",
                ),
            ),
            (
                Vendor::Claude,
                Os::MacOs,
                &all(),
                Some("/bin/bash install.sh"),
            ),
            (
                Vendor::Claude,
                Os::Windows,
                &all(),
                Some(
                    "C:/ps/powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File install.ps1",
                ),
            ),
            (
                Vendor::Codex,
                Os::Windows,
                &Prereqs {
                    powershell: None,
                    ..all()
                },
                Some("npm install -g @openai/codex"),
            ),
            (
                Vendor::Claude,
                Os::MacOs,
                &brew_only,
                Some("brew install --cask claude-code"),
            ),
            (
                Vendor::Claude,
                Os::Windows,
                &Prereqs {
                    powershell: None,
                    ..all()
                },
                Some("winget install --exact --id Anthropic.ClaudeCode"),
            ),
            (
                Vendor::Grok,
                Os::Linux,
                &all(),
                Some("/bin/bash install.sh"),
            ),
            (Vendor::Grok, Os::Linux, &npm_only, None),
            (
                Vendor::Gemini,
                Os::MacOs,
                &all(),
                Some("npm install -g @google/gemini-cli"),
            ),
            (
                Vendor::Gemini,
                Os::MacOs,
                &brew_only,
                Some("brew install gemini-cli"),
            ),
            (
                Vendor::Agy,
                Os::Windows,
                &all(),
                Some(
                    "C:/ps/powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File install.ps1",
                ),
            ),
            (Vendor::Agy, Os::MacOs, &all(), Some("/bin/bash install.sh")),
            (Vendor::Agy, Os::Linux, &all(), Some("/bin/bash install.sh")),
            // Its archive needs nothing installed beforehand.
            (
                Vendor::Opencode,
                Os::Windows,
                &none,
                Some(r"%USERPROFILE%\.opencode\bin\opencode.exe"),
            ),
            (
                Vendor::Opencode,
                Os::Linux,
                &all(),
                Some("/bin/bash install.sh"),
            ),
            (
                Vendor::Copilot,
                Os::Windows,
                &all(),
                Some("winget install --exact --id GitHub.Copilot"),
            ),
            (
                Vendor::Copilot,
                Os::MacOs,
                &all(),
                Some("brew install --cask copilot-cli"),
            ),
            (
                Vendor::Copilot,
                Os::Linux,
                &npm_only,
                Some("npm install -g @github/copilot"),
            ),
            // Its script last, when neither package manager is here.
            (
                Vendor::Copilot,
                Os::Linux,
                &Prereqs {
                    downloader: true,
                    ..none.clone()
                },
                Some("GITHUB_TOKEN= PREFIX= VERSION=latest /bin/bash install.sh"),
            ),
            (
                Vendor::Copilot,
                Os::MacOs,
                &Prereqs {
                    brew: None,
                    ..all()
                },
                Some("npm install -g @github/copilot"),
            ),
            (Vendor::Copilot, Os::Linux, &none, None),
        ];
        for (v, os, pre, want) in cases {
            let got = v.plan(*os, pre);
            assert_eq!(
                got.as_ref().ok().map(|p| p.command.as_str()),
                *want,
                "{v:?} on {os:?}: {got:?}"
            );
        }
        let p = Vendor::Codex.plan(Os::MacOs, &brew_only).unwrap();
        assert_eq!(
            p.skipped,
            ["official install script: curl or wget not found"]
        );
        let e = Vendor::Codex.plan(Os::Linux, &none).unwrap_err();
        assert!(e.contains("npm (Node.js) not found"), "{e}");
    }

    /// The commands shown to a user who installs it themselves are the
    /// module table's, per OS, in the automatic order; each script line is
    /// the documented one-liner over the very URL the app would download.
    #[test]
    fn manual_commands_are_the_documented_table() {
        use Os::*;
        let table: &[(Vendor, Os, &[&str])] = &[
            (
                Vendor::Agy,
                MacOs,
                &["curl -fsSL https://antigravity.google/cli/install.sh | bash"],
            ),
            (
                Vendor::Agy,
                Linux,
                &["curl -fsSL https://antigravity.google/cli/install.sh | bash"],
            ),
            (
                Vendor::Agy,
                Windows,
                &[
                    "powershell -ExecutionPolicy ByPass -c \"irm https://antigravity.google/cli/install.ps1 | iex\"",
                ],
            ),
            (
                Vendor::Codex,
                MacOs,
                &[
                    "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
                    "brew install --cask codex",
                    "npm install -g @openai/codex",
                ],
            ),
            (
                Vendor::Codex,
                Linux,
                &[
                    "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
                    "npm install -g @openai/codex",
                ],
            ),
            (
                Vendor::Codex,
                Windows,
                &[
                    "powershell -ExecutionPolicy ByPass -c \"irm https://chatgpt.com/codex/install.ps1 | iex\"",
                    "npm install -g @openai/codex",
                ],
            ),
            (
                Vendor::Claude,
                MacOs,
                &[
                    "curl -fsSL https://claude.ai/install.sh | bash",
                    "brew install --cask claude-code",
                    "npm install -g @anthropic-ai/claude-code",
                ],
            ),
            (
                Vendor::Claude,
                Linux,
                &[
                    "curl -fsSL https://claude.ai/install.sh | bash",
                    "npm install -g @anthropic-ai/claude-code",
                ],
            ),
            (
                Vendor::Claude,
                Windows,
                &[
                    "powershell -ExecutionPolicy ByPass -c \"irm https://claude.ai/install.ps1 | iex\"",
                    "winget install Anthropic.ClaudeCode",
                    "npm install -g @anthropic-ai/claude-code",
                ],
            ),
            (
                Vendor::Grok,
                MacOs,
                &["curl -fsSL https://x.ai/cli/install.sh | bash"],
            ),
            (
                Vendor::Grok,
                Linux,
                &["curl -fsSL https://x.ai/cli/install.sh | bash"],
            ),
            (
                Vendor::Grok,
                Windows,
                &[
                    "powershell -ExecutionPolicy ByPass -c \"irm https://x.ai/cli/install.ps1 | iex\"",
                ],
            ),
            (
                Vendor::Gemini,
                MacOs,
                &[
                    "npm install -g @google/gemini-cli",
                    "brew install gemini-cli",
                ],
            ),
            (
                Vendor::Gemini,
                Linux,
                &[
                    "npm install -g @google/gemini-cli",
                    "brew install gemini-cli",
                ],
            ),
            (
                Vendor::Gemini,
                Windows,
                &["npm install -g @google/gemini-cli"],
            ),
            (
                Vendor::Opencode,
                MacOs,
                &[
                    "curl -fsSL https://opencode.ai/v2/install | bash",
                    "brew install anomalyco/tap/opencode-v2",
                    "npm install -g @opencode/cli",
                ],
            ),
            (
                Vendor::Opencode,
                Linux,
                &[
                    "curl -fsSL https://opencode.ai/v2/install | bash",
                    "brew install anomalyco/tap/opencode-v2",
                    "npm install -g @opencode/cli",
                ],
            ),
            (
                Vendor::Opencode,
                Windows,
                &[
                    r#"$d="$env:USERPROFILE\.opencode\bin"; $z="$env:TEMP\opencode.zip"; Invoke-WebRequest https://opencode.ai/update/api/latest/cli/opencode/opencode-windows-x64.zip -OutFile $z; Expand-Archive $z $d -Force; $p=[Environment]::GetEnvironmentVariable('Path','User'); if (";$p;" -notlike "*;$d;*") { [Environment]::SetEnvironmentVariable('Path', "$p;$d", 'User') }"#,
                    "npm install -g @opencode/cli",
                ],
            ),
            (
                Vendor::Copilot,
                MacOs,
                &[
                    "brew install --cask copilot-cli",
                    "npm install -g @github/copilot",
                    "curl -fsSL https://gh.io/copilot-install | bash",
                ],
            ),
            (
                Vendor::Copilot,
                Linux,
                &[
                    "brew install --cask copilot-cli",
                    "npm install -g @github/copilot",
                    "curl -fsSL https://gh.io/copilot-install | bash",
                ],
            ),
            (
                Vendor::Copilot,
                Windows,
                &[
                    "winget install GitHub.Copilot",
                    "npm install -g @github/copilot",
                ],
            ),
        ];
        for v in Vendor::ALL {
            for os in Os::ALL {
                let want = table
                    .iter()
                    .find(|(tv, to, _)| *tv == v && *to == os)
                    .unwrap_or_else(|| panic!("{v:?} on {os:?} missing from the table"))
                    .2;
                let got: Vec<_> = v.manual(os).into_iter().map(|c| c.line).collect();
                assert_eq!(got, want, "{v:?} on {os:?}");
                for m in v.methods(os) {
                    if let Method::Script(s) = &m {
                        assert!(s.doc_line.contains(&s.url), "{}", s.doc_line);
                        let pipe = match s.interpreter {
                            Interpreter::Sh => " | sh",
                            Interpreter::Bash => " | bash",
                            Interpreter::PowerShell => " | iex",
                        };
                        assert!(s.doc_line.contains(pipe), "{}", s.doc_line);
                    }
                    if let Method::Archive(a) = &m {
                        assert!(a.doc_line.contains(&a.url), "{}", a.doc_line);
                        assert!(a.doc_line.contains("Expand-Archive"), "{}", a.doc_line);
                    }
                }
            }
        }
        // This computer's OS first; an OS without any method is left out.
        let all = Vendor::Opencode.manual_all(Os::Linux);
        assert_eq!(
            all.iter().map(|(os, _)| *os).collect::<Vec<_>>(),
            [Os::Linux, Os::MacOs, Os::Windows]
        );
        assert_eq!(Vendor::Codex.manual_all(Os::Windows)[0].0, Os::Windows);
        assert_eq!(Vendor::Codex.sign_in_command(), Some("codex login"));
        assert_eq!(Vendor::Claude.sign_in_command(), Some("claude auth login"));
        assert_eq!(Vendor::Grok.sign_in_command(), None);
        assert_eq!(Vendor::Codex.npm_package(), Some("@openai/codex"));
        assert_eq!(Vendor::Grok.npm_package(), None);
        assert_eq!(Vendor::Copilot.sign_in_command(), None);
        assert_eq!(Vendor::Copilot.npm_package(), Some("@github/copilot"));
        assert_eq!(Vendor::for_choice("copilot-cli"), Some(Vendor::Copilot));
        assert_eq!(Vendor::Copilot.program(), "copilot");
    }

    /// An old npm global: removed with its own Node's npm first on PATH
    /// (text only). A copy that is not an npm global gets no hint.
    #[cfg(unix)]
    #[test]
    fn an_old_npm_global_gets_its_own_uninstall_line() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir
            .path()
            .join("v20/lib/node_modules/@openai/codex/bin/codex.js");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, "").unwrap();
        let bin = dir.path().join("v20/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&target, bin.join("codex")).unwrap();
        assert_eq!(
            uninstall_hint(Vendor::Codex, &bin.join("codex")).unwrap(),
            format!(
                "PATH=\"{}:$PATH\" npm uninstall -g @openai/codex",
                bin.display()
            )
        );
        let plain = dir.path().join("codex");
        std::fs::write(&plain, "").unwrap();
        assert_eq!(uninstall_hint(Vendor::Codex, &plain), None);
        assert_eq!(uninstall_hint(Vendor::Grok, &bin.join("codex")), None);
    }

    #[test]
    fn scripts_come_from_pinned_hosts_only() {
        for v in Vendor::ALL {
            for os in [Os::MacOs, Os::Linux, Os::Windows] {
                for m in v.methods(os) {
                    if let Method::Script(s) = m {
                        let refs: Vec<&str> = s.hosts.iter().map(String::as_str).collect();
                        assert!(
                            pinned(&url::Url::parse(&s.url).unwrap(), &refs),
                            "{}",
                            s.url
                        );
                    }
                }
            }
        }
        // A script on a host shared with other accounts: only its
        // vendor's folder of that host, and only for that script.
        let copilot = Vendor::Copilot
            .methods(Os::Linux)
            .into_iter()
            .find_map(|m| match m {
                Method::Script(s) => Some(s),
                _ => None,
            })
            .unwrap();
        let from = |u: &str| served_from_vendor(&url::Url::parse(u).unwrap(), &copilot);
        assert!(from(
            "https://raw.githubusercontent.com/github/copilot-cli/refs/heads/main/install.sh"
        ));
        assert!(!from(
            "https://raw.githubusercontent.com/other/copilot-cli/main/install.sh"
        ));
        assert!(!from(
            "https://raw.githubusercontent.com/github/copilot-cli-x/main/install.sh"
        ));
        assert!(!from(
            "https://raw.githubusercontent.com/github/copilot-cli/../../other/x/install.sh"
        ));
        assert!(!from(
            "https://raw.githubusercontent.com/github/copilot-cli/%2e%2e/%2e%2e/other/install.sh"
        ));
        assert!(!from("https://gh.io/copilot-install"));
        assert!(!from(
            "https://gist.githubusercontent.com/github/copilot-cli/install.sh"
        ));
        for v in Vendor::ALL {
            for os in Os::ALL {
                for m in v.methods(os) {
                    if let Method::Script(s) = m {
                        assert_eq!(s.final_path_prefix.is_some(), v == Vendor::Copilot, "{v:?}");
                    }
                }
            }
        }
        let hosts = &["chatgpt.com", "releases.openai.com"];
        let ok = |u: &str| pinned(&url::Url::parse(u).unwrap(), hosts);
        assert!(ok("https://releases.openai.com/codex/install.sh"));
        assert!(!ok("http://chatgpt.com/codex/install.sh"));
        assert!(!ok("https://chatgpt.com.evil.example/codex/install.sh"));
        assert!(!ok("https://evil.chatgpt.com/install.sh"));
        assert!(!ok("https://user@chatgpt.com/install.sh"));
        assert!(!ok("https://chatgpt.com:8443/install.sh"));
        assert!(!ok("https://raw.githubusercontent.com/x/install.sh"));
    }

    /// Network (GitHub's hosts only); nothing is run. The documented link
    /// is followed to the vendor's folder of the shared host and the
    /// script is the bash one read for the decision entry.
    #[tokio::test]
    #[ignore = "network"]
    async fn the_copilot_script_is_fetched_through_its_redirect() {
        let script = Vendor::Copilot
            .methods(Os::Linux)
            .into_iter()
            .find_map(|m| match m {
                Method::Script(s) => Some(s),
                _ => None,
            })
            .unwrap();
        let fetched = fetch_script(&script).await.unwrap();
        let text = String::from_utf8(fetched.bytes).unwrap();
        assert!(text.starts_with("#!/usr/bin/env bash"), "{:.40}", text);
        assert!(text.contains("${PREFIX:-$HOME/.local}"));
        assert!(text.contains("[ -n \"$GITHUB_TOKEN\" ]"));
        assert!(text.contains("[ \"${VERSION}\" = \"latest\" ]"));
        // Without the path pin's folder the same link is refused.
        let other = Script {
            final_path_prefix: Some("/github/another-repository/".into()),
            ..script
        };
        assert!(matches!(
            fetch_script(&other).await,
            Err(InstallError::NotPinned(at)) if at.starts_with("raw.githubusercontent.com/github/copilot-cli/")
        ));
    }

    #[tokio::test]
    async fn an_unpinned_script_is_refused_before_any_request() {
        let s = Script {
            url: "https://127.0.0.1:1/install.sh".into(),
            hosts: vec!["chatgpt.com".into()],
            final_path_prefix: None,
            interpreter: Interpreter::Sh,
            env: vec![],
            doc_line: String::new(),
        };
        assert!(matches!(
            fetch_script(&s).await,
            Err(InstallError::NotPinned(h)) if h == "127.0.0.1"
        ));
    }

    #[test]
    fn failures_in_plain_words() {
        assert!(matches!(
            classify(Some(6), "curl: (6) Could not resolve host: chatgpt.com"),
            InstallError::Network(_)
        ));
        assert!(matches!(
            classify(Some(1), "mkdir: /Users/x/.local/bin: Permission denied"),
            InstallError::Permission(_)
        ));
        let e = classify(Some(2), "a\nb\n\nboom\n");
        assert_eq!(
            e,
            InstallError::Failed {
                code: Some(2),
                tail: "a / b / boom".into()
            }
        );
        assert!(e.message(cs_lang::Lang::French).contains("code 2"));
    }

    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    /// An npm plan run against a fake `npm` that "installs" a fake codex
    /// into the home's `~/.local/bin`: the output streams, the program is
    /// found again afterwards. Nothing real is installed.
    #[cfg(unix)]
    #[tokio::test]
    async fn runs_a_plan_streams_output_and_finds_the_program() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("tools");
        std::fs::create_dir_all(&bin).unwrap();
        let local = home.path().join(".local/bin");
        let fake = script(
            &bin,
            "codex-build",
            "if [ \"$1\" = login ]; then echo 'Not logged in'; exit 1; fi\necho 'codex-cli 0.170.0'\n",
        );
        let npm = script(
            &bin,
            "npm",
            &format!(
                "echo \"npm $*\"\necho warning >&2\nmkdir -p '{0}'\ncp '{1}' '{0}/codex'\n",
                local.display(),
                fake.display()
            ),
        );
        let plan = Vendor::Codex
            .plan(
                Os::Linux,
                &Prereqs {
                    npm: Some(npm),
                    ..Default::default()
                },
            )
            .unwrap();
        let lines = Mutex::new(Vec::new());
        let found = run(
            &plan,
            home.path(),
            &[bin.clone(), "/usr/bin".into(), "/bin".into()],
            &|l| lines.lock().unwrap().push(l.to_string()),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(found, local.join("codex"));
        let lines = lines.into_inner().unwrap();
        assert!(
            lines.contains(&"npm install -g @openai/codex".to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"warning".to_string()), "{lines:?}");
        assert!(!on_path(&found, &[bin]));
        // Detected again: version above the minimum, not signed in, and
        // the one command to sign in.
        let cwd = tempfile::tempdir().unwrap();
        // Confined to the temporary home: the fake is signed out, so a
        // search of the whole system would go on and run a real copy.
        let st = super::super::discover::probe_in(
            super::super::CliKind::Codex,
            None,
            home.path(),
            cwd.path(),
            super::super::discover::Scope::HomeOnly,
        )
        .await;
        assert_eq!(st.path.as_deref(), Some(found.to_str().unwrap()));
        assert_eq!(st.version.as_deref(), Some("0.170.0"));
        assert_eq!(st.logged_in, Some(false));
        assert_eq!(st.problem.as_deref(), Some("cli-not-logged-in"));
        assert_eq!(st.login_command, "codex login");
    }

    /// An old copy first in the search order (`~/.local/bin`) and the
    /// installer writing elsewhere (`~/.npm-global/bin`): the fresh copy is
    /// the one returned.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_fresh_copy_wins_over_an_older_one_found_first() {
        let home = tempfile::tempdir().unwrap();
        let local = home.path().join(".local/bin");
        std::fs::create_dir_all(&local).unwrap();
        let stale = script(&local, "codex", "echo 'codex-cli 0.115.0'\n");
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600 * 24 * 200))
            .unwrap();
        let fresh_dir = home.path().join(".npm-global/bin");
        let tools = home.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let npm = script(
            &tools,
            "npm",
            &format!(
                "mkdir -p '{0}'\nprintf '#!/bin/sh\\necho codex-cli 0.170.0\\n' > '{0}/codex'\nchmod 755 '{0}/codex'\n",
                fresh_dir.display()
            ),
        );
        let plan = Vendor::Codex
            .plan(
                Os::Linux,
                &Prereqs {
                    npm: Some(npm),
                    ..Default::default()
                },
            )
            .unwrap();
        let found = run(
            &plan,
            home.path(),
            &[tools, "/usr/bin".into(), "/bin".into()],
            &|_| {},
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(found, fresh_dir.join("codex"));
        assert_eq!(Vendor::Codex.candidates(home.path())[0], stale);
        assert_eq!(
            first_on_path("codex", &[local.clone(), fresh_dir.clone()]),
            Some(stale)
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failing_or_cancelled_installer_is_explained() {
        let home = tempfile::tempdir().unwrap();
        let npm = script(
            home.path(),
            "npm",
            "echo 'npm ERR! code EACCES' >&2\nexit 243\n",
        );
        let plan = Vendor::Gemini
            .plan(
                Os::Linux,
                &Prereqs {
                    npm: Some(npm),
                    ..Default::default()
                },
            )
            .unwrap();
        let dirs = [PathBuf::from("/usr/bin"), PathBuf::from("/bin")];
        let e = run(
            &plan,
            home.path(),
            &dirs,
            &|_| {},
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(matches!(e, InstallError::Permission(_)), "{e:?}");

        let slow = script(home.path(), "npm2", "sleep 30\n");
        let plan = InstallPlan {
            program: slow,
            ..plan
        };
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            c.cancel();
        });
        let e = run(&plan, home.path(), &dirs, &|_| {}, &cancel)
            .await
            .unwrap_err();
        assert_eq!(e, InstallError::Cancelled);
    }

    #[tokio::test]
    async fn gemini_is_found_in_a_home_bin() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join(&super::super::platform::program_names("gemini")[0]);
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(Vendor::Gemini.locate(home.path(), None).await, Some(exe));
    }

    /// Windows: an old npm global (`<prefix>\codex.cmd` beside
    /// `<prefix>\node_modules\@openai\codex`) gets a PowerShell line with
    /// that prefix first on PATH; anything else gets none.
    #[cfg(windows)]
    #[test]
    fn windows_npm_global_uninstall_line() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("it's npm");
        std::fs::create_dir_all(prefix.join(r"node_modules\@openai\codex")).unwrap();
        std::fs::write(prefix.join("codex.cmd"), "").unwrap();
        assert_eq!(
            uninstall_hint(Vendor::Codex, &prefix.join("codex.cmd")).unwrap(),
            format!(
                "$env:Path = '{};' + $env:Path; npm uninstall -g @openai/codex",
                prefix.display().to_string().replace('\'', "''")
            )
        );
        std::fs::write(prefix.join("codex.exe"), "").unwrap();
        assert_eq!(
            uninstall_hint(Vendor::Codex, &prefix.join("codex.exe")),
            None
        );
        assert_eq!(
            uninstall_hint(Vendor::Claude, &prefix.join("codex.cmd")),
            None
        );
    }

    /// Windows: an npm plan run against a fake `npm.cmd` (Python behind
    /// the shim shape `launch` reads) that "installs" a fake codex into
    /// `~/.local/bin`: stdout and stderr lines both stream, the program is
    /// found again. Then a slow installer is cancelled and its job killed.
    /// Nothing real is installed.
    #[cfg(windows)]
    #[tokio::test]
    async fn windows_runs_a_plan_streams_both_pipes_and_cancels() {
        let Some(py) = super::super::test_python() else {
            eprintln!("skipped: no python.exe found");
            return;
        };
        let home = tempfile::tempdir().unwrap();
        let tools = home.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let local = home.path().join(".local/bin");
        let codex_py = tools.join("codex-build.py");
        std::fs::write(
            &codex_py,
            "import sys\nif sys.argv[1:2] == ['login']:\n    print('Not logged in'); sys.exit(1)\nprint('codex-cli 0.170.0')\n",
        )
        .unwrap();
        let npm = super::super::fake_program(
            &py,
            &tools,
            "npm",
            &format!(
                "import os, sys\nprint('npm ' + ' '.join(sys.argv[1:]), flush=True)\n\
                 print('warning', file=sys.stderr, flush=True)\n\
                 os.makedirs(r'{local}', exist_ok=True)\n\
                 open(os.path.join(r'{local}', 'codex.cmd'), 'w').write(r'@\"{py}\" -I \"{codex}\" %*' + '\\r\\n')\n",
                local = local.display(),
                py = py.display(),
                codex = codex_py.display(),
            ),
        );
        let plan = Vendor::Codex
            .plan(
                Os::Windows,
                &Prereqs {
                    npm: Some(npm),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(plan.command, "npm install -g @openai/codex");
        let lines = Mutex::new(Vec::new());
        let found = run(
            &plan,
            home.path(),
            std::slice::from_ref(&tools),
            &|l| lines.lock().unwrap().push(l.to_string()),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(found, local.join("codex.cmd"));
        let lines = lines.into_inner().unwrap();
        assert!(
            lines.contains(&"npm install -g @openai/codex".to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"warning".to_string()), "{lines:?}");
        let cwd = tempfile::tempdir().unwrap();
        let st = super::super::discover::probe(
            super::super::CliKind::Codex,
            Some(found.to_str().unwrap()),
            home.path(),
            cwd.path(),
        )
        .await;
        assert_eq!(st.version.as_deref(), Some("0.170.0"));
        assert_eq!(st.problem.as_deref(), Some("cli-not-logged-in"));

        // A slow installer that starts a child of its own: cancelled, both die.
        let marker = home.path().join("grandchild-alive");
        let slow = super::super::fake_program(
            &py,
            &tools,
            "slow",
            &format!(
                "import subprocess, sys, time\n\
                 subprocess.Popen([sys.executable, '-c', 'import time\\nfor i in range(60):\\n    open(r\"{m}\", \"w\").write(str(i)); time.sleep(0.2)'])\n\
                 time.sleep(30)\n",
                // Forward slashes: the path sits in a Python string literal.
                m = marker.display().to_string().replace('\\', "/")
            ),
        );
        let plan = InstallPlan {
            program: slow,
            ..plan
        };
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        // Cancel once the grandchild is seen running, not after a fixed delay:
        // under the suite's load two Python starts took more than 1.5 s
        // (2026-11-27) and the cancel came before the grandchild existed.
        let started = marker.clone();
        tokio::spawn(async move {
            for _ in 0..250 {
                if started.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            c.cancel();
        });
        let e = run(&plan, home.path(), &[tools], &|_| {}, &cancel)
            .await
            .unwrap_err();
        assert_eq!(e, InstallError::Cancelled);
        assert!(marker.exists(), "the grandchild had started");
        let seen = std::fs::read_to_string(&marker).unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap(),
            seen,
            "the installer's own child was killed with it (job object)"
        );
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in entries {
                z.start_file(*name, o).unwrap();
                z.write_all(data).unwrap();
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    /// The program at the archive's root is extracted, over an older copy;
    /// an archive without it, or with it only in a sub-folder, is refused
    /// and leaves the folder as it was.
    #[test]
    fn an_archive_gives_its_program_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let into = tmp.path().join("home").join(".opencode").join("bin");
        let never = CancellationToken::new();
        let write = |name: &str, bytes: Vec<u8>| {
            let p = tmp.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let good = write(
            "good.zip",
            zip_of(&[("opencode.exe", b"new program"), ("README", b"text")]),
        );
        std::fs::create_dir_all(&into).unwrap();
        std::fs::write(into.join("opencode.exe"), b"old").unwrap();
        let got = unpack(&good, "opencode.exe", &into, &never).unwrap();
        assert_eq!(got, into.join("opencode.exe"));
        assert_eq!(std::fs::read(&got).unwrap(), b"new program");
        let names: Vec<_> = std::fs::read_dir(&into)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["opencode.exe"], "only the program, no leftover");

        for (name, entries) in [
            ("none.zip", vec![("other.exe", &b"x"[..])]),
            ("nested.zip", vec![("bin/opencode.exe", &b"x"[..])]),
        ] {
            let bad = write(name, zip_of(&entries));
            let e = unpack(&bad, "opencode.exe", &into, &never).unwrap_err();
            assert!(
                matches!(&e, InstallError::Failed { tail, .. } if tail.contains("opencode.exe")),
                "{name}: {e:?}"
            );
            assert_eq!(
                std::fs::read(into.join("opencode.exe")).unwrap(),
                b"new program"
            );
        }
        let page = write("page.zip", b"<html>not found</html>".to_vec());
        assert!(unpack(&page, "opencode.exe", &into, &never).is_err());

        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert_eq!(
            unpack(&good, "opencode.exe", &into, &cancelled).unwrap_err(),
            InstallError::Cancelled
        );
        assert!(!into.join("opencode.exe.part").exists());
    }

    /// The plan shown for an archive names the URL, the file and the folder,
    /// runs nothing, and its host is pinned.
    #[test]
    fn opencode_on_windows_is_its_archive_then_npm() {
        let p = Vendor::Opencode
            .plan(Os::Windows, &Prereqs::default())
            .unwrap();
        let Method::Archive(a) = &p.method else {
            panic!("{:?}", p.method)
        };
        assert_eq!(p.method.name(), "official archive");
        assert_eq!(
            p.download.as_deref(),
            Some("https://opencode.ai/update/api/latest/cli/opencode/opencode-windows-x64.zip")
        );
        assert_eq!(a.file, "opencode.exe");
        assert_eq!(a.into, r"%USERPROFILE%\.opencode\bin");
        assert!(p.args.is_empty() && p.env.is_empty());
        let url = url::Url::parse(&a.url).unwrap();
        assert!(pinned(&url, &["opencode.ai"]));
        assert!(!pinned(&url, &["opencode.ai.example.org"]));
        assert!(
            Vendor::Opencode.ensure_path(),
            "the host adds the folder to PATH"
        );
        let methods: Vec<_> = Vendor::Opencode
            .methods(Os::Windows)
            .iter()
            .map(Method::name)
            .collect();
        assert_eq!(methods, ["official archive", "npm"]);
    }

    /// The real archive, through its redirect, into a temporary folder (not
    /// the user's): network, about 136 MB. `cargo test -p cs-agent
    /// opencode_archive_is_fetched -- --ignored`.
    #[tokio::test]
    #[ignore = "network: downloads opencode's Windows archive"]
    async fn opencode_archive_is_fetched_and_holds_its_program() {
        let Method::Archive(a) = Vendor::Opencode.methods(Os::Windows).remove(0) else {
            panic!("opencode's first Windows method is its archive")
        };
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("archive.zip");
        let saved = fetch_archive(&a, &zip_path, &|l| eprintln!("{l}"))
            .await
            .unwrap();
        eprintln!("{} bytes, sha256 {}", saved.bytes, saved.sha256);
        let into = tmp.path().join("bin");
        let got = unpack(&zip_path, &a.file, &into, &CancellationToken::new()).unwrap();
        assert!(std::fs::metadata(&got).unwrap().len() > 1024 * 1024);
    }
}
