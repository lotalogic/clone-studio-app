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

//! Finding a CLI and saying whether it can be used: its path, version and
//! sign-in state.
//!
//! An app started from the Finder does not get the user's shell PATH (nvm,
//! `~/.local/bin`...), so the program is looked for in order: the path the
//! user entered in the settings (then only that one); the usual install
//! locations (`~/.local/bin`, the vendors' own folders, every nvm Node
//! newest first, the other package managers' folders, Homebrew); the app's
//! PATH; then `command -v` in a login shell. On Windows: in each folder the
//! native `.exe` before an npm `.cmd` shim; the vendors' folders
//! (`%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`, WinGet's links), npm's
//! `%APPDATA%\npm`, nvm-windows, fnm, Volta, pnpm, scoop; and the user's
//! PATH read from the registry instead of a login shell. Several copies may exist (an
//! old npm global under a Node that is no longer the active one, next to a
//! fresh install): each one found is run (`--version`, then the sign-in
//! check) and the first usable one wins, else the most nearly usable one
//! (signed out, then too old, then one that does not run). Every copy is
//! logged with its version and why it cannot be used. The sign-in state
//! comes from each CLI's own status command (`claude auth status`, `codex
//! login status`), never from its credential files.

use serde::Serialize;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::process::{Spawn, output};
use super::{CliKind, Version, command};

/// `CliStatus` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliStatus {
    /// The program was found.
    pub installed: bool,
    pub path: Option<String>,
    /// As the program reports it, e.g. "2.1.330".
    pub version: Option<String>,
    pub minimum_version: String,
    /// `true` when signed in, `false` when not, `None` when it could not be
    /// told.
    pub logged_in: Option<bool>,
    /// How it is signed in, without any identity: "claude.ai (max)",
    /// "ChatGPT", "API key".
    pub account: Option<String>,
    /// Everything needed for a turn is there.
    pub usable: bool,
    /// Why not (`AssistantErrorKind`): `cli-not-found`, `cli-too-old`,
    /// `cli-not-logged-in`; `None` when usable.
    pub problem: Option<String>,
    /// The problem in English, with the command to run.
    pub message: Option<String>,
    /// What to run in a terminal to sign in.
    pub login_command: String,
    /// When this was checked (Unix ms).
    pub checked_at: u64,
}

/// Where discovery may look for a CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    /// The usual places, the PATH, then the login shell (or the registry's
    /// PATH on Windows): the app's search.
    #[default]
    System,
    /// Only the folders under `home`: no environment variable, no system
    /// folder, no PATH, no login shell. For tests, whose `home` is a
    /// temporary folder: a real copy installed on the machine can never be
    /// found, so never run (a real turn would bill the user's account).
    HomeOnly,
}

/// Where each CLI is usually installed, for `home`. Order matters: the
/// first that exists and runs wins.
pub fn common_locations(kind: CliKind, home: &Path) -> Vec<PathBuf> {
    locations(kind, home, Scope::System)
}

fn locations(kind: CliKind, home: &Path, scope: Scope) -> Vec<PathBuf> {
    let system = scope == Scope::System;
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| system && !v.is_empty())
            .map(PathBuf::from)
    };
    let vendor = match kind {
        CliKind::Claude => super::install::Vendor::Claude,
        CliKind::Codex => super::install::Vendor::Codex,
        CliKind::Agy => super::install::Vendor::Agy,
        CliKind::Opencode => super::install::Vendor::Opencode,
    };
    let mut dirs = super::catalog::install_dirs(vendor, home, scope);
    let mut push_unique = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    push_unique(home.join(".local/bin"));
    if kind == CliKind::Claude {
        push_unique(home.join(".claude/local"));
    }
    if kind == CliKind::Codex {
        push_unique(home.join(".codex/packages/standalone/current/bin"));
    }
    if cfg!(windows) {
        // The vendors' Windows installers and the package managers' global
        // folders (each checked to exist by the caller).
        if let Some(local) = env("LOCALAPPDATA") {
            if kind == CliKind::Codex {
                push_unique(local.join(r"Programs\OpenAI\Codex\bin"));
            }
            // WinGet's links for portable packages (Anthropic.ClaudeCode).
            push_unique(local.join(r"Microsoft\WinGet\Links"));
        }
        // npm's default global prefix.
        if let Some(roaming) = env("APPDATA") {
            push_unique(roaming.join("npm"));
        }
        if system {
            for d in windows_node_dirs() {
                push_unique(d);
            }
        }
    }
    // nvm: every installed Node, newest first.
    if let Ok(rd) = std::fs::read_dir(home.join(".nvm/versions/node")) {
        let mut versions: Vec<(Option<Version>, PathBuf)> = rd
            .filter_map(Result::ok)
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (Version::find(&name), e.path().join("bin"))
            })
            .collect();
        versions.sort_by_key(|v| std::cmp::Reverse(v.0));
        for (_, p) in versions {
            push_unique(p);
        }
    }
    for dir in [
        ".npm-global/bin",
        ".volta/bin",
        ".bun/bin",
        "Library/pnpm",
        ".cargo/bin",
    ] {
        push_unique(home.join(dir));
    }
    if cfg!(windows) {
        if let Some(local) = env("LOCALAPPDATA") {
            push_unique(local.join(r"Volta\bin"));
            push_unique(local.join("pnpm"));
        }
        push_unique(
            env("SCOOP")
                .unwrap_or_else(|| home.join("scoop"))
                .join("shims"),
        );
    } else if system {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            push_unique(PathBuf::from(dir));
        }
    }
    let names = super::platform::program_names(kind.program());
    dirs.iter()
        // Rebuilt from its components: one separator style on Windows
        // (`.local/bin` joined to `C:\Users\u` shows both otherwise).
        .flat_map(|d| names.iter().map(move |n| d.join(n).components().collect()))
        .collect()
}

/// Windows Node managers' folders, where an npm global's shim lands:
/// nvm-windows (the active Node's link, then every installed version,
/// newest first), fnm (every version), and Node's own installer folder.
fn windows_node_dirs() -> Vec<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let versions = |dir: PathBuf, sub: &str| -> Vec<PathBuf> {
        let mut v: Vec<(Option<Version>, PathBuf)> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('v'))
            .map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (Version::find(&name), e.path().join(sub))
            })
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse(e.0));
        v.into_iter().map(|(_, p)| p).collect()
    };
    let mut out = Vec::new();
    if let Some(link) = env("NVM_SYMLINK") {
        out.push(link);
    }
    if let Some(nvm) = env("NVM_HOME") {
        out.extend(versions(nvm, ""));
    }
    if let Some(fnm) = env("FNM_DIR").or_else(|| env("APPDATA").map(|a| a.join("fnm"))) {
        out.extend(versions(fnm.join("node-versions"), "installation"));
    }
    if let Some(pf) = env("ProgramFiles") {
        out.push(pf.join("nodejs"));
    }
    out
}

pub(super) fn is_executable(p: &Path) -> bool {
    super::platform::is_executable(p)
}

/// `paths` without the copies that are the same file (a link and its
/// target, a folder listed twice), first kept.
pub(super) fn distinct(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
        .collect()
}

/// Every copy of `kind` in the usual places, then on the app's PATH (on
/// Windows also the user's PATH as the registry has it now), in search
/// order (the login shell is asked only when none of them can be used).
pub fn candidates(kind: CliKind, home: &Path) -> Vec<PathBuf> {
    candidates_in(kind, home, Scope::System)
}

/// [`candidates`] within `scope`: with [`Scope::HomeOnly`] only the usual
/// places under `home`, never the PATH.
pub fn candidates_in(kind: CliKind, home: &Path, scope: Scope) -> Vec<PathBuf> {
    let names = super::platform::program_names(kind.program());
    let path_dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .filter(|_| scope == Scope::System)
        .map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain(
            (scope == Scope::System)
                .then(super::platform::registry_path)
                .unwrap_or_default(),
        )
        .filter(|d| d.is_absolute())
        .collect();
    let on_path: Vec<PathBuf> = path_dirs
        .iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .collect();
    distinct(
        locations(kind, home, scope)
            .into_iter()
            .chain(on_path)
            .filter(|p| is_executable(p)),
    )
}

/// The version an npm-installed copy declares in its `package.json`, for
/// telling the user which old copy was found when it does not even run.
pub fn package_version(path: &Path) -> Option<String> {
    let real = std::fs::canonicalize(path).ok()?;
    real.ancestors().skip(1).take(4).find_map(|dir| {
        let text = std::fs::read_to_string(dir.join("package.json")).ok()?;
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        v.get("name")?;
        Version::find(v.get("version")?.as_str()?).map(|v| v.to_string())
    })
}

/// `command -v <program>` in the user's login shell (`$SHELL -l`, else
/// zsh), for installs in places the list does not know. The program name
/// is a constant, never user input. Windows has no login shell: the user's
/// PATH as the registry has it now (an installer that just ran changed it
/// there) is searched instead, as `where.exe` would.
async fn login_shell_which(kind: CliKind, home: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        return super::platform::find_in(kind.program(), &super::platform::registry_path());
    }
    let shell = std::env::var_os("SHELL")
        .filter(|s| Path::new(s).is_absolute())
        .unwrap_or_else(|| OsString::from("/bin/zsh"));
    let spawn = Spawn {
        program: PathBuf::from(shell),
        args: vec![
            "-l".into(),
            "-c".into(),
            format!("command -v {}", kind.program()).into(),
        ],
        env: vec![
            ("HOME".into(), home.as_os_str().to_owned()),
            ("PATH".into(), "/usr/bin:/bin:/usr/sbin:/sbin".into()),
            ("USER".into(), std::env::var_os("USER").unwrap_or_default()),
        ],
        cwd: home.to_path_buf(),
        stdin: None,
    };
    let (code, out, _) = output(&spawn, Duration::from_secs(5), 64 * 1024)
        .await
        .ok()?;
    if code != Some(0) {
        return None;
    }
    out.lines()
        .map(str::trim)
        .find(|l| l.starts_with('/'))
        .map(PathBuf::from)
        .filter(|p| is_executable(p))
}

/// The program to run: `configured` if set (it must exist), else the first
/// copy found in the usual places or on PATH, else the login shell's
/// answer. Not checked: [`probe`] picks the usable copy among several.
pub async fn locate(kind: CliKind, configured: Option<&str>, home: &Path) -> Option<PathBuf> {
    if let Some(c) = configured.map(str::trim).filter(|c| !c.is_empty()) {
        let p = PathBuf::from(c);
        return (p.is_absolute() && is_executable(&p)).then_some(p);
    }
    if let Some(p) = candidates(kind, home).into_iter().next() {
        return Some(p);
    }
    login_shell_which(kind, home).await
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Reads `claude auth status` (JSON). Only `loggedIn`, `authMethod` and
/// `subscriptionType` are read: the rest (e-mail, organisation) is ignored
/// and never logged.
pub fn parse_claude_auth(stdout: &str) -> (Option<bool>, Option<String>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(stdout.trim()) else {
        return (None, None);
    };
    let logged = v.get("loggedIn").and_then(|b| b.as_bool());
    let method = v.get("authMethod").and_then(|s| s.as_str());
    let plan = v.get("subscriptionType").and_then(|s| s.as_str());
    let account = match (method, plan) {
        (Some("none"), _) | (None, _) => None,
        (Some(m), Some(p)) => Some(format!("{m} ({p})")),
        (Some(m), None) => Some(m.to_string()),
    };
    (logged, account)
}

/// Reads `codex login status` (text, exit 0 when signed in).
pub fn parse_codex_login(
    code: Option<i32>,
    stdout: &str,
    stderr: &str,
) -> (Option<bool>, Option<String>) {
    let text = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if text.contains("not logged in") {
        return (Some(false), None);
    }
    if code == Some(0) && text.contains("logged in") {
        let account = if text.contains("chatgpt") {
            Some("ChatGPT".to_string())
        } else if text.contains("api key") {
            Some("API key".to_string())
        } else {
            None
        };
        return (Some(true), account);
    }
    (None, None)
}

/// Checks `kind`: where it is, its version, whether it is signed in.
/// `cwd`: an empty directory to run it from (never a repository). With a
/// configured path only that copy is checked; otherwise every copy found,
/// the first usable one winning (see the module doc).
pub async fn probe(kind: CliKind, configured: Option<&str>, home: &Path, cwd: &Path) -> CliStatus {
    probe_in(kind, configured, home, cwd, Scope::System).await
}

/// [`probe`] within `scope` (a configured path is checked whatever it is).
pub async fn probe_in(
    kind: CliKind,
    configured: Option<&str>,
    home: &Path,
    cwd: &Path,
    scope: Scope,
) -> CliStatus {
    if let Some(c) = configured.map(str::trim).filter(|c| !c.is_empty()) {
        let p = PathBuf::from(c);
        let path = (p.is_absolute() && is_executable(&p)).then_some(p);
        return match path {
            Some(p) => probe_one(kind, &p, home, cwd).await,
            None => not_found(kind),
        };
    }
    let paths = candidates_in(kind, home, scope);
    let mut best = choose(kind, &paths, home, cwd).await;
    if scope == Scope::System
        && !best.as_ref().is_some_and(|b| b.usable)
        && let Some(p) = login_shell_which(kind, home).await
        && distinct(paths.iter().cloned().chain([p.clone()])).len() > paths.len()
        && let Some(st) = choose(kind, &[p], home, cwd).await
        && best.as_ref().is_none_or(|b| rank(&st) < rank(b))
    {
        best = Some(st);
    }
    best.unwrap_or_else(|| not_found(kind))
}

/// The first usable copy among `paths` (in order), else the most nearly
/// usable one; `None` when there is none. Each copy checked is logged.
pub(crate) async fn choose(
    kind: CliKind,
    paths: &[PathBuf],
    home: &Path,
    cwd: &Path,
) -> Option<CliStatus> {
    let mut best: Option<CliStatus> = None;
    for path in paths {
        let st = probe_one(kind, path, home, cwd).await;
        log::info!(
            "cli discovery: {} candidate {}: version {}, {}",
            kind.name(),
            path.display(),
            st.version
                .clone()
                .or_else(|| package_version(path).map(|v| format!("? (package {v})")))
                .as_deref()
                .unwrap_or("?"),
            if st.usable {
                "usable".to_string()
            } else {
                format!("unusable ({})", st.problem.as_deref().unwrap_or("?"))
            }
        );
        if st.usable {
            return Some(st);
        }
        if best.as_ref().is_none_or(|b| rank(&st) < rank(b)) {
            best = Some(st);
        }
    }
    best
}

/// How close a copy that cannot be used is to usable (lower is closer).
fn rank(st: &CliStatus) -> u8 {
    match st.problem.as_deref() {
        Some("cli-not-logged-in") => 0,
        Some("cli-too-old") | Some("cli-untested") => 1,
        _ => 2,
    }
}

fn empty_status(kind: CliKind) -> CliStatus {
    CliStatus {
        installed: false,
        path: None,
        version: None,
        minimum_version: kind.minimum_version().to_string(),
        logged_in: None,
        account: None,
        usable: false,
        problem: None,
        message: None,
        login_command: kind.login_command().to_string(),
        checked_at: now_ms(),
    }
}

fn not_found(kind: CliKind) -> CliStatus {
    let mut st = empty_status(kind);
    let e = crate::provider::ProviderError::CliNotFound {
        program: kind.program().into(),
    };
    st.problem = Some(e.kind().into());
    st.message = Some(e.to_string());
    st
}

/// One copy: its version, then (recent enough) its sign-in.
async fn probe_one(kind: CliKind, path: &Path, home: &Path, cwd: &Path) -> CliStatus {
    let mut st = empty_status(kind);
    st.installed = true;
    st.path = Some(path.display().to_string());
    let env = command::environment(kind, path, home, &|k| std::env::var_os(k), None);
    let run = |args: &[&str]| Spawn {
        program: path.to_path_buf(),
        args: args.iter().map(OsString::from).collect(),
        env: env.clone(),
        cwd: cwd.to_path_buf(),
        stdin: None,
    };
    let version = output(&run(&["--version"]), Duration::from_secs(10), 64 * 1024)
        .await
        .ok()
        .and_then(|(_, out, _)| Version::find(&out));
    st.version = version.map(|v| v.to_string());
    match version {
        Some(v) if v < kind.minimum_version() => {
            let e = crate::provider::ProviderError::CliTooOld {
                name: kind.name().into(),
                found: v.to_string(),
                minimum: kind.minimum_version().to_string(),
                update: kind.update_command().into(),
            };
            st.problem = Some(e.kind().into());
            st.message = Some(e.to_string());
            return st;
        }
        Some(v) if kind.untested_from().is_some_and(|u| v >= u) => {
            let e = crate::provider::ProviderError::CliUntested {
                name: kind.name().into(),
                found: v.to_string(),
                tested: kind.tested_series(),
            };
            st.problem = Some(e.kind().into());
            st.message = Some(e.to_string());
            return st;
        }
        Some(_) => {}
        None => {
            st.problem = Some("cli-not-found".into());
            st.message = Some(format!(
                "{} did not report a version; it may not be {}.",
                path.display(),
                kind.name()
            ));
            return st;
        }
    }
    let (logged, account) = match kind {
        CliKind::Claude => match output(
            &run(&["auth", "status"]),
            Duration::from_secs(15),
            64 * 1024,
        )
        .await
        {
            Ok((_, out, _)) => parse_claude_auth(&out),
            Err(_) => (None, None),
        },
        CliKind::Codex => match output(
            &run(&["login", "status"]),
            Duration::from_secs(15),
            64 * 1024,
        )
        .await
        {
            Ok((code, out, err)) => parse_codex_login(code, &out, &err),
            Err(_) => (None, None),
        },
        // `agy usage --json`, `opencode auth list`: prompt-free, open
        // nothing (`signin`).
        CliKind::Agy | CliKind::Opencode => {
            let check = if kind == CliKind::Agy {
                super::signin::StatusCheck::AGY
            } else {
                super::signin::StatusCheck::OPENCODE
            };
            match output(&run(check.args), Duration::from_secs(20), 256 * 1024).await {
                Ok((code, out, err)) => match check.read(code, &out, &err) {
                    super::signin::SignedIn::Yes => (Some(true), None),
                    super::signin::SignedIn::No => (Some(false), None),
                    super::signin::SignedIn::Unknown => (None, None),
                },
                Err(_) => (None, None),
            }
        }
    };
    st.logged_in = logged;
    st.account = account;
    if logged == Some(false) {
        let e = crate::provider::ProviderError::CliNotLoggedIn {
            name: kind.name().into(),
            login: kind.login_command().into(),
        };
        st.problem = Some(e.kind().into());
        st.message = Some(e.to_string());
        return st;
    }
    st.usable = true;
    st
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test's discovery never leaves its temporary home: no PATH, no
    /// environment folder (npm's `%APPDATA%`, WinGet's links), no system
    /// folder, so a real copy on the machine cannot be run by a test.
    #[test]
    fn home_only_discovery_stays_under_home() {
        let home = tempfile::tempdir().unwrap();
        for kind in [CliKind::Claude, CliKind::Codex] {
            let places = locations(kind, home.path(), Scope::HomeOnly);
            assert!(!places.is_empty());
            for p in &places {
                assert!(p.starts_with(home.path()), "{}", p.display());
            }
            assert!(candidates_in(kind, home.path(), Scope::HomeOnly).is_empty());
        }
    }

    #[test]
    fn locations_cover_nvm_local_bin_and_homebrew() {
        let home = tempfile::tempdir().unwrap();
        for v in ["v18.2.0", "v24.14.1", "v20.1.0"] {
            std::fs::create_dir_all(home.path().join(".nvm/versions/node").join(v).join("bin"))
                .unwrap();
        }
        let claude = super::super::platform::program_names("claude");
        let l = common_locations(CliKind::Claude, home.path());
        assert_eq!(l[0], home.path().join(".local/bin").join(&claude[0]));
        let mut nvm: Vec<_> = l
            .iter()
            .filter(|p| p.to_string_lossy().contains(".nvm"))
            .map(|p| {
                p.parent()
                    .unwrap()
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        nvm.dedup();
        assert_eq!(nvm, ["v24.14.1", "v20.1.0", "v18.2.0"], "newest Node first");
        if cfg!(windows) {
            // In each folder the native program before an npm shim.
            assert_eq!(l[1], home.path().join(".local/bin/claude.cmd"));
            let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
            assert!(l.contains(&local.join(r"Microsoft\WinGet\Links\claude.exe")));
            let roaming = PathBuf::from(std::env::var_os("APPDATA").unwrap());
            assert!(l.contains(&roaming.join(r"npm\claude.cmd")));
            assert!(!l.iter().any(|p| p.starts_with("/opt/homebrew")));
        } else {
            assert!(l.contains(&PathBuf::from("/opt/homebrew/bin/claude")));
        }
        let codex = super::super::platform::program_names("codex");
        let l = common_locations(CliKind::Codex, home.path());
        assert!(
            l.contains(
                &home
                    .path()
                    .join(".codex/packages/standalone/current/bin")
                    .join(&codex[0])
            )
        );
        if cfg!(windows) {
            let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
            assert!(l.contains(&local.join(r"Programs\OpenAI\Codex\bin\codex.exe")));
        }
        assert!(
            l.iter()
                .all(|p| codex.iter().any(|n| p.file_name().unwrap() == n.as_str()))
        );
    }

    /// Windows: fake copies made of a `.cmd` running Python (the shim shape
    /// `launch` reads), checked like real ones.
    #[cfg(windows)]
    #[tokio::test]
    async fn windows_probe_reports_version_and_login() {
        let Some(py) = super::super::test_python() else {
            eprintln!("skipped: no python.exe found");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let codex = |name: &str, version: &str, login: i32| {
            super::super::fake_program(
                &py,
                dir.path(),
                name,
                &format!(
                    "import sys\na = sys.argv[1:]\n\
                     if a == ['--version']:\n    print('codex-cli {version}'); sys.exit(0)\n\
                     if a[:1] == ['login']:\n    print('Logged in using ChatGPT' if {login} == 0 else 'Not logged in', file=sys.stderr); sys.exit({login})\n\
                     sys.exit(3)\n"
                ),
            )
        };
        let good = codex("good", "0.170.0", 0);
        let p = good.to_str().unwrap().to_string();
        let s = probe(CliKind::Codex, Some(&p), dir.path(), dir.path()).await;
        assert!(s.usable, "{s:?}");
        assert_eq!(
            (s.version.as_deref(), s.logged_in, s.account.as_deref()),
            (Some("0.170.0"), Some(true), Some("ChatGPT"))
        );
        let out = codex("out", "0.170.0", 1);
        let old = codex("old", "0.150.0", 0);
        let cwd = dir.path();
        let st = choose(
            CliKind::Codex,
            &[old.clone(), out.clone(), good.clone()],
            cwd,
            cwd,
        )
        .await
        .unwrap();
        assert_eq!(st.path.as_deref(), Some(good.to_str().unwrap()));
        let st = choose(CliKind::Codex, &[old.clone(), out.clone()], cwd, cwd)
            .await
            .unwrap();
        assert_eq!(st.problem.as_deref(), Some("cli-not-logged-in"));
        let st = choose(CliKind::Codex, &[old], cwd, cwd).await.unwrap();
        assert_eq!(st.problem.as_deref(), Some("cli-too-old"));
        // An extension-less configured path is not a Windows program.
        let bare = dir.path().join("codex");
        std::fs::write(&bare, "#!/bin/sh\n").unwrap();
        let s = probe(CliKind::Codex, Some(bare.to_str().unwrap()), cwd, cwd).await;
        assert_eq!(s.problem.as_deref(), Some("cli-not-found"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn locate_prefers_the_configured_path_then_common_places() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("codex");
        std::fs::write(&exe, "#!/bin/sh\necho codex-cli 0.163.0\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            locate(CliKind::Codex, None, home.path()).await,
            Some(exe.clone())
        );
        // A configured path wins, and must exist.
        let other = home.path().join("my-codex");
        std::fs::write(&other, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            locate(CliKind::Codex, Some(other.to_str().unwrap()), home.path()).await,
            Some(other)
        );
        assert_eq!(
            locate(CliKind::Codex, Some("/nonexistent/codex"), home.path()).await,
            None
        );
        assert_eq!(
            locate(CliKind::Codex, Some("codex"), home.path()).await,
            None,
            "relative"
        );
        // Not executable: skipped.
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(!is_executable(&exe));
    }

    /// Several copies: the usable one wins wherever it is in the order;
    /// with none usable, the nearest (signed out, then too old, then one
    /// that does not run) is reported. An npm copy that does not run still
    /// says its version from its package.
    #[cfg(unix)]
    #[tokio::test]
    async fn several_copies_the_usable_one_wins_and_the_stale_ones_are_ranked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, body: &str| {
            let p = dir.path().join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let codex = |version: &str, login: i32| {
            format!(
                "if [ \"$1\" = --version ]; then echo 'codex-cli {version}'; exit 0; fi\n\
                 if [ \"$1\" = login ]; then [ {login} = 0 ] && echo 'Logged in using ChatGPT' || echo 'Not logged in'; exit {login}; fi\nexit 3\n"
            )
        };
        // An old npm global whose native part is gone: it does not run.
        let pkg = dir.path().join("node20/lib/node_modules/@openai/codex");
        std::fs::create_dir_all(pkg.join("bin")).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{"name": "@openai/codex", "version": "0.115.0"}"#,
        )
        .unwrap();
        let broken_target = make(
            "node20/lib/node_modules/@openai/codex/bin/codex.js",
            "echo 'Error: spawn codex ENOENT' >&2\nexit 1\n",
        );
        std::fs::create_dir_all(dir.path().join("node20/bin")).unwrap();
        let broken = dir.path().join("node20/bin/codex");
        std::os::unix::fs::symlink(&broken_target, &broken).unwrap();
        let old = make("old/codex", &codex("0.150.0", 0));
        let signed_out = make("out/codex", &codex("0.170.0", 1));
        let good = make("good/codex", &codex("0.170.0", 0));
        let cwd = dir.path();
        let pick = |paths: Vec<PathBuf>| async move {
            choose(CliKind::Codex, &paths, cwd, cwd).await.unwrap()
        };
        let st = pick(vec![broken.clone(), old.clone(), good.clone()]).await;
        assert!(st.usable, "{st:?}");
        assert_eq!(st.path.as_deref(), Some(good.to_str().unwrap()));
        let st = pick(vec![broken.clone(), old.clone(), signed_out.clone()]).await;
        assert_eq!(st.problem.as_deref(), Some("cli-not-logged-in"));
        assert_eq!(st.path.as_deref(), Some(signed_out.to_str().unwrap()));
        let st = pick(vec![broken.clone(), old.clone()]).await;
        assert_eq!(
            (st.problem.as_deref(), st.version.as_deref()),
            (Some("cli-too-old"), Some("0.150.0"))
        );
        let st = pick(vec![broken.clone()]).await;
        assert_eq!(
            (st.installed, st.version.as_deref()),
            (true, None),
            "found but does not run"
        );
        assert_eq!(package_version(&broken).as_deref(), Some("0.115.0"));
        assert!(choose(CliKind::Codex, &[], cwd, cwd).await.is_none());
        // The same file through a link counts once.
        assert_eq!(distinct([broken.clone(), broken_target.clone()]).len(), 1);
    }

    #[test]
    fn auth_status_is_read_without_identity() {
        let out = r#"{"loggedIn": true, "authMethod": "claude.ai", "email": "someone@example.com",
            "orgName": "x", "subscriptionType": "max"}"#;
        let (l, a) = parse_claude_auth(out);
        assert_eq!(l, Some(true));
        assert_eq!(a.as_deref(), Some("claude.ai (max)"));
        assert!(!format!("{a:?}").contains('@'));
        assert_eq!(
            parse_claude_auth(r#"{"loggedIn": false, "authMethod": "none"}"#),
            (Some(false), None)
        );
        assert_eq!(parse_claude_auth("garbage"), (None, None));
        assert_eq!(
            parse_codex_login(Some(0), "Logged in using ChatGPT\n", ""),
            (Some(true), Some("ChatGPT".into()))
        );
        assert_eq!(
            parse_codex_login(Some(1), "Not logged in\n", ""),
            (Some(false), None)
        );
        assert_eq!(parse_codex_login(Some(2), "", "boom"), (None, None));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn probe_reports_version_and_login() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("codex");
        let write = |version: &str, login_exit: i32| {
            std::fs::write(
                &exe,
                format!(
                    "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'codex-cli {version}'; exit 0; fi\n\
                     if [ \"$1\" = login ]; then [ {login_exit} = 0 ] && echo 'Logged in using ChatGPT' || echo 'Not logged in'; exit {login_exit}; fi\nexit 3\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let p = exe.to_str().unwrap().to_string();
        write("0.163.0", 0);
        let s = probe(CliKind::Codex, Some(&p), dir.path(), dir.path()).await;
        assert!(s.usable, "{s:?}");
        assert_eq!(
            (s.version.as_deref(), s.logged_in, s.account.as_deref()),
            (Some("0.163.0"), Some(true), Some("ChatGPT"))
        );
        write("0.163.0", 1);
        let s = probe(CliKind::Codex, Some(&p), dir.path(), dir.path()).await;
        assert_eq!(
            (s.usable, s.problem.as_deref()),
            (false, Some("cli-not-logged-in"))
        );
        assert!(s.message.unwrap().contains("codex login"));
        write("0.150.2", 0);
        let s = probe(CliKind::Codex, Some(&p), dir.path(), dir.path()).await;
        assert_eq!(
            (s.usable, s.problem.as_deref()),
            (false, Some("cli-too-old"))
        );
        let s = probe(
            CliKind::Codex,
            Some("/nonexistent/codex"),
            dir.path(),
            dir.path(),
        )
        .await;
        assert_eq!(
            (s.installed, s.problem.as_deref()),
            (false, Some("cli-not-found"))
        );
    }

    /// The CLIs installed on this machine, as the app would find them
    /// (read-only: `--version` and the sign-in status, no turn).
    /// `cargo test -p cs-agent --lib real_clis -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "reads the real CLIs of this machine"]
    async fn real_clis_are_found() {
        let home = super::super::platform::user_home().unwrap();
        let cwd = tempfile::tempdir().unwrap();
        for kind in [CliKind::Claude, CliKind::Codex] {
            println!("{}: {:?}", kind.name(), candidates(kind, &home));
            let st = probe(kind, None, &home, cwd.path()).await;
            println!(
                "  path {:?} version {:?} signed in {:?} ({:?}) usable {} {:?}",
                st.path, st.version, st.logged_in, st.account, st.usable, st.problem
            );
        }
    }

    /// The size of a future, from a closure that is never called (the
    /// arguments need no values).
    fn future_size<F: std::future::Future>(_: impl FnOnce() -> F) -> usize {
        std::mem::size_of::<F>()
    }

    /// Discovery runs inside every CLI turn that needs a status: its futures
    /// stay small (they held a 16 KiB read buffer across `.await`, which
    /// grew every caller and overflowed a tokio worker's stack in a debug
    /// build, 2026-11-25). Bounds with room over the debug sizes measured
    /// after the fix (680 B, 1.4 KiB, 1.8 KiB).
    #[test]
    #[allow(unreachable_code, clippy::diverging_sub_expression)]
    fn discovery_futures_stay_small() {
        let p = Path::new("/");
        let output_size = future_size(|| output(todo!(), Duration::ZERO, 0));
        let choose_size = future_size(|| choose(CliKind::Claude, &[], p, p));
        let probe_size = future_size(|| probe(CliKind::Claude, None, p, p));
        assert!(output_size <= 2 * 1024, "output: {output_size} bytes");
        assert!(choose_size <= 4 * 1024, "choose: {choose_size} bytes");
        assert!(probe_size <= 4 * 1024, "probe: {probe_size} bytes");
    }
}
