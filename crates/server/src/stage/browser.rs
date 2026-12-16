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

//! Opening the stage in a browser window the host can find again.
//!
//! When a Chromium-family browser is installed, the stage opens in its app
//! mode (`--app=<url>`: a window without tabs or address bar) with a
//! profile of its own under the app data directory (`--user-data-dir`), so
//! the window is a separate browser process that is ours alone: it can be
//! brought to the front and closed without touching the user's browsing.
//! Otherwise the default browser opens the URL (a tab; it closes itself
//! when asked if the browser lets it).
//!
//! - macOS: Google Chrome, Chromium, Brave, Microsoft Edge, then Arc, looked
//!   for in /Applications and ~/Applications; the executable inside the
//!   bundle is started directly. Default browser: `open <url>`.
//! - Windows: Chrome, Chromium, Brave, then Edge, under Program Files and
//!   LocalAppData or where their App Paths entry says; spawned in a process
//!   group of their own ([`spawn_app_window`]), brought forward and closed
//!   through their windows ([`activate`], [`request_close`]). Default
//!   browser: the shell's "open" verb ([`open_url`]), never `cmd /c start`.
//! - Linux: google-chrome, chromium, chromium-browser, brave-browser,
//!   microsoft-edge on the PATH; default browser: `xdg-open` (untested).
//!
//! The URL carries the stage token in its fragment. Nothing is downloaded.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A browser that can show the stage in app mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    pub name: &'static str,
    pub executable: PathBuf,
}

#[cfg(target_os = "macos")]
const MAC: &[(&str, &str, &str)] = &[
    ("Google Chrome", "Google Chrome.app", "Google Chrome"),
    ("Chromium", "Chromium.app", "Chromium"),
    ("Brave", "Brave Browser.app", "Brave Browser"),
    ("Microsoft Edge", "Microsoft Edge.app", "Microsoft Edge"),
    ("Arc", "Arc.app", "Arc"),
];

/// Windows: name, path under a Program Files or LocalAppData folder, the
/// App Paths key, and a folder its path must hold to be that browser. In
/// the macOS order (Chrome, Chromium, Brave, then Edge, which every Windows
/// has).
#[cfg(target_os = "windows")]
const WINDOWS: &[(&str, &str, &str, &str)] = &[
    (
        "Google Chrome",
        r"Google\Chrome\Application\chrome.exe",
        "chrome.exe",
        r"\Google\",
    ),
    (
        "Chromium",
        r"Chromium\Application\chrome.exe",
        "chromium.exe",
        r"\Chromium\",
    ),
    (
        "Brave",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        "brave.exe",
        r"\BraveSoftware\",
    ),
    (
        "Microsoft Edge",
        r"Microsoft\Edge\Application\msedge.exe",
        "msedge.exe",
        r"\Microsoft\Edge\",
    ),
];

/// The installed Chromium-family browsers, preferred first.
pub fn find_browsers() -> Vec<Browser> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let mut roots = vec![PathBuf::from("/Applications")];
        if let Some(h) = std::env::var_os("HOME") {
            roots.push(Path::new(&h).join("Applications"));
        }
        for (name, bundle, exe) in MAC {
            for r in &roots {
                let p = r.join(bundle).join("Contents/MacOS").join(exe);
                if p.is_file() {
                    out.push(Browser {
                        name,
                        executable: p,
                    });
                    break;
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        // Machine-wide installs go to Program Files (either one), per-user
        // ones (Chrome and Brave without admin rights, Chromium builds) to
        // LocalAppData; the App Paths entry the installers register catches
        // a custom folder. Chrome and Chromium both register "chrome.exe",
        // so that entry counts for Chrome only when it is under "Google".
        let mut roots = Vec::new();
        for v in [
            "ProgramFiles",
            "ProgramW6432",
            "ProgramFiles(x86)",
            "LOCALAPPDATA",
        ] {
            if let Some(d) = std::env::var_os(v) {
                let d = PathBuf::from(d);
                if !roots.contains(&d) {
                    roots.push(d);
                }
            }
        }
        for (name, rel, app_path, under) in WINDOWS {
            let found = roots
                .iter()
                .map(|r| r.join(rel))
                .find(|p| p.is_file())
                .or_else(|| {
                    windows_shell::app_path(app_path).filter(|p| {
                        p.is_file()
                            && p.to_string_lossy()
                                .to_lowercase()
                                .contains(&under.to_lowercase())
                    })
                });
            if let Some(p) = found {
                out.push(Browser {
                    name,
                    executable: p,
                });
            }
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        for (name, exe) in [
            ("Google Chrome", "google-chrome"),
            ("Chromium", "chromium"),
            ("Chromium", "chromium-browser"),
            ("Brave", "brave-browser"),
            ("Microsoft Edge", "microsoft-edge"),
        ] {
            if let Some(p) = std::env::split_paths(&path)
                .map(|d| d.join(exe))
                .find(|p| p.is_file())
            {
                out.push(Browser {
                    name,
                    executable: p,
                });
            }
        }
    }
    out
}

/// The arguments of an app-mode window on `url` with its own `profile`.
pub fn app_args(url: &str, profile: &Path) -> Vec<OsString> {
    let mut dir = OsString::from("--user-data-dir=");
    dir.push(profile);
    vec![
        format!("--app={url}").into(),
        dir,
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-sync".into(),
        "--window-size=900,720".into(),
    ]
}

/// The command that opens `url` in the default browser. Prefer
/// [`open_url`], which on Windows needs no helper process at all.
///
/// Windows: the URL protocol handler, never `cmd /c start`: cmd would read
/// a `&` of the query as a command separator (Rust does not quote an
/// argument without spaces) and is a console program, so a window would
/// flash from a GUI app. The fragment (the stage token) goes through the
/// handler unchanged.
pub fn default_browser_command(url: &str) -> (OsString, Vec<OsString>) {
    open_link_command(url)
}

/// Opens `url` in the default browser and returns at once. Windows asks the
/// shell (`ShellExecuteW`, the "open" verb): no console, no command line to
/// parse, nothing logged; elsewhere [`open_link_command`] is spawned. The
/// URL reaches the browser on its command line, as any link opened from
/// another program does.
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        windows_shell::shell_open(url)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let (cmd, args) = open_link_command(url);
        std::process::Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(drop)
    }
}

/// Starts `browser` in app mode on `url` with its own `profile`, detached
/// from our standard streams. Windows: the browser is a GUI program, so no
/// console window appears; `CREATE_NEW_PROCESS_GROUP` keeps a Ctrl+C in a
/// `tauri dev` terminal from reaching it (we close it ourselves).
pub fn spawn_app_window(
    browser: &Browser,
    url: &str,
    profile: &Path,
) -> std::io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(&browser.executable);
    cmd.args(app_args(url, profile))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
}

/// Brings the windows of process `pid` (the app-mode browser we started)
/// to the front. True when something was done.
///
/// - macOS: [`activate_command`] (AppKit, no Apple event).
/// - Windows: the process's visible top-level windows are restored if
///   minimised and asked to the foreground. Windows only grants the
///   foreground to the process the user is interacting with, so this works
///   when Clone Studio is in front (a click, a key); otherwise the taskbar
///   button flashes. `AllowSetForegroundWindow` first lets the page's own
///   `window.focus()` (the `focus` message) succeed too.
/// - Linux: nothing (the page's `window.focus()` is all there is).
pub fn activate(pid: u32) -> bool {
    #[cfg(target_os = "windows")]
    {
        windows_shell::activate(pid)
    }
    #[cfg(not(target_os = "windows"))]
    {
        match activate_command(pid) {
            Some((cmd, args)) => std::process::Command::new(cmd)
                .args(args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok(),
            None => false,
        }
    }
}

/// Asks the windows of process `pid` to close, as their close button does,
/// and returns how many were asked. Windows: `WM_CLOSE` to each top-level
/// window, so Chromium shuts down cleanly (killing it outright makes the
/// next start offer to "restore pages"); the caller then waits a moment and
/// kills what is left. Elsewhere 0: the caller kills the process.
pub fn request_close(pid: u32) -> usize {
    #[cfg(target_os = "windows")]
    {
        windows_shell::close_windows(pid)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = pid;
        0
    }
}

#[cfg(target_os = "windows")]
mod windows_shell {
    use std::path::PathBuf;

    use windows::Win32::Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE, WPARAM};
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, EnumWindows, GW_OWNER, GetWindow, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, PostMessageW, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow,
        ShowWindow, WM_CLOSE,
    };
    use windows::core::{BOOL, HSTRING, PCWSTR, w};

    /// The App Paths entry of `exe` (per user, then machine-wide): the
    /// full path an installer registered, quotes removed.
    pub fn app_path(exe: &str) -> Option<PathBuf> {
        let key = HSTRING::from(format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}"
        ));
        [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .find_map(|root| read_default(root, &key))
            .map(|s| PathBuf::from(s.trim().trim_matches('"')))
    }

    fn read_default(root: HKEY, key: &HSTRING) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its byte length are passed together; the
        // value read is the key's default (no value name) as a string.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(key.as_ptr()),
                PCWSTR::null(),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if r.is_err() {
            return None;
        }
        let n = (len as usize / 2).min(buf.len());
        let end = buf[..n].iter().position(|c| *c == 0).unwrap_or(n);
        Some(String::from_utf16_lossy(&buf[..end]))
    }

    /// `ShellExecuteW(open, url)` on this thread, COM initialised as the
    /// shell asks (apartment-threaded, no OLE1 DDE).
    pub fn shell_open(url: &str) -> std::io::Result<()> {
        let file = HSTRING::from(url);
        // SAFETY: COM is initialised for the call and released only if
        // this call took a reference (S_OK, S_FALSE); a thread already in
        // the multithreaded apartment answers RPC_E_CHANGED_MODE, and the
        // shell copes there. The strings outlive the call.
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let balance = init != RPC_E_CHANGED_MODE && init.is_ok();
            let h = ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if balance {
                CoUninitialize();
            }
            // Documented: a value over 32 is success, else an error code.
            let code = h.0 as isize;
            if code > 32 {
                Ok(())
            } else {
                Err(std::io::Error::other(format!(
                    "the shell could not open the link (code {code})"
                )))
            }
        }
    }

    /// The visible, unowned top-level windows of `pid`.
    pub(super) fn windows_of(pid: u32) -> Vec<HWND> {
        struct Search {
            pid: u32,
            found: Vec<HWND>,
        }
        unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
            // SAFETY: `data` is the `Search` below, alive for the whole
            // (synchronous) enumeration and touched by nothing else.
            let s = unsafe { &mut *(data.0 as *mut Search) };
            let mut owner = 0u32;
            // SAFETY: plain queries on a window handle the system gave us.
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut owner));
                if owner == s.pid
                    && IsWindowVisible(hwnd).as_bool()
                    && GetWindow(hwnd, GW_OWNER).is_err()
                {
                    s.found.push(hwnd);
                }
            }
            BOOL(1)
        }
        let mut s = Search {
            pid,
            found: Vec::new(),
        };
        // SAFETY: the callback reads `s` only during this call.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut s as *mut Search as isize)) };
        s.found
    }

    pub fn activate(pid: u32) -> bool {
        let found = windows_of(pid);
        // SAFETY: window handles from the enumeration; a window closed
        // since makes these calls fail harmlessly.
        unsafe {
            let _ = AllowSetForegroundWindow(pid);
            for &h in &found {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
            }
            if let Some(&h) = found.first() {
                let _ = SetForegroundWindow(h);
            }
        }
        !found.is_empty()
    }

    pub fn close_windows(pid: u32) -> usize {
        let found = windows_of(pid);
        for &h in &found {
            // SAFETY: as in `activate`; posting does not wait for the window.
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        found.len()
    }
}

/// The command that opens a web page (a source a turn used) in the default
/// browser. `url` must have passed `web_source::checked_url` (http or https,
/// no spaces or control characters). Windows goes through the URL protocol
/// handler, not `cmd /c start`, whose parser would read `&` in a query as a
/// command separator.
pub fn open_link_command(url: &str) -> (OsString, Vec<OsString>) {
    #[cfg(target_os = "macos")]
    {
        ("open".into(), vec![url.into()])
    }
    #[cfg(target_os = "windows")]
    {
        (
            "rundll32.exe".into(),
            vec!["url.dll,FileProtocolHandler".into(), url.into()],
        )
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        ("xdg-open".into(), vec![url.into()])
    }
}

/// The command that brings process `pid` to the front, where there is one
/// without extra permissions: macOS activates it through AppKit (no Apple
/// event, so no automation prompt). Elsewhere the page's own
/// `window.focus()` (the `focus` message) is all there is.
pub fn activate_command(pid: u32) -> Option<(OsString, Vec<OsString>)> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "ObjC.import('AppKit'); var a = $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid}); if (a) {{ a.activateWithOptions(2); }}"
        );
        Some((
            "osascript".into(),
            vec!["-l".into(), "JavaScript".into(), "-e".into(), script.into()],
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_mode_arguments() {
        let a = app_args(
            "http://127.0.0.1:47616/stage/#token=abc",
            Path::new("/data/stage-browser"),
        );
        assert_eq!(
            a[0],
            OsString::from("--app=http://127.0.0.1:47616/stage/#token=abc")
        );
        assert_eq!(a[1], OsString::from("--user-data-dir=/data/stage-browser"));
        assert!(
            a.iter()
                .all(|x| !x.to_string_lossy().contains("remote-debugging"))
        );
    }

    #[test]
    fn the_default_browser_is_never_reached_through_a_shell() {
        let url = "http://127.0.0.1:47616/stage/?ui=fr&x=1#token=abc";
        let (cmd, args) = default_browser_command(url);
        let cmd = cmd.to_string_lossy().to_lowercase();
        assert!(!cmd.contains("cmd") && !cmd.contains("powershell"), "{cmd}");
        assert_eq!(args.last().unwrap(), &OsString::from(url));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_finds_edge() {
        // Every Windows 10 and 11 has Edge; its App Paths entry too.
        let found = find_browsers();
        assert!(
            found.iter().any(|b| b.name == "Microsoft Edge"),
            "{found:?}"
        );
        for b in &found {
            assert!(
                b.executable.is_absolute() && b.executable.is_file(),
                "{b:?}"
            );
        }
        let edge = windows_shell::app_path("msedge.exe").expect("App Paths entry");
        assert!(
            edge.to_string_lossy()
                .to_lowercase()
                .ends_with("msedge.exe")
        );
        assert!(windows_shell::app_path("no-such-program.exe").is_none());
    }

    /// Opens an app-mode window on `about:blank` with a throwaway profile,
    /// brings it forward, closes it through its window:
    /// `cargo test -p cs-server app_window_round_trip -- --ignored`.
    #[cfg(target_os = "windows")]
    #[test]
    #[ignore]
    fn app_window_round_trip() {
        use std::time::{Duration, Instant};
        let b = find_browsers().into_iter().next().expect("a browser");
        let profile = tempfile::tempdir().unwrap();
        let mut child = spawn_app_window(&b, "about:blank", profile.path()).unwrap();
        let pid = child.id();
        let t0 = Instant::now();
        while windows_shell::windows_of(pid).is_empty() && t0.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(
            !windows_shell::windows_of(pid).is_empty(),
            "{} shows no window",
            b.name
        );
        assert!(activate(pid));
        assert!(request_close(pid) >= 1);
        let t0 = Instant::now();
        let mut exited = None;
        while t0.elapsed() < Duration::from_secs(10) {
            if let Ok(Some(s)) = child.try_wait() {
                exited = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if exited.is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        eprintln!(
            "{}: window after spawn, closed by WM_CLOSE: {:?} in {:?}",
            b.name,
            exited,
            t0.elapsed()
        );
        assert!(exited.is_some(), "{} did not close on WM_CLOSE", b.name);
    }

    #[test]
    fn activation_is_by_pid_only() {
        if let Some((_, args)) = activate_command(4242) {
            assert!(
                args.last()
                    .unwrap()
                    .to_string_lossy()
                    .contains("Identifier(4242)")
            );
        }
    }
}
