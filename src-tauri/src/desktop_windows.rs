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

//! Windows side of `desktop.rs`: Explorer windows through the shell's
//! `ShellWindows` collection (COM), running applications through the
//! visible top-level windows (Win32). Nothing is run from a listed value:
//! a key names a process instance (its id and start time, so a reused id is
//! never taken for it) and, for a window, its handle.
//!
//! Every function is blocking and initialises COM on its own thread
//! (apartment-threaded, as the shell asks), balanced before it returns.
use super::{Kind, Opened, Row};
use cs_lang::mt;
use cs_server::{ApiError, ApiResult};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IServiceProvider,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IShellBrowser, IShellWindows, IWebBrowser2, SID_STopLevelBrowser, ShellExecuteW, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW,
    GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SW_RESTORE, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, w};

pub const FILE_MANAGER: &str = "File Explorer";
pub fn description() -> String {
    mt!(desktop::windows::DESCRIPTION)
}

/// How long Explorer gets to show the window it was asked to open.
const OPEN_WAIT: Duration = Duration::from_secs(5);
/// How long an application gets to come to the front.
const FOCUS_WAIT: Duration = Duration::from_secs(1);

/// COM for the current call, released only if this call took a reference
/// (a thread already in the multithreaded apartment answers
/// `RPC_E_CHANGED_MODE`, and the shell's objects work there too).
struct Com(bool);
impl Com {
    fn init() -> Self {
        // SAFETY: balanced by `Drop` when it succeeded.
        let r = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        Com(r != RPC_E_CHANGED_MODE && r.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: this thread's own successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

// ---------------------------------------------------------------- Explorer

/// A path as compared: separators, case and a trailing separator aside
/// (NTFS names are case-insensitive by default).
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

/// One Explorer view: the COM object, the view's own window and the folder
/// it shows (none for virtual places such as Home or This PC).
///
/// The view's window is the tab's (`ShellTabWindowClass`) on Windows 11,
/// where one top-level window holds several tabs, each its own
/// `IWebBrowser2`; on a Windows without tabs it is the top-level window.
/// It is what a receipt keeps: closing by the top-level window alone could
/// not tell the assistant's tab from a sibling the user opened, and once
/// the user closed ours, a lone remaining sibling would have been closed in
/// its place.
type View = (IWebBrowser2, isize, Option<std::path::PathBuf>);

/// The view's own window (see [`View`]); its top-level window when the
/// shell gives no browser service.
fn view_window(view: &IWebBrowser2) -> Option<isize> {
    // SAFETY: COM calls on a live view object of this thread.
    unsafe {
        let tab = view
            .cast::<IServiceProvider>()
            .ok()
            .and_then(|sp| sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser).ok())
            .and_then(|b| b.GetWindow().ok())
            .filter(|h| !h.0.is_null());
        match tab {
            Some(h) => Some(h.0 as isize),
            None => view.HWND().ok().map(|h| h.0),
        }
    }
}

/// Every Explorer view open now.
fn shell_views() -> ApiResult<Vec<View>> {
    let failed = |_| ApiError::failed(mt!(desktop::windows::READ_FAILED));
    // SAFETY: COM is initialised by the caller; the objects are released
    // when dropped on this thread.
    unsafe {
        let windows: IShellWindows =
            CoCreateInstance(&ShellWindows, None, CLSCTX_ALL).map_err(failed)?;
        let mut out = Vec::new();
        for i in 0..windows.Count().map_err(failed)? {
            let Ok(item) = windows.Item(&VARIANT::from(i)) else {
                continue;
            };
            let Ok(view) = item.cast::<IWebBrowser2>() else {
                continue;
            };
            let Some(hwnd) = view_window(&view) else {
                continue;
            };
            let folder = view
                .LocationURL()
                .ok()
                .and_then(|u| tauri::Url::parse(&u.to_string()).ok())
                .and_then(|u| u.to_file_path().ok());
            out.push((view, hwnd, folder));
        }
        Ok(out)
    }
}

/// The process owning `hwnd` and its start time, as "pid:start".
fn instance_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    // SAFETY: a plain query; a stale handle gives pid 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(())?;
    Some(format!("{pid}:{}", start_time(pid)?))
}

pub fn open_folder(path: &Path) -> ApiResult<Opened> {
    let _com = Com::init();
    let before: std::collections::HashSet<isize> =
        shell_views()?.into_iter().map(|(_, h, _)| h).collect();
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: COM is initialised; the strings outlive the call. "explore"
    // asks Explorer itself, not whatever program the "open" verb of a
    // folder names (a third-party file manager would not be in the
    // collection read back).
    let h = unsafe {
        ShellExecuteW(
            None,
            w!("explore"),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // Documented: a value over 32 is success.
    if h.0 as isize <= 32 {
        return Err(ApiError::failed(mt!(desktop::windows::OPEN_FAILED)));
    }
    let deadline = Instant::now() + OPEN_WAIT;
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        let after = shell_views()?;
        // A view of the folder that was not there before (a new window, or
        // a new tab of one).
        let new = after.iter().find(|(_, hwnd, f)| {
            f.as_deref().is_some_and(|f| same_path(f, path)) && !before.contains(hwnd)
        });
        if let Some((_, hwnd, _)) = new {
            let instance = instance_of(HWND(*hwnd as *mut _))
                .ok_or_else(|| ApiError::failed("File Explorer's window closed at once."))?;
            return Ok(Opened {
                instance,
                id: *hwnd as u64,
            });
        }
    }
    Err(ApiError::failed(mt!(desktop::windows::NO_WINDOW_ID)))
}

pub fn close_folder(instance: &str, id: u64, _path: &Path) -> ApiResult<String> {
    let _com = Com::init();
    let hwnd = HWND(id as isize as *mut _);
    // SAFETY: a plain query on a handle; any value is accepted.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() || instance_of(hwnd).as_deref() != Some(instance)
    {
        // Closed by the user (or Explorer restarted): its handle is gone or
        // belongs to another process now.
        return Ok("already_closed".into());
    }
    // The receipt's own view (its tab), even if the user browsed elsewhere
    // in it, as Finder's window would be closed too; never a sibling tab.
    let views = shell_views()?;
    let Some((view, _, _)) = views.iter().find(|(_, h, _)| *h as u64 == id) else {
        return Ok("already_closed".into());
    };
    // SAFETY: COM calls on live view objects of this thread.
    let window = unsafe { view.HWND() }.ok().map(|h| h.0);
    let siblings = views
        .iter()
        .filter(|(v, _, _)| window.is_some() && unsafe { v.HWND() }.ok().map(|h| h.0) == window)
        .count();
    // One tab among others. `Quit` on any tab's view closes the tab shown,
    // that tab alone, whichever view it is called on (measured on Windows 11
    // build 26300: `Quit` on a background tab's view closed the active one,
    // the user's), and WM_CLOSE to a tab's window does nothing. So a tab is
    // closed only while it is the one shown, the first `ShellTabWindowClass`
    // of its window in z-order; a background tab is left open (closing the
    // window would close the user's other tabs), the receipt stays open,
    // and the user is told.
    if siblings > 1 {
        let top = window.map(|w| HWND(w as *mut _));
        // SAFETY: a plain query on a window handle.
        let shown = unsafe { FindWindowExW(top, None, w!("ShellTabWindowClass"), PCWSTR::null()) };
        if shown.ok().map(|h| h.0 as u64) != Some(id) {
            return Err(ApiError::failed(mt!(desktop::windows::BACKGROUND_TAB)));
        }
    }
    // SAFETY: a COM call on a live view object of this thread.
    unsafe { view.Quit() }.map_err(|_| ApiError::failed(mt!(desktop::windows::CLOSE_FAILED)))?;
    Ok("closed".into())
}

// ---------------------------------------------------------------- applications

/// The creation time of process `pid`, in 100 ns units (with its id, what
/// tells two processes apart).
fn start_time(pid: u32) -> Option<u64> {
    // SAFETY: the handle is closed below; the out-parameters are locals.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut e, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let r = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
        let _ = CloseHandle(h);
        r.ok()?;
        Some((u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime))
    }
}

fn exe_path(pid: u32) -> Option<String> {
    // SAFETY: the buffer and its length are passed together; the handle is
    // closed below.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// The program's name as its publisher wrote it (`FileDescription`, e.g.
/// "Google Chrome"), else its file name without extension.
fn app_name(exe: &str) -> String {
    let stem = Path::new(exe)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    file_description(exe)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or(stem)
}

fn file_description(exe: &str) -> Option<String> {
    let file = HSTRING::from(exe);
    // SAFETY: `data` holds the size the first call asked for; the pointers
    // VerQueryValueW returns point inside `data`, which outlives their use.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(file.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(file.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(
            data.as_ptr().cast(),
            w!("\\VarFileInfo\\Translation"),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || len < 4
        {
            return None;
        }
        let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
        let key = HSTRING::from(format!(
            "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
            pair[0], pair[1]
        ));
        if !VerQueryValueW(
            data.as_ptr().cast(),
            PCWSTR(key.as_ptr()),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || len == 0
        {
            return None;
        }
        let text = std::slice::from_raw_parts(ptr as *const u16, len as usize);
        let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]))
    }
}

/// A window the taskbar would show: visible, unowned, activatable, not a
/// tool window, titled, not cloaked (a suspended Store app's window is
/// visible but cloaked), and not the desktop or the taskbar itself.
fn is_app_window(hwnd: HWND) -> bool {
    // SAFETY: plain queries on a handle the enumeration gave; the buffers
    // and their lengths are passed together.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]);
        !matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        )
    }
}

fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: the buffer and its length are passed together.
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// The application windows, front to back.
fn app_windows() -> Vec<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the Vec below, alive for the whole synchronous
        // enumeration and touched by nothing else.
        let found = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        if is_app_window(hwnd) {
            found.push(hwnd);
        }
        BOOL(1)
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: the callback reads `found` only during this call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut found as *mut Vec<HWND> as isize)) };
    found
}

fn owner_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: a plain query; a stale handle gives 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub fn list(kind: Kind) -> ApiResult<Vec<Row>> {
    let mut rows: Vec<Row> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for hwnd in app_windows() {
        let pid = owner_pid(hwnd);
        let (Some(start), Some(exe)) = (start_time(pid), exe_path(pid)) else {
            continue;
        };
        let title = title(hwnd);
        // Store apps all run in ApplicationFrameHost: each window is its
        // own application, named by its title.
        let framed = Path::new(&exe)
            .file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("ApplicationFrameHost"));
        let app = if framed {
            title.clone()
        } else {
            app_name(&exe)
        };
        let per_window = kind == Kind::Windows || framed;
        let key = format!(
            "{pid}:{start}:{}",
            if per_window { hwnd.0 as usize } else { 0 }
        );
        if !seen.insert(key.clone()) {
            continue;
        }
        let label = if kind == Kind::Windows && !framed {
            format!("{app} — {title}")
        } else {
            app
        };
        rows.push(Row { key, label });
    }
    Ok(rows)
}

pub fn focus(key: &str) -> ApiResult<()> {
    let gone = || ApiError::failed(mt!(desktop::windows::APP_GONE));
    let mut parts = key.split(':');
    let (Some(pid), Some(start), Some(hwnd), None) = (
        parts.next().and_then(|p| p.parse::<u32>().ok()),
        parts.next().and_then(|p| p.parse::<u64>().ok()),
        parts.next().and_then(|p| p.parse::<usize>().ok()),
        parts.next(),
    ) else {
        return Err(ApiError::invalid(mt!(desktop::CHOOSE_APP)));
    };
    if start_time(pid) != Some(start) {
        return Err(gone());
    }
    let target = if hwnd != 0 {
        let h = HWND(hwnd as *mut _);
        // SAFETY: a plain query on a handle; any value is accepted.
        (unsafe { IsWindow(Some(h)) }.as_bool() && owner_pid(h) == pid).then_some(h)
    } else {
        app_windows().into_iter().find(|h| owner_pid(*h) == pid)
    }
    .ok_or_else(gone)?;
    // SAFETY: window handles checked above; a window closed since makes
    // these calls fail harmlessly. Windows gives the foreground only to the
    // process the user is using: joining the input of the window in front
    // for the call lets the request through, as the taskbar does, and is
    // undone at once.
    unsafe {
        if IsIconic(target).as_bool() {
            let _ = ShowWindow(target, SW_RESTORE);
        }
        let front = GetForegroundWindow();
        let front_thread = GetWindowThreadProcessId(front, None);
        let ours = GetCurrentThreadId();
        let joined = front_thread != 0
            && front_thread != ours
            && AttachThreadInput(ours, front_thread, true).as_bool();
        let _ = BringWindowToTop(target);
        let _ = SetForegroundWindow(target);
        if joined {
            let _ = AttachThreadInput(ours, front_thread, false);
        }
    }
    // A successful request alone does not mean the focus changed.
    let deadline = Instant::now() + FOCUS_WAIT;
    while Instant::now() < deadline {
        // SAFETY: a plain query.
        if owner_pid(unsafe { GetForegroundWindow() }) == pid {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(ApiError::failed(mt!(desktop::windows::NOT_FRONT)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_as_ntfs_names() {
        assert!(same_path(
            Path::new(r"C:\Users\A\Music\"),
            Path::new("c:/users/a/music")
        ));
        assert!(!same_path(
            Path::new(r"C:\Users\A\Music"),
            Path::new(r"C:\Users\A\Musics")
        ));
    }

    /// The listing reads the real desktop (no window is touched) and every
    /// key names a running process that `focus` would accept.
    #[test]
    fn running_applications_are_listed_with_process_keys() {
        for kind in [Kind::Apps, Kind::Windows] {
            for row in list(kind).unwrap() {
                let pid: u32 = row.key.split(':').next().unwrap().parse().unwrap();
                assert!(start_time(pid).is_some(), "{}", row.label);
                assert!(!row.label.is_empty());
            }
        }
        assert!(focus("1:2:3").is_err(), "an unknown process is refused");
        assert!(focus("garbage").is_err());
    }

    /// Live: File Explorer and a throwaway window of this test's own. Opens
    /// two folders (on Windows 11 often two tabs of one window), closes the
    /// first and checks the second is still open, answers "already_closed"
    /// for the stale handle and for a view the user closed, reveals a file,
    /// lists the taskbar's windows and brings a window this test started to
    /// the front. Every window it opens is closed again.
    ///
    /// ```sh
    /// cargo test -p clone-studio --lib desktop_windows -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "opens File Explorer windows and a small window on the desktop"]
    fn explorer_and_focus_live() {
        use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor};
        let root = std::env::temp_dir().join(format!("cs-desktop-live-{}", std::process::id()));
        let (a, b) = (root.join("alpha folder"), root.join("beta folder"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let file = a.join("reveal me.txt");
        std::fs::write(&file, "x").unwrap();
        let _com = Com::init();
        // On a failure too: every view still showing the test's folders,
        // and any window holding one of them in another tab, is closed.
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let Ok(views) = shell_views() else { return };
                let ours: Vec<isize> = views
                    .iter()
                    .filter(|(_, _, f)| f.as_deref().is_some_and(|f| f.starts_with(&self.0)))
                    .filter_map(|(v, _, _)| unsafe { v.HWND() }.ok().map(|h| h.0))
                    .collect();
                for (v, _, _) in &views {
                    if unsafe { v.HWND() }.is_ok_and(|h| ours.contains(&h.0)) {
                        let _ = unsafe { v.Quit() };
                    }
                }
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        let view_of = |id: u64| {
            shell_views()
                .unwrap()
                .into_iter()
                .find(|(_, h, _)| *h as u64 == id)
        };
        let wait_gone = |id: u64| {
            let t = Instant::now();
            while view_of(id).is_some() && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(100));
            }
            view_of(id).is_none()
        };
        let top = |id: u64| unsafe { GetAncestor(HWND(id as isize as *mut _), GA_ROOT) }.0 as usize;

        let t = Instant::now();
        let oa = open_folder(&a).unwrap();
        println!(
            "opened A in {:?}: view {:#x}, window {:#x}",
            t.elapsed(),
            oa.id,
            top(oa.id)
        );
        let ob = open_folder(&b).unwrap();
        println!("opened B: view {:#x}, window {:#x}", ob.id, top(ob.id));
        assert_ne!(oa.id, ob.id, "two views");
        let tabs = top(oa.id) == top(ob.id);
        println!(
            "A and B are {}",
            if tabs {
                "two tabs of one window"
            } else {
                "two windows"
            }
        );

        assert_eq!(close_folder(&oa.instance, oa.id, &a).unwrap(), "closed");
        assert!(wait_gone(oa.id), "A's view closed");
        assert!(
            view_of(ob.id).is_some(),
            "B (a sibling tab or another window) stays open"
        );
        assert_eq!(
            close_folder(&oa.instance, oa.id, &a).unwrap(),
            "already_closed",
            "stale handle"
        );

        // The user closes B themselves.
        let (vb, _, _) = view_of(ob.id).unwrap();
        unsafe { vb.Quit() }.unwrap();
        drop(vb);
        assert!(wait_gone(ob.id));
        assert_eq!(
            close_folder(&ob.instance, ob.id, &b).unwrap(),
            "already_closed",
            "closed by the user"
        );

        // Two tabs of one window: our view of A, and a new tab of the same
        // window (Explorer's own "new tab" command, the one Ctrl+T sends,
        // posted to A's tab: undocumented, used only by this test) moved to
        // B. Closing ours must leave the window and B's tab open.
        let oa = open_folder(&a).unwrap();
        let before: std::collections::HashSet<isize> = shell_views()
            .unwrap()
            .into_iter()
            .map(|(_, h, _)| h)
            .collect();
        unsafe {
            use windows::Win32::Foundation::WPARAM;
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_COMMAND};
            PostMessageW(
                Some(HWND(oa.id as isize as *mut _)),
                WM_COMMAND,
                WPARAM(0xA21B),
                LPARAM(0),
            )
            .unwrap();
        }
        let t = Instant::now();
        let fresh = loop {
            let found = shell_views()
                .unwrap()
                .into_iter()
                .find(|(_, h, _)| !before.contains(h));
            if found.is_some() || t.elapsed() > OPEN_WAIT {
                break found;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let (vt, _, _) = fresh.expect("a new tab");
        let url = VARIANT::from(HSTRING::from(b.as_os_str()).to_string().as_str());
        let empty = VARIANT::default();
        unsafe { vt.Navigate2(&url, Some(&empty), Some(&empty), Some(&empty), Some(&empty)) }
            .unwrap();
        drop(vt);
        let t = Instant::now();
        let sibling = loop {
            let found = shell_views().unwrap().into_iter().find(|(_, h, f)| {
                !before.contains(h) && f.as_deref().is_some_and(|f| same_path(f, &b))
            });
            if found.is_some() || t.elapsed() > OPEN_WAIT {
                break found;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let (_, sid, _) = sibling.expect("B's tab");
        let sid = sid as u64;
        println!(
            "new tab: B is {}",
            if top(sid) == top(oa.id) {
                "a tab beside A"
            } else {
                "in another window"
            }
        );
        let same_window = top(sid) == top(oa.id);
        let refused = close_folder(&oa.instance, oa.id, &a);
        println!("closing A's tab beside B: {refused:?}");
        if same_window {
            assert!(refused.is_err(), "one tab among others is not closed");
            assert!(
                view_of(oa.id).is_some() && view_of(sid).is_some(),
                "both tabs stay"
            );
        } else {
            assert_eq!(refused.unwrap(), "closed");
            assert!(wait_gone(oa.id));
            assert!(view_of(sid).is_some(), "the other window stays open");
        }
        // B's tab, the one shown, closed through a receipt of its own: that
        // tab alone goes; A, then alone in the window, is closed by its
        // receipt.
        let ib = instance_of(HWND(sid as isize as *mut _)).unwrap();
        assert_eq!(close_folder(&ib, sid, &b).unwrap(), "closed");
        let (b_gone, a_gone) = (wait_gone(sid), view_of(oa.id).is_none());
        println!("after closing B's tab, the one shown: B gone {b_gone}, A gone {a_gone}");
        assert!(b_gone);
        if same_window {
            assert!(!a_gone, "closing the tab shown left its sibling");
        }
        if !a_gone {
            assert_eq!(close_folder(&oa.instance, oa.id, &a).unwrap(), "closed");
            let gone = wait_gone(oa.id);
            println!("then close_folder on A, alone in its window now: A gone {gone}");
            assert!(gone);
        }
        assert_eq!(
            close_folder(&oa.instance, oa.id, &a).unwrap(),
            "already_closed"
        );

        // Reveal: the opener plugin's call, as `reveal_path` makes it.
        let before: std::collections::HashSet<isize> = shell_views()
            .unwrap()
            .into_iter()
            .map(|(_, h, _)| h)
            .collect();
        tauri_plugin_opener::reveal_item_in_dir(&file).unwrap();
        let t = Instant::now();
        let revealed = loop {
            let found = shell_views().unwrap().into_iter().find(|(_, h, f)| {
                !before.contains(h) && f.as_deref().is_some_and(|f| same_path(f, &a))
            });
            if found.is_some() || t.elapsed() > OPEN_WAIT {
                break found;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let (rv, rid, _) = revealed.expect("the revealed file's folder is shown");
        println!("revealed in {:?}", t.elapsed());
        unsafe { rv.Quit() }.unwrap();
        drop(rv);
        assert!(wait_gone(rid as u64));

        // Applications: a window of our own, found in the taskbar's list and
        // brought to the front.
        let title = format!("cs-focus-probe-{}", std::process::id());
        let mut probe = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object Windows.Forms.Form; $f.Text = $env:CS_TITLE; $f.Width = 300; $f.Height = 120; [Windows.Forms.Application]::Run($f)",
            ])
            .env("CS_TITLE", &title)
            .spawn()
            .unwrap();
        let t = Instant::now();
        let row = loop {
            let row = list(Kind::Windows)
                .unwrap()
                .into_iter()
                .find(|r| r.label.contains(&title));
            if row.is_some() || t.elapsed() > Duration::from_secs(20) {
                break row;
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        let row = row.expect("the probe window is listed");
        let apps = list(Kind::Apps).unwrap();
        println!(
            "{} applications listed; probe as {:?}",
            apps.len(),
            row.label
        );
        // Something else in front first (a fresh Explorer view), so the
        // focus has to move.
        let oc = open_folder(&a).unwrap();
        let t = Instant::now();
        let focused = focus(&row.key);
        let front = owner_pid(unsafe { GetForegroundWindow() });
        println!(
            "focus: {focused:?} in {:?}, foreground pid {front}, probe pid {}",
            t.elapsed(),
            probe.id()
        );
        assert_eq!(close_folder(&oc.instance, oc.id, &a).unwrap(), "closed");
        let _ = probe.kill();
        let _ = probe.wait();
        let _ = std::fs::remove_dir_all(&root);
        focused.unwrap();
        assert_eq!(front, probe.id());
        assert!(focus(&row.key).is_err(), "a closed application is refused");
    }
}
