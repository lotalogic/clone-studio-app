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

//! What differs between Unix and Windows when finding and running a CLI:
//! program file names, what counts as executable, the user's home and, on
//! Windows, the user's PATH as it is now (from the registry: an installer
//! changes it there, and the running app's own PATH is the one it started
//! with; Windows has no login shell to ask).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The file names a program `name` may have in a folder, preferred first:
/// `name` on Unix; on Windows the native `.exe`, then the `.cmd` / `.bat`
/// shims npm, pnpm and yarn write (run through [`super::launch`]).
pub fn program_names(name: &str) -> Vec<String> {
    if cfg!(windows) {
        ["exe", "cmd", "bat"]
            .iter()
            .map(|e| format!("{name}.{e}"))
            .collect()
    } else {
        vec![name.to_string()]
    }
}

/// Whether `p` is a program file: a file with an execute bit on Unix; on
/// Windows a file whose extension Windows runs (an npm folder also holds an
/// extension-less `sh` script of the same name, which it cannot run).
pub fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        let runnable = p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            ["exe", "cmd", "bat", "com"].contains(&e.to_ascii_lowercase().as_str())
        });
        runnable && p.is_file()
    }
}

/// The first program named `name` in `dirs` (each folder tried with every
/// name of [`program_names`] before the next folder, as a shell does).
pub fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let names = program_names(name);
    dirs.iter()
        .flat_map(|d| names.iter().map(move |n| d.join(n)))
        .find(|p| is_executable(p))
}

/// The user's home folder: `HOME` on Unix, `USERPROFILE` on Windows (what
/// Node's `os.homedir()` reads, so the folder Claude Code uses), else
/// `HOMEDRIVE` + `HOMEPATH`.
pub fn user_home() -> Option<PathBuf> {
    let get = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if cfg!(windows) {
        get("USERPROFILE").map(PathBuf::from).or_else(|| {
            let mut p = get("HOMEDRIVE")?;
            p.push(get("HOMEPATH")?);
            Some(PathBuf::from(p))
        })
    } else {
        get("HOME").map(PathBuf::from)
    }
}

/// The value of `key` in an environment list, ignoring case on Windows
/// (`Path` and `PATH` are one variable there).
pub fn env_get<'a>(env: &'a [(OsString, OsString)], key: &str) -> Option<&'a OsString> {
    env.iter()
        .rev()
        .find(|(k, _)| same_key(k, key))
        .map(|(_, v)| v)
}

pub fn same_key(k: &OsString, key: &str) -> bool {
    if cfg!(windows) {
        k.to_str().is_some_and(|k| k.eq_ignore_ascii_case(key))
    } else {
        k == key
    }
}

/// The PATH folders a new terminal would get now: on Windows the machine's
/// then the user's PATH from the registry (expanded), absolute folders only;
/// empty elsewhere (the caller asks the login shell).
pub fn registry_path() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let mut out = Vec::new();
        for (root, key) in [
            (
                HKEY_LOCAL_MACHINE,
                r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            ),
            (HKEY_CURRENT_USER, "Environment"),
        ] {
            if let Some(v) = reg::string(root, key, "Path") {
                out.extend(std::env::split_paths(&v).filter(|d| d.is_absolute()));
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Ensures `dir` is present on the user's persistent `PATH` (when an
/// installer did not add it itself):
/// - Windows: appends `dir` to `HKCU\Environment\Path` (preserving any
///   existing `%VAR%` entries) and broadcasts `WM_SETTINGCHANGE`.
/// - macOS / Linux: appends `export PATH="<dir>:$PATH"` to the user's shell
///   profile (`~/.zshrc`, `~/.bashrc`, or `~/.profile`).
///
/// Returns `Ok(true)` if `PATH` was updated, `Ok(false)` if `dir` was already
/// present.
pub fn ensure_dir_on_user_path(dir: &Path, home: &Path) -> std::io::Result<bool> {
    if !dir.is_absolute() {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        let _ = home;
        let dir_str = dir.to_string_lossy();
        let target_norm = normalize_win_dir(&dir_str);
        // Already present on machine or user PATH (including via %VAR% expansion).
        if registry_path()
            .iter()
            .any(|d| normalize_win_dir(&d.to_string_lossy()) == target_norm)
        {
            return Ok(false);
        }
        let raw = reg::raw_string(
            windows::Win32::System::Registry::HKEY_CURRENT_USER,
            "Environment",
            "Path",
        )
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
        let Some(updated) = append_windows_path(&raw, &dir_str) else {
            return Ok(false);
        };
        reg::set_user_path(&updated)?;
        Ok(true)
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").ok();
        let profile = unix_shell_profile(home, shell.as_deref(), cfg!(target_os = "macos"));
        append_unix_profile(&profile, dir, home)
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn normalize_win_dir(s: &str) -> String {
    s.trim().trim_end_matches(['\\', '/']).to_ascii_lowercase()
}

/// Appends `dir` to a semicolon-separated Windows `PATH` string if not
/// already present (case-insensitive, ignoring trailing slashes). Returns
/// `None` if `dir` is already listed.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn append_windows_path(current: &str, dir: &str) -> Option<String> {
    let dir_trimmed = dir.trim().trim_end_matches(['\\', '/']);
    if dir_trimmed.is_empty() {
        return None;
    }
    let want = dir_trimmed.to_ascii_lowercase();
    if current
        .split(';')
        .any(|entry| normalize_win_dir(entry) == want)
    {
        return None;
    }
    let base = current.trim().trim_end_matches(';');
    if base.is_empty() {
        Some(dir_trimmed.to_string())
    } else {
        Some(format!("{base};{dir_trimmed}"))
    }
}

/// Which shell profile file to append `export PATH=...` to on Unix.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn unix_shell_profile(home: &Path, shell: Option<&str>, is_macos: bool) -> PathBuf {
    let name = shell
        .and_then(|s| Path::new(s).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or(if is_macos { "zsh" } else { "sh" });
    match name {
        "zsh" => home.join(".zshrc"),
        "bash" if is_macos => home.join(".bash_profile"),
        "bash" => home.join(".bashrc"),
        _ => home.join(".profile"),
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn escape_posix_double_quoted(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            let esc = matches!(c, '"' | '$' | '`' | '\\').then_some('\\');
            esc.into_iter().chain(std::iter::once(c))
        })
        .collect()
}

/// Whether any non-comment PATH line in `content` already references `dir`
/// (as its literal or escaped path, `$HOME/<rel>`, `${HOME}/<rel>`, or
/// `~/<rel>`).
#[cfg_attr(windows, allow(dead_code))]
fn profile_already_has_dir(content: &str, dir: &Path, home: &Path) -> bool {
    let dir_str = dir.to_string_lossy();
    let dir_clean = dir_str.trim_end_matches('/');
    let mut forms = vec![dir_clean.to_string(), escape_posix_double_quoted(dir_clean)];
    if let Ok(rel) = dir.strip_prefix(home) {
        let rel_s = rel.to_string_lossy().replace('\\', "/");
        let rel_clean = rel_s.trim_matches('/');
        if !rel_clean.is_empty() {
            forms.push(format!("$HOME/{rel_clean}"));
            forms.push(format!("${{HOME}}/{rel_clean}"));
            forms.push(format!("~/{rel_clean}"));
        }
    }
    content
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .any(|l| l.contains("PATH") && forms.iter().any(|f| l.contains(f.as_str())))
}

/// Appends `export PATH="<dir>:$PATH"` to `profile` if `dir` is not already
/// configured in `profile` or another common shell startup file under `home`
/// (checking literal paths as well as `$HOME/...`, `${HOME}/...` and `~/...`).
/// Returns `Ok(true)` if written.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn append_unix_profile(
    profile: &Path,
    dir: &Path,
    home: &Path,
) -> std::io::Result<bool> {
    // Check sibling startup files too: an installer (e.g. Codex or Claude) may
    // have already updated ~/.zshrc, ~/.zprofile, ~/.bashrc, ~/.bash_profile,
    // or ~/.profile.
    for candidate in [
        profile.to_path_buf(),
        home.join(".zshrc"),
        home.join(".zprofile"),
        home.join(".bashrc"),
        home.join(".bash_profile"),
        home.join(".profile"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&candidate)
            && profile_already_has_dir(&text, dir, home)
        {
            return Ok(false);
        }
    }
    let existing = match std::fs::read_to_string(profile) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let dir_str = dir.to_string_lossy();
    let dir_clean = dir_str.trim_end_matches('/');
    let escaped = escape_posix_double_quoted(dir_clean);
    let mut out = existing;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("# Added by Clone Studio\n");
    out.push_str(&format!("export PATH=\"{escaped}:$PATH\"\n"));
    if let Some(parent) = profile.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(profile, out)?;
    Ok(true)
}

#[cfg(windows)]
mod reg {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::Win32::Foundation::{ERROR_SUCCESS, LPARAM, WPARAM};
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_EXPAND_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
        RRF_RT_REG_SZ, RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use windows::core::PCWSTR;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn read_with_flags(
        root: HKEY,
        key: &str,
        name: &str,
        flags: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
    ) -> Option<OsString> {
        let (k, n) = (wide(key), wide(name));
        // Twice at most: the value may grow between the size query and the
        // read.
        let mut size = 0u32;
        for _ in 0..3 {
            let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
            let mut bytes = (buf.len() * 2) as u32;
            // SAFETY: NUL-terminated wide strings alive for the call; `buf`
            // holds `bytes` bytes.
            let r = unsafe {
                RegGetValueW(
                    root,
                    PCWSTR(k.as_ptr()),
                    PCWSTR(n.as_ptr()),
                    flags,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut bytes),
                )
            };
            if r == ERROR_SUCCESS {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                return Some(OsString::from_wide(&buf[..len]));
            }
            // ERROR_MORE_DATA: `bytes` is the size needed.
            if r.0 != 234 {
                return None;
            }
            size = bytes;
        }
        None
    }

    /// A string value, `REG_EXPAND_SZ` expanded (RegGetValueW does it).
    pub fn string(root: HKEY, key: &str, name: &str) -> Option<OsString> {
        // REG_SZ only: an expanded REG_EXPAND_SZ is returned as REG_SZ, and
        // asking for RRF_RT_REG_EXPAND_SZ without RRF_NOEXPAND is refused.
        read_with_flags(root, key, name, RRF_RT_REG_SZ)
    }

    /// Raw string value without expanding `%VAR%` references.
    pub fn raw_string(root: HKEY, key: &str, name: &str) -> Option<OsString> {
        read_with_flags(
            root,
            key,
            name,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
        )
    }

    /// Writes `HKCU\Environment\Path` as `REG_EXPAND_SZ` and broadcasts
    /// `WM_SETTINGCHANGE` so new terminals pick it up immediately.
    pub fn set_user_path(value: &str) -> std::io::Result<()> {
        let subkey = wide("Environment");
        let name = wide("Path");
        let data = wide(value);
        let byte_len = data.len() * std::mem::size_of::<u16>();
        let mut hkey = HKEY::default();
        // SAFETY: NUL-terminated wide strings; `hkey` is closed before returning.
        let open = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(open.0 as i32));
        }
        let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), byte_len) };
        let write = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(name.as_ptr()),
                Some(0),
                REG_EXPAND_SZ,
                Some(bytes),
            )
        };
        let _ = unsafe { RegCloseKey(hkey) };
        if write != ERROR_SUCCESS {
            return Err(std::io::Error::from_raw_os_error(write.0 as i32));
        }
        let env_name = wide("Environment");
        // Best-effort broadcast so Explorer / new shells refresh their environment.
        let _ = unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(env_name.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                2000,
                None,
            )
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names_per_os() {
        if cfg!(windows) {
            assert_eq!(
                program_names("codex"),
                ["codex.exe", "codex.cmd", "codex.bat"]
            );
        } else {
            assert_eq!(program_names("codex"), ["codex"]);
        }
    }

    #[test]
    fn find_in_prefers_each_folder_in_order() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let name = program_names("tool");
        let make = |dir: &Path, n: &str| {
            let p = dir.join(n);
            std::fs::write(&p, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            p
        };
        let late = make(b.path(), &name[0]);
        assert_eq!(
            find_in("tool", &[a.path().into(), b.path().into()]),
            Some(late)
        );
        let last = name.last().unwrap();
        let early = make(a.path(), last);
        assert_eq!(
            find_in("tool", &[a.path().into(), b.path().into()]),
            Some(early)
        );
        if cfg!(windows) {
            // An extension-less file (npm's sh shim) is not a program here.
            let sh = make(a.path(), "other");
            assert!(!is_executable(&sh));
        }
    }

    #[test]
    fn env_keys() {
        let env = vec![(OsString::from("Path"), OsString::from("x"))];
        assert_eq!(env_get(&env, "PATH").is_some(), cfg!(windows));
        assert!(env_get(&env, "Path").is_some());
    }

    /// The registry PATH is read and holds the system folder.
    #[cfg(windows)]
    #[test]
    fn the_registry_path_is_read() {
        let dirs = registry_path();
        let root = std::env::var_os("SystemRoot").unwrap();
        assert!(
            dirs.iter().any(|d| d
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(&root.to_string_lossy().to_ascii_lowercase())),
            "{dirs:?}"
        );
        assert!(user_home().is_some_and(|h| h.is_dir()));
    }

    #[test]
    fn windows_path_merging_is_idempotent_and_preserves_vars() {
        assert_eq!(
            append_windows_path("", r"C:\Users\test\.local\bin"),
            Some(r"C:\Users\test\.local\bin".into())
        );
        assert_eq!(
            append_windows_path(r"%USERPROFILE%\bin;C:\Tools;", r"C:\Users\test\.local\bin\"),
            Some(r"%USERPROFILE%\bin;C:\Tools;C:\Users\test\.local\bin".into())
        );
        // Case-insensitive and trailing-slash-insensitive duplicate check.
        assert_eq!(
            append_windows_path(
                r"C:\Tools;c:\users\test\.local\bin\",
                r"C:\Users\test\.local\bin"
            ),
            None
        );
    }

    #[test]
    fn unix_profile_update_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join(".zshrc");
        let bin = dir.path().join(".local/bin");
        assert_eq!(
            unix_shell_profile(dir.path(), Some("/bin/zsh"), true),
            profile
        );
        assert_eq!(
            unix_shell_profile(dir.path(), Some("/bin/bash"), false),
            dir.path().join(".bashrc")
        );
        assert_eq!(
            unix_shell_profile(dir.path(), Some("/bin/bash"), true),
            dir.path().join(".bash_profile")
        );
        // If an installer already added `$HOME/.local/bin` in another startup
        // file (like ~/.zprofile), do not duplicate it into ~/.zshrc.
        let zprofile = dir.path().join(".zprofile");
        std::fs::write(&zprofile, "export PATH=\"$HOME/.local/bin:$PATH\"\n").unwrap();
        assert!(!append_unix_profile(&profile, &bin, dir.path()).unwrap());
        assert!(!profile.exists());

        // When not present anywhere, it is added once and idempotent on repeat.
        std::fs::remove_file(&zprofile).unwrap();
        assert!(append_unix_profile(&profile, &bin, dir.path()).unwrap());
        let first = std::fs::read_to_string(&profile).unwrap();
        let expected_bin = bin.to_string_lossy().replace('\\', "\\\\");
        assert!(
            first.contains(&format!("export PATH=\"{expected_bin}:$PATH\"")),
            "{first}"
        );
        assert!(!append_unix_profile(&profile, &bin, dir.path()).unwrap());
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), first);
    }
}
