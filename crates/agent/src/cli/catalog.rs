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

//! Declarative JSON catalog of vendor CLIs (`crates/agent/cli-installers.json`,
//! compiled in): install methods per OS, pinned download hosts, and expected
//! binary directories per OS and architecture (Windows, Linux, macOS Apple
//! Silicon, macOS Intel).
//!
//! One source of truth for discovery (`discover.rs`), automatic installation
//! (`install.rs`), and the manual commands shown on the stage.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::discover::Scope;
use super::install::{Interpreter, Os, Vendor};

/// The shipped catalog file.
pub const CATALOG_JSON: &str = include_str!("../../cli-installers.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub schema_version: u32,
    pub clis: Vec<CliEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CliEntry {
    pub id: String,
    pub vendor: String,
    pub program: String,
    pub name: String,
    pub docs: String,
    #[serde(default)]
    pub ensure_path: bool,
    pub install_dirs: PlatformDirs,
    pub methods: PlatformMethods,
}

/// Binary directories where a CLI's installers write it, per OS & arch.
/// Templates may begin with `~`, `%USERPROFILE%`, `%LOCALAPPDATA%` or
/// `%APPDATA%` (never hardcoded user paths).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatformDirs {
    #[serde(default)]
    pub windows: Vec<String>,
    #[serde(default)]
    pub linux: Vec<String>,
    #[serde(default)]
    pub macos_arm64: Vec<String>,
    #[serde(default)]
    pub macos_x86_64: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatformMethods {
    #[serde(default)]
    pub windows: Vec<MethodSpec>,
    #[serde(default)]
    pub macos: Vec<MethodSpec>,
    #[serde(default)]
    pub linux: Vec<MethodSpec>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum MethodSpec {
    Script {
        url: String,
        hosts: Vec<String>,
        /// The path the script must be served under, once redirects are
        /// followed (see [`super::install::Script::final_path_prefix`]).
        #[serde(default)]
        final_path_prefix: Option<String>,
        interpreter: String,
        #[serde(default)]
        env: BTreeMap<String, String>,
        doc_line: String,
    },
    /// A program archive (zip): `file` from its root goes into the per-user
    /// folder `into` (see [`super::install::Archive`]).
    Archive {
        url: String,
        hosts: Vec<String>,
        #[serde(default)]
        final_path_prefix: Option<String>,
        file: String,
        into: String,
        doc_line: String,
    },
    Homebrew {
        args: Vec<String>,
    },
    Npm {
        package: String,
    },
    Winget {
        id: String,
    },
}

/// Target platform + CPU architecture for binary directory resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetPlatform {
    Windows,
    Linux,
    MacOsArm64,
    MacOsX86_64,
}

impl TargetPlatform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            if cfg!(target_arch = "aarch64") {
                Self::MacOsArm64
            } else {
                Self::MacOsX86_64
            }
        } else {
            Self::Linux
        }
    }
}

impl PlatformDirs {
    pub fn for_platform(&self, platform: TargetPlatform) -> &[String] {
        match platform {
            TargetPlatform::Windows => &self.windows,
            TargetPlatform::Linux => &self.linux,
            TargetPlatform::MacOsArm64 => &self.macos_arm64,
            TargetPlatform::MacOsX86_64 => &self.macos_x86_64,
        }
    }
}

impl PlatformMethods {
    pub fn for_os(&self, os: Os) -> &[MethodSpec] {
        match os {
            Os::Windows => &self.windows,
            Os::MacOs => &self.macos,
            Os::Linux => &self.linux,
        }
    }
}

impl MethodSpec {
    pub fn interpreter(&self) -> Option<Interpreter> {
        let Self::Script { interpreter, .. } = self else {
            return None;
        };
        match interpreter.as_str() {
            "sh" => Some(Interpreter::Sh),
            "bash" => Some(Interpreter::Bash),
            "powershell" => Some(Interpreter::PowerShell),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Script { .. } => "official install script",
            Self::Archive { .. } => "official archive",
            Self::Homebrew { .. } => "Homebrew",
            Self::Npm { .. } => "npm",
            Self::Winget { .. } => "WinGet",
        }
    }

    pub fn manual_line(&self) -> String {
        match self {
            Self::Script { doc_line, .. } | Self::Archive { doc_line, .. } => doc_line.clone(),
            Self::Homebrew { args } => format!("brew {}", args.join(" ")),
            Self::Npm { package } => format!("npm install -g {package}"),
            Self::Winget { id } => format!("winget install {id}"),
        }
    }
}

/// Parses and validates a JSON catalog string.
pub fn parse(json: &str) -> Result<Catalog, String> {
    let cat: Catalog =
        serde_json::from_str(json).map_err(|e| format!("invalid CLI catalog: {e}"))?;
    if cat.schema_version != 1 {
        return Err(format!(
            "unsupported CLI catalog schema_version {}",
            cat.schema_version
        ));
    }
    for entry in &cat.clis {
        if entry.id.trim().is_empty() || entry.program.trim().is_empty() {
            return Err(format!("empty id or program in CLI catalog: {entry:?}"));
        }
        if !entry.docs.starts_with("https://") {
            return Err(format!("{}: docs must be https", entry.id));
        }
        for os in Os::ALL {
            for m in entry.methods.for_os(os) {
                if let MethodSpec::Archive {
                    url,
                    hosts,
                    final_path_prefix,
                    file,
                    into,
                    doc_line,
                } = m
                {
                    check_download(&entry.id, url, hosts, final_path_prefix, doc_line)?;
                    // One plain file name, taken from the archive's root.
                    if file.is_empty()
                        || file == "."
                        || file == ".."
                        || file.contains(['/', '\\', ':'])
                    {
                        return Err(format!("{}: archive file must be a file name", entry.id));
                    }
                    // A per-user folder: no administrator, nothing shared.
                    if expand_dir(into, Path::new("/home"), Scope::HomeOnly).is_none() {
                        return Err(format!(
                            "{}: archive folder must be under the user's home",
                            entry.id
                        ));
                    }
                }
                if let MethodSpec::Script {
                    url,
                    hosts,
                    final_path_prefix,
                    interpreter,
                    doc_line,
                    ..
                } = m
                {
                    if m.interpreter().is_none() {
                        return Err(format!("{}: unknown interpreter {interpreter:?}", entry.id));
                    }
                    check_download(&entry.id, url, hosts, final_path_prefix, doc_line)?;
                }
            }
        }
    }
    Ok(cat)
}

/// What a script and an archive share: an HTTPS URL on its pinned hosts,
/// a final folder that is a folder, and the documented line naming the URL.
fn check_download(
    id: &str,
    url: &str,
    hosts: &[String],
    final_path_prefix: &Option<String>,
    doc_line: &str,
) -> Result<(), String> {
    // A whole folder of the host, never a name's beginning
    // (`/github/copilot-cli-evil/` must not match).
    if final_path_prefix
        .as_deref()
        .is_some_and(|p| p.len() < 3 || !p.starts_with('/') || !p.ends_with('/'))
    {
        return Err(format!("{id}: final_path_prefix must be a folder (/…/)"));
    }
    let parsed = url::Url::parse(url).map_err(|e| format!("{id}: bad url {url}: {e}"))?;
    let host_refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    if !super::install::pinned(&parsed, &host_refs) {
        return Err(format!("{id}: url {url} not in pinned hosts {hosts:?}"));
    }
    if !doc_line.contains(url) {
        return Err(format!("{id}: doc_line does not contain url"));
    }
    Ok(())
}

/// The compiled-in catalog, parsed once.
pub fn catalog() -> &'static Catalog {
    static CAT: OnceLock<Catalog> = OnceLock::new();
    CAT.get_or_init(|| {
        parse(CATALOG_JSON).expect("shipped crates/agent/cli-installers.json must be valid")
    })
}

pub fn entry(vendor: Vendor) -> &'static CliEntry {
    let key = vendor.catalog_key();
    catalog()
        .clis
        .iter()
        .find(|e| e.vendor == key)
        .unwrap_or_else(|| panic!("vendor {key:?} missing from cli-installers.json"))
}

/// Expands a portable directory template (`~`, `%USERPROFILE%`,
/// `%LOCALAPPDATA%`, `%APPDATA%`) for `home` and `scope`. Under
/// [`Scope::HomeOnly`], host environment variables and system paths are
/// omitted so tests stay isolated to the temporary home.
pub fn expand_dir(template: &str, home: &Path, scope: Scope) -> Option<PathBuf> {
    let system = scope == Scope::System;
    let join_rel = |base: &Path, rest: &str| -> PathBuf {
        let trimmed = rest.trim_start_matches(['/', '\\']);
        let mut out = base.to_path_buf();
        for part in trimmed.split(['/', '\\']).filter(|p| !p.is_empty()) {
            out.push(part);
        }
        out
    };
    if let Some(rest) = template
        .strip_prefix("~/")
        .or_else(|| template.strip_prefix("~\\"))
    {
        return Some(join_rel(home, rest));
    }
    if template == "~" {
        return Some(home.to_path_buf());
    }
    if let Some(rest) = template
        .strip_prefix("%USERPROFILE%\\")
        .or_else(|| template.strip_prefix("%USERPROFILE%/"))
    {
        return Some(join_rel(home, rest));
    }
    if let Some(rest) = template
        .strip_prefix("%LOCALAPPDATA%\\")
        .or_else(|| template.strip_prefix("%LOCALAPPDATA%/"))
    {
        if !system {
            return None;
        }
        let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
        return Some(join_rel(Path::new(&base), rest));
    }
    if let Some(rest) = template
        .strip_prefix("%APPDATA%\\")
        .or_else(|| template.strip_prefix("%APPDATA%/"))
    {
        if !system {
            return None;
        }
        let base = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
        return Some(join_rel(Path::new(&base), rest));
    }
    if !system {
        return None;
    }
    Some(PathBuf::from(template))
}

/// Expanded binary directories for `vendor` on `platform`.
pub fn install_dirs_for(
    vendor: Vendor,
    platform: TargetPlatform,
    home: &Path,
    scope: Scope,
) -> Vec<PathBuf> {
    entry(vendor)
        .install_dirs
        .for_platform(platform)
        .iter()
        .filter_map(|t| expand_dir(t, home, scope))
        .collect()
}

/// Expanded binary directories for `vendor` on this machine.
pub fn install_dirs(vendor: Vendor, home: &Path, scope: Scope) -> Vec<PathBuf> {
    install_dirs_for(vendor, TargetPlatform::current(), home, scope)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_catalog_is_valid_and_covers_every_vendor() {
        let cat = parse(CATALOG_JSON).unwrap();
        assert_eq!(cat.schema_version, 1);
        for v in Vendor::ALL {
            let e = entry(v);
            assert_eq!(e.program, v.program());
            assert!(!e.install_dirs.windows.is_empty(), "{v:?} windows dirs");
            assert!(!e.install_dirs.linux.is_empty(), "{v:?} linux dirs");
            assert!(
                !e.install_dirs.macos_arm64.is_empty(),
                "{v:?} macos_arm64 dirs"
            );
            assert!(
                !e.install_dirs.macos_x86_64.is_empty(),
                "{v:?} macos_x86_64 dirs"
            );
        }
    }

    /// A path pin is a whole folder: one that could match the beginning
    /// of another account's or repository's name is refused.
    #[test]
    fn a_path_pin_must_be_a_folder() {
        for (prefix, ok) in [
            ("/github/copilot-cli/", true),
            ("/github/copilot-cli", false),
            ("github/copilot-cli/", false),
            ("/", false),
        ] {
            let json = CATALOG_JSON.replace(
                "\"final_path_prefix\": \"/github/copilot-cli/\"",
                &format!("\"final_path_prefix\": \"{prefix}\""),
            );
            assert!(
                json.contains(&format!("\"{prefix}\"")),
                "the shipped pin was replaced"
            );
            assert_eq!(parse(&json).is_ok(), ok, "{prefix}");
        }
    }

    /// An archive's program is one file name of its root, and its folder
    /// is under the user's home: anything else is refused when read.
    #[test]
    fn an_archive_names_one_file_into_a_home_folder() {
        let file = "\"file\": \"opencode.exe\"";
        let into = "\"into\": \"%USERPROFILE%\\\\.opencode\\\\bin\"";
        assert!(CATALOG_JSON.contains(file) && CATALOG_JSON.contains(into));
        for (bad_file, ok) in [
            ("opencode.exe", true),
            ("../opencode.exe", false),
            ("bin\\\\opencode.exe", false),
            ("C:opencode.exe", false),
            ("..", false),
            ("", false),
        ] {
            let json = CATALOG_JSON.replace(file, &format!("\"file\": \"{bad_file}\""));
            assert_eq!(parse(&json).is_ok(), ok, "{bad_file}");
        }
        for (bad_into, ok) in [
            ("~/.opencode/bin", true),
            ("C:\\\\Program Files\\\\opencode", false),
            ("%LOCALAPPDATA%\\\\opencode", false),
            ("/usr/local/bin", false),
        ] {
            let json = CATALOG_JSON.replace(into, &format!("\"into\": \"{bad_into}\""));
            assert_eq!(parse(&json).is_ok(), ok, "{bad_into}");
        }
        let elsewhere = CATALOG_JSON.replace(
            "\"url\": \"https://opencode.ai/update/",
            "\"url\": \"https://example.org/update/",
        );
        assert!(parse(&elsewhere).is_err(), "an archive outside its hosts");
    }

    #[test]
    fn templates_expand_cleanly_and_respect_scope() {
        let home = Path::new("/tmp/test-home");
        assert_eq!(
            expand_dir("~/.local/bin", home, Scope::HomeOnly),
            Some(home.join(".local").join("bin"))
        );
        assert_eq!(
            expand_dir("%USERPROFILE%\\.local\\bin", home, Scope::HomeOnly),
            Some(home.join(".local").join("bin"))
        );
        // System folders and env vars are skipped under HomeOnly.
        assert_eq!(expand_dir("/opt/homebrew/bin", home, Scope::HomeOnly), None);
        assert_eq!(
            expand_dir("%LOCALAPPDATA%\\agy\\bin", home, Scope::HomeOnly),
            None
        );
        assert_eq!(
            expand_dir("/opt/homebrew/bin", home, Scope::System),
            Some(PathBuf::from("/opt/homebrew/bin"))
        );
    }

    #[test]
    fn macos_arm64_and_intel_paths_differ_for_homebrew() {
        let home = Path::new("/Users/test");
        let arm = install_dirs_for(
            Vendor::Claude,
            TargetPlatform::MacOsArm64,
            home,
            Scope::System,
        );
        let intel = install_dirs_for(
            Vendor::Claude,
            TargetPlatform::MacOsX86_64,
            home,
            Scope::System,
        );
        assert!(arm.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(!intel.contains(&PathBuf::from("/opt/homebrew/bin")));
        assert!(intel.contains(&PathBuf::from("/usr/local/bin")));
    }
}
