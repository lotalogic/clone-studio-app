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

//! Model processes must not outlive the app.
//!
//! The servers (`llama-server`, `zonos3-server`, the OmniVoice sidecar) are
//! killed when the engine drops them (`kill_on_drop`), but nothing runs when
//! the app itself dies without unwinding: a crash, `kill -9`, or every
//! `tauri dev` rebuild. Two `llama-server` and two `zonos3-server` were once
//! found alive at the same time that way: 8 GB gone, and macOS then refused
//! to start audio output. Two mechanisms, each enough on its own in the
//! common case, together for the rest:
//!
//! 1. **A watchdog per third-party server** ([`spawn_watchdog`]): a `/bin/sh`
//!    blocked reading a pipe whose only write end is held by the app. When
//!    the app dies, for any reason, the kernel closes that end; the read
//!    returns EOF and the watchdog sends SIGTERM to the server, then SIGKILL
//!    after 2 s. No polling, no pid of the parent to trust. Our own Python
//!    sidecar needs none: it already exits when its stdin closes. Linux's
//!    `PR_SET_PDEATHSIG` was not used: it fires when the *thread* that
//!    spawned the child exits, and tokio's blocking threads come and go.
//!    **Windows**: a Job Object per child with
//!    `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` ([`Job`]). The app holds the only
//!    handle (not inheritable, so no other child keeps it open); when the
//!    app dies the kernel closes it and kills every process in the job: the
//!    child *and what it started* (the venv's `python.exe` is a launcher
//!    that runs the real interpreter as its own child, the standalone
//!    yt-dlp a bootloader that runs Python). There every tracked child gets
//!    a job, the sidecars too, and [`Tree`] gives one to the short-lived
//!    commands (uv, yt-dlp). A child is assigned right after it is spawned,
//!    not created suspended (tokio does not hand out its main thread): what
//!    it starts in the first microseconds would escape, and none of ours
//!    starts anything that early.
//!    Dropping a [`Guard`] there closes the job too, which kills what is
//!    left of the tree: the engine only drops it once it stopped the child.
//! 2. **A startup sweep** ([`ChildRegistry::sweep`]): each child is recorded
//!    in `<data>/run/children.json` with its pid, start time and executable
//!    path, and the same for the app that started it. At startup, an entry
//!    whose parent is gone is killed if a process with that pid is still
//!    alive *and* has the same start time and executable; otherwise it is
//!    only forgotten. Never by name, so a recycled pid is never killed, and
//!    never the children of another running instance (the parent still
//!    alive), such as a development build sharing the data directory.
//!
//! What it cannot do: a watchdog killed together with the app (`kill -9`
//! on the whole process group) leaves the server to the next sweep. On
//! Windows the sweep kills with `TerminateProcess` at once (there is no
//! SIGTERM to send a console-less process), after checking the identity on
//! the very handle it terminates, so no recycled pid can be hit.
//!
//! Every child is also spawned without a console window on Windows
//! ([`no_window`]): the app is a GUI program, and each console child would
//! otherwise flash a terminal up.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
#[cfg(not(windows))]
use std::time::Duration;

/// Who a pid is: what makes it the same process and not a recycled pid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    /// Start time, microseconds since the Unix epoch (macOS), clock ticks
    /// since boot (Linux) or the creation `FILETIME` in 100 ns units since
    /// 1601 (Windows): only ever compared for equality.
    pub start: u64,
    /// The executable's path as the OS reports it.
    pub exe: PathBuf,
}

/// One child in the pidfile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildEntry {
    /// e.g. "llama-server", for the log.
    pub kind: String,
    pub pid: u32,
    pub identity: ProcessIdentity,
    pub parent_pid: u32,
    pub parent: ProcessIdentity,
}

/// What the startup sweep did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Orphans killed: (kind, pid).
    pub killed: Vec<(String, u32)>,
    /// Entries forgotten: the process had already exited, or its pid now
    /// belongs to another program.
    pub forgotten: usize,
    /// Entries of another instance that is still running, kept.
    pub kept: usize,
}

/// What to do with one entry at startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Kill,
    Forget,
    Keep,
}

/// The sweep's rule, given a way to look a pid up (injected in tests).
pub fn judge(e: &ChildEntry, identity_of: &dyn Fn(u32) -> Option<ProcessIdentity>) -> Verdict {
    if identity_of(e.parent_pid).as_ref() == Some(&e.parent) {
        return Verdict::Keep;
    }
    if identity_of(e.pid).as_ref() == Some(&e.identity) {
        Verdict::Kill
    } else {
        Verdict::Forget
    }
}

/// The pidfile. One per data directory; share it behind an `Arc`.
pub struct ChildRegistry {
    path: PathBuf,
    lock: Mutex<()>,
}

impl ChildRegistry {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    /// `<data>/run/children.json`.
    pub fn in_data_dir(root: &Path) -> Self {
        Self::new(root.join("run").join("children.json"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read(&self) -> Vec<ChildEntry> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write(&self, entries: &[ChildEntry]) {
        let r = (|| {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            if entries.is_empty() {
                match std::fs::remove_file(&self.path) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                    _ => return Ok(()),
                }
            }
            let tmp = self.path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(entries)?)?;
            std::fs::rename(&tmp, &self.path)
        })();
        if let Err(e) = r {
            log::warn!("could not update {}: {e}", self.path.display());
        }
    }

    fn update(&self, change: impl FnOnce(&mut Vec<ChildEntry>)) {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut entries = self.read();
        change(&mut entries);
        self.write(&entries);
    }

    /// Records `pid` (just spawned by this process). Blocking file I/O.
    /// Returns false if the OS could not say who it is (not recorded).
    pub fn add(&self, kind: &str, pid: u32) -> bool {
        let me = std::process::id();
        let (Some(identity), Some(parent)) = (identity(pid), identity(me)) else {
            return false;
        };
        let entry = ChildEntry {
            kind: kind.to_string(),
            pid,
            identity,
            parent_pid: me,
            parent,
        };
        self.update(|v| {
            v.retain(|e| e.pid != pid);
            v.push(entry);
        });
        true
    }

    /// Forgets `pid` (it was stopped). Blocking file I/O.
    pub fn remove(&self, pid: u32) {
        self.update(|v| v.retain(|e| e.pid != pid));
    }

    /// At startup: kills the children of dead instances that are still
    /// alive (see the module doc). Blocking: it waits up to 2 s per orphan
    /// for SIGTERM to work before SIGKILL.
    pub fn sweep(&self) -> SweepReport {
        self.sweep_with(&identity, &terminate)
    }

    pub fn sweep_with(
        &self,
        identity_of: &dyn Fn(u32) -> Option<ProcessIdentity>,
        kill: &dyn Fn(u32, &ProcessIdentity),
    ) -> SweepReport {
        let mut report = SweepReport::default();
        self.update(|entries| {
            entries.retain(|e| match judge(e, identity_of) {
                Verdict::Keep => {
                    report.kept += 1;
                    true
                }
                Verdict::Kill => {
                    log::warn!(
                        "killing a {} (pid {}) left over by an instance that did not exit cleanly",
                        e.kind,
                        e.pid
                    );
                    kill(e.pid, &e.identity);
                    report.killed.push((e.kind.clone(), e.pid));
                    false
                }
                Verdict::Forget => {
                    report.forgotten += 1;
                    false
                }
            });
        });
        report
    }

    /// Records a child just spawned and, with `watchdog`, gives it a
    /// watchdog (on Windows every tracked child gets its job, see the module
    /// doc). The returned guard forgets it (and ends the watchdog) when
    /// dropped: keep it next to the `Child`, declared after it.
    pub async fn track(self: &Arc<Self>, kind: &'static str, pid: u32, watchdog: bool) -> Guard {
        let dog = if watchdog || cfg!(windows) {
            match spawn_watchdog(pid) {
                Ok(c) => Some(c),
                Err(e) => {
                    log::warn!("no watchdog for {kind} (pid {pid}): {e}");
                    None
                }
            }
        } else {
            None
        };
        let me = self.clone();
        let _ = tokio::task::spawn_blocking(move || me.add(kind, pid)).await;
        Guard {
            pid,
            registry: self.clone(),
            _watchdog: dog,
        }
    }
}

/// A tracked child: forgotten from the pidfile when dropped, its watchdog
/// (if any) killed.
pub struct Guard {
    pid: u32,
    registry: Arc<ChildRegistry>,
    _watchdog: Option<Watchdog>,
}

/// What keeps a child from outliving the app: the watchdog process (Unix),
/// the child's Job Object (Windows).
#[cfg(unix)]
pub type Watchdog = tokio::process::Child;
#[cfg(windows)]
pub type Watchdog = Job;
#[cfg(not(any(unix, windows)))]
pub type Watchdog = ();

impl Drop for Guard {
    fn drop(&mut self) {
        let (pid, reg) = (self.pid, self.registry.clone());
        // A small file write; off the async threads when there are some.
        match tokio::runtime::Handle::try_current() {
            Ok(h) => {
                h.spawn_blocking(move || reg.remove(pid));
            }
            Err(_) => reg.remove(pid),
        }
    }
}

#[cfg(unix)]
const WATCHDOG_SCRIPT: &str = "trap '' HUP INT
read _ignored
kill -TERM \"$1\" 2>/dev/null || exit 0
i=0
while kill -0 \"$1\" 2>/dev/null && [ $i -lt 20 ]; do sleep 0.1; i=$((i+1)); done
kill -KILL \"$1\" 2>/dev/null
exit 0";

/// Starts the watchdog of `pid` (see the module doc). Keep the returned
/// handle for as long as the child should live. Unix: dropping it kills the
/// watchdog only, never the child. Windows: the child's Job Object; dropping
/// it kills what is left of the child's tree. Elsewhere it fails.
pub fn spawn_watchdog(pid: u32) -> std::io::Result<Watchdog> {
    #[cfg(windows)]
    {
        let job = Job::new()?;
        job.assign(pid)?;
        Ok(job)
    }
    #[cfg(unix)]
    {
        use std::process::Stdio;
        // Rust opens the pipe close-on-exec: no other child inherits the
        // write end, so only this process's death (or this handle) closes
        // it.
        tokio::process::Command::new("/bin/sh")
            .args(["-c", WATCHDOG_SCRIPT, "cs-watchdog", &pid.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "no watchdog on this platform",
        ))
    }
}

/// Spawns without a console window on Windows (a no-op elsewhere): every
/// child of the engine is a console program, and the app has no console.
pub fn no_window(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// The lines of a child's output pipe, decoded lossily: what a child writes
/// is not always UTF-8 (on Windows, `cmd.exe` and other console programs a
/// child starts write in the OEM code page). `tokio`'s `lines()` fails on
/// such a line, the reader then stops and drops the pipe's read end, and the
/// child's next write to it fails: a Python host died of it (exit 120, its
/// stderr flush failing at exit). Ends only at end of file or on a read
/// error.
pub struct LossyLines<R> {
    reader: tokio::io::BufReader<R>,
    buf: Vec<u8>,
}

pub fn lossy_lines<R: tokio::io::AsyncRead + Unpin>(pipe: R) -> LossyLines<R> {
    LossyLines {
        reader: tokio::io::BufReader::new(pipe),
        buf: Vec::new(),
    }
}

impl<R: tokio::io::AsyncRead + Unpin> LossyLines<R> {
    /// The next line without its line ending; `None` at end of file.
    pub async fn next_line(&mut self) -> std::io::Result<Option<String>> {
        use tokio::io::AsyncBufReadExt;
        self.buf.clear();
        if self.reader.read_until(b'\n', &mut self.buf).await? == 0 {
            return Ok(None);
        }
        while matches!(self.buf.last(), Some(b'\n' | b'\r')) {
            self.buf.pop();
        }
        Ok(Some(String::from_utf8_lossy(&self.buf).into_owned()))
    }
}

/// A child and everything it starts, killed together: on Windows the
/// child's own Job Object, so the tree also dies with the app; elsewhere
/// nothing (the caller that needs a group kill makes a process group, see
/// `media/ytdlp.rs`, and the others are reaped by `kill_on_drop`). Dropping
/// it on Windows kills what is left of the tree: keep it until the child
/// was waited for.
pub struct Tree {
    #[cfg(windows)]
    job: Option<Job>,
}

impl Tree {
    /// Takes in `child` (just spawned). Never fails: without a job (the OS
    /// refused one, which is logged) the child is only what `kill_on_drop`
    /// reaches.
    pub fn of(child: &tokio::process::Child) -> Self {
        #[cfg(windows)]
        {
            let job = child.id().and_then(|pid| {
                Job::new()
                    .and_then(|j| j.assign(pid).map(|()| j))
                    .map_err(|e| log::warn!("no job object for pid {pid}: {e}"))
                    .ok()
            });
            Self { job }
        }
        #[cfg(not(windows))]
        {
            let _ = child;
            Self {}
        }
    }

    /// Kills the whole tree now (Windows); a no-op elsewhere.
    pub fn kill(&self) {
        #[cfg(windows)]
        if let Some(j) = &self.job {
            j.terminate();
        }
    }
}

/// A Job Object that kills its processes when its last handle closes: the
/// app's death, or [`Job`]'s drop.
#[cfg(windows)]
pub struct Job {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// SAFETY: a kernel handle is a process-wide value usable from any thread;
// `Job` only passes it to thread-safe Win32 calls and closes it once, in
// `drop`.
#[cfg(windows)]
unsafe impl Send for Job {}
// SAFETY: as above; no method takes `&mut self` or changes the handle.
#[cfg(windows)]
unsafe impl Sync for Job {}

#[cfg(windows)]
impl Job {
    /// A new, empty job with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. The
    /// handle is not inheritable (no security attributes), so no child
    /// keeps the job alive after the app.
    pub fn new() -> std::io::Result<Self> {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };
        // SAFETY: both pointers may be null (default security, no name).
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        // Owns the handle from here: an error below closes it.
        let job = Self { handle };
        // SAFETY: plain old data; all-zero is a valid "no limit" value.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `info` is the structure this information class takes, and
        // the length says so.
        let ok = unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    }

    /// Puts process `pid` in the job (nested jobs are fine since Windows 8,
    /// so a launcher's own job or the terminal's does not refuse it). Its
    /// children from now on join it too.
    pub fn assign(&self, pid: u32) -> std::io::Result<()> {
        use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
        use windows_sys::Win32::System::Threading::{PROCESS_SET_QUOTA, PROCESS_TERMINATE};
        let process = win::Handle::open(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE)?;
        // SAFETY: both handles are valid for the duration of the call.
        if unsafe { AssignProcessToJobObject(self.handle, process.0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Kills every process in the job now.
    pub fn terminate(&self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: a valid job handle; failure (all gone already) is harmless.
        unsafe { TerminateJobObject(self.handle, 1) };
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed only here.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle) };
    }
}

#[cfg(windows)]
mod win {
    use super::ProcessIdentity;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
    };

    /// A process handle, closed on drop. While it is open the process
    /// object, and so its pid, cannot be reused.
    pub(super) struct Handle(pub(super) HANDLE);

    impl Handle {
        pub(super) fn open(pid: u32, access: u32) -> std::io::Result<Self> {
            if pid == 0 {
                return Err(std::io::ErrorKind::InvalidInput.into());
            }
            // SAFETY: no pointers; a null result is an error.
            let h = unsafe { OpenProcess(access, 0, pid) };
            if h.is_null() {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(Self(h))
            }
        }

        /// Who the process is, `None` once it exited (a handle keeps an
        /// exited process's object around, like a zombie). Needs
        /// `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE`.
        pub(super) fn identity(&self) -> Option<ProcessIdentity> {
            // SAFETY: a valid handle; a zero timeout only polls.
            if unsafe { WaitForSingleObject(self.0, 0) } != WAIT_TIMEOUT {
                return None;
            }
            let zero = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            // SAFETY: four valid FILETIME out-pointers.
            let ok = unsafe {
                GetProcessTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user)
            };
            if ok == 0 {
                return None;
            }
            let start =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            // Long paths (\\?\…) fit in 32 K UTF-16 units.
            let mut buf = vec![0u16; 32_768];
            let mut len = buf.len() as u32;
            // SAFETY: `len` is the buffer's capacity in UTF-16 units; the
            // call writes at most that and sets `len` to what it wrote.
            let ok = unsafe {
                QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
            };
            if ok == 0 {
                return None;
            }
            buf.truncate(len as usize);
            use std::os::windows::ffi::OsStringExt;
            Some(ProcessIdentity {
                start,
                exe: PathBuf::from(std::ffi::OsString::from_wide(&buf)),
            })
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed only here.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub(super) const QUERY: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
}

/// SIGTERM, up to 2 s for it to exit, then SIGKILL, each only while the pid
/// is still that process. Windows: `TerminateProcess` on a handle whose
/// identity was checked, then up to 2 s for it to go.
fn terminate(pid: u32, who: &ProcessIdentity) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
        };
        let Ok(h) = win::Handle::open(pid, win::QUERY | PROCESS_TERMINATE) else {
            return;
        };
        if h.identity().as_ref() != Some(who) {
            return;
        }
        // SAFETY: a valid handle with terminate rights, to the process
        // just identified (the handle pins it: no pid reuse in between).
        unsafe {
            TerminateProcess(h.0, 1);
            WaitForSingleObject(h.0, 2_000);
        }
    }
    #[cfg(unix)]
    {
        let same = || identity(pid).as_ref() == Some(who);
        let Ok(p) = libc::pid_t::try_from(pid) else {
            return;
        };
        // SAFETY: kill(2) has no memory effects; `p` is a positive pid.
        unsafe { libc::kill(p, libc::SIGTERM) };
        for _ in 0..20 {
            if !same() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if same() {
            // SAFETY: as above.
            unsafe { libc::kill(p, libc::SIGKILL) };
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, who, Duration::ZERO);
    }
}

/// Who `pid` is now, or `None` if no such process, it exited, or the OS
/// will not let us look (another user's process: never ours to kill).
#[cfg(windows)]
pub fn identity(pid: u32) -> Option<ProcessIdentity> {
    win::Handle::open(pid, win::QUERY).ok()?.identity()
}

/// Who `pid` is now, or `None` if no such process (or the OS will not say).
#[cfg(target_os = "macos")]
pub fn identity(pid: u32) -> Option<ProcessIdentity> {
    let p = libc::c_int::try_from(pid).ok().filter(|p| *p > 0)?;
    // SAFETY: proc_bsdinfo is plain old data; proc_pidinfo writes at most
    // `size` bytes into it and returns how many.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(
            p,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if n != size {
        return None;
    }
    // Zombies (exited, not reaped) are not alive for this purpose.
    if info.pbi_status == libc::SZOMB {
        return None;
    }
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as large as we say.
    let len = unsafe { libc::proc_pidpath(p, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if len <= 0 {
        return None;
    }
    buf.truncate(len as usize);
    use std::os::unix::ffi::OsStringExt;
    Some(ProcessIdentity {
        start: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
        exe: PathBuf::from(std::ffi::OsString::from_vec(buf)),
    })
}

/// Who `pid` is now, or `None` if no such process.
#[cfg(target_os = "linux")]
pub fn identity(pid: u32) -> Option<ProcessIdentity> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name is in parentheses and may hold spaces: fields count
    // from the last ')'. State is field 3, start time field 22.
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    if fields.first() == Some(&"Z") {
        return None;
    }
    let start = fields.get(19)?.parse().ok()?;
    let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(ProcessIdentity { start, exe })
}

/// Not implemented here (see the module doc): the sweep then never kills.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn identity(_pid: u32) -> Option<ProcessIdentity> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn id(start: u64, exe: &str) -> ProcessIdentity {
        ProcessIdentity {
            start,
            exe: exe.into(),
        }
    }

    fn entry(
        pid: u32,
        me: ProcessIdentity,
        parent_pid: u32,
        parent: ProcessIdentity,
    ) -> ChildEntry {
        ChildEntry {
            kind: "llama-server".into(),
            pid,
            identity: me,
            parent_pid,
            parent,
        }
    }

    /// A line in the OEM code page (cp850 "exécutable") neither ends the
    /// reading nor loses the lines after it.
    #[tokio::test]
    async fn lossy_lines_read_past_a_line_that_is_not_utf8() {
        let data: &[u8] = b"first\r\nun programme ex\x82cutable\r\nlast\nno end";
        let mut lines = lossy_lines(data);
        let mut got = Vec::new();
        while let Some(l) = lines.next_line().await.unwrap() {
            got.push(l);
        }
        assert_eq!(
            got,
            ["first", "un programme ex\u{fffd}cutable", "last", "no end"]
        );
    }

    #[test]
    fn judges_entries() {
        let server = id(100, "/rt/llama-server");
        let app = id(50, "/Applications/Clone Studio");
        let e = entry(10, server.clone(), 1, app.clone());
        let lookup = |table: Vec<(u32, ProcessIdentity)>| {
            move |pid: u32| {
                table
                    .iter()
                    .find(|(p, _)| *p == pid)
                    .map(|(_, i)| i.clone())
            }
        };
        // Parent gone, child alive and the same: an orphan.
        assert_eq!(
            judge(&e, &lookup(vec![(10, server.clone())])),
            Verdict::Kill
        );
        // Stale: the child exited too.
        assert_eq!(judge(&e, &lookup(vec![])), Verdict::Forget);
        // Recycled pid: same path, another start time.
        assert_eq!(
            judge(&e, &lookup(vec![(10, id(999, "/rt/llama-server"))])),
            Verdict::Forget
        );
        // Recycled pid: another program.
        assert_eq!(
            judge(&e, &lookup(vec![(10, id(100, "/bin/zsh"))])),
            Verdict::Forget
        );
        // The parent still runs (another instance): never touched.
        assert_eq!(
            judge(&e, &lookup(vec![(1, app.clone()), (10, server.clone())])),
            Verdict::Keep
        );
        // The parent's pid now belongs to someone else: the parent is gone.
        assert_eq!(
            judge(
                &e,
                &lookup(vec![(1, id(51, "/sbin/launchd")), (10, server)])
            ),
            Verdict::Kill
        );
    }

    #[test]
    fn sweep_rewrites_the_pidfile() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ChildRegistry::in_data_dir(dir.path());
        let app = id(1, "/app");
        let other_app = id(2, "/app");
        reg.update(|v| {
            v.push(entry(10, id(10, "/s"), 1, app.clone())); // orphan
            v.push(entry(11, id(11, "/s"), 1, app.clone())); // gone
            v.push(entry(12, id(12, "/s"), 2, other_app.clone())); // other instance
        });
        let alive = move |pid: u32| match pid {
            10 => Some(id(10, "/s")),
            12 => Some(id(12, "/s")),
            2 => Some(id(2, "/app")),
            _ => None,
        };
        let killed = Mutex::new(Vec::new());
        let r = reg.sweep_with(&alive, &|pid, _| killed.lock().unwrap().push(pid));
        assert_eq!(*killed.lock().unwrap(), [10]);
        assert_eq!(r.killed, [("llama-server".to_string(), 10)]);
        assert_eq!((r.forgotten, r.kept), (1, 1));
        let left = reg.read();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].pid, 12);
        // Unreadable file: treated as empty, then replaced.
        std::fs::write(reg.path(), b"{not json").unwrap();
        assert_eq!(reg.sweep(), SweepReport::default());
        reg.add("x", std::process::id());
        reg.remove(std::process::id());
        assert!(!reg.path().exists(), "an empty registry leaves no file");
    }

    #[cfg(unix)]
    #[test]
    fn identity_of_real_processes() {
        let me = identity(std::process::id()).unwrap();
        assert!(me.exe.is_absolute());
        assert_eq!(identity(std::process::id()), Some(me));
        let mut c = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let i = identity(c.id()).unwrap();
        assert!(i.exe.ends_with("sleep"), "{}", i.exe.display());
        c.kill().unwrap();
        c.wait().unwrap();
        assert_eq!(identity(c.id()), None, "reaped: gone");
        assert_eq!(identity(0), None);
    }

    fn wait_dead(pid: u32, secs: u64) -> bool {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < deadline {
            if identity(pid).is_none() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// A leftover of a dead instance (`sleep` standing in for a server) is
    /// killed by the startup sweep; a live process that only shares the pid
    /// file entry's path but not its start time is not.
    #[cfg(unix)]
    #[test]
    fn sweep_kills_a_real_orphan_and_spares_a_recycled_pid() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ChildRegistry::in_data_dir(dir.path());
        // The orphan is reparented when its parent dies, so the child here
        // is spawned by a process that is gone by the sweep. A `sh` starts
        // it in the background and exits.
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", "/bin/sleep 30 >/dev/null 2>&1 & echo $!"])
            .output()
            .unwrap();
        let orphan: u32 = String::from_utf8(out.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut survivor = std::process::Command::new("/bin/sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let dead_parent = id(1, "/no/such/app");
        // `$!` is known before the forked shell has exec'd `sleep`. (Rust's
        // `spawn` returns after the exec, so the engine never sees this.)
        let deadline = Instant::now() + Duration::from_secs(5);
        let orphan_id = loop {
            let i = identity(orphan).unwrap();
            if i.exe.ends_with("sleep") || Instant::now() > deadline {
                break i;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut recycled = identity(survivor.id()).unwrap();
        recycled.start += 1; // what a recycled pid looks like
        reg.update(|v| {
            v.push(entry(orphan, orphan_id, 999_999, dead_parent.clone()));
            v.push(entry(survivor.id(), recycled, 999_999, dead_parent));
        });
        let r = reg.sweep();
        assert_eq!(r.killed.len(), 1);
        assert_eq!(r.forgotten, 1);
        assert!(wait_dead(orphan, 5), "the orphan was killed");
        assert!(
            survivor.try_wait().unwrap().is_none(),
            "the recycled pid lives"
        );
        survivor.kill().unwrap();
        survivor.wait().unwrap();
        assert!(!reg.path().exists());
    }

    /// The watchdog kills its child when the app's end of the pipe closes,
    /// which is what the kernel does when the app dies, however it dies.
    #[cfg(unix)]
    #[tokio::test]
    async fn watchdog_kills_the_child_when_the_parent_end_closes() {
        let mut server = tokio::process::Command::new("/bin/sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = server.id().unwrap();
        let mut dog = spawn_watchdog(pid).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(server.try_wait().unwrap().is_none());
        // The app's end of the pipe closes.
        drop(dog.stdin.take());
        let status = tokio::time::timeout(Duration::from_secs(5), server.wait())
            .await
            .expect("the watchdog killed the server")
            .unwrap();
        assert!(!status.success());
        let dog_status = tokio::time::timeout(Duration::from_secs(5), dog.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(dog_status.success());
    }

    /// Dropping the guard (the engine stopped the server itself) ends the
    /// watchdog without touching anything, and forgets the pid.
    #[cfg(unix)]
    #[tokio::test]
    async fn guard_drop_ends_the_watchdog_and_forgets_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let reg = Arc::new(ChildRegistry::in_data_dir(dir.path()));
        let mut server = tokio::process::Command::new("/bin/sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = server.id().unwrap();
        let guard = reg.track("zonos3-server", pid, true).await;
        assert_eq!(reg.read().len(), 1);
        assert_eq!(reg.read()[0].kind, "zonos3-server");
        let dog = guard._watchdog.as_ref().and_then(|c| c.id()).unwrap();
        drop(guard);
        let dog_gone = tokio::task::spawn_blocking(move || wait_dead(dog, 5))
            .await
            .unwrap();
        assert!(dog_gone, "the watchdog is killed with its guard");
        // Killed with SIGKILL, the watchdog never reached its kill line.
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(
            server.try_wait().unwrap().is_none(),
            "the server is untouched"
        );
        server.kill().await.unwrap();
        // The pidfile update runs on a blocking thread.
        for _ in 0..50 {
            if reg.read().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(reg.read().is_empty());
    }

    /// The pids in a job, for the Windows tests.
    #[cfg(windows)]
    fn job_pids(job: &Job) -> Vec<u32> {
        use windows_sys::Win32::System::JobObjects::{
            JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList, QueryInformationJobObject,
        };
        // Header (two u32) then up to 62 pointer-sized ids: 64 u64 slots.
        let mut buf = vec![0u64; 64];
        let ok = unsafe {
            QueryInformationJobObject(
                job.handle,
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        let list = unsafe { &*(buf.as_ptr() as *const JOBOBJECT_BASIC_PROCESS_ID_LIST) };
        let n = list.NumberOfProcessIdsInList as usize;
        let ids = unsafe { std::slice::from_raw_parts(list.ProcessIdList.as_ptr(), n) };
        ids.iter().map(|&id| id as u32).collect()
    }

    /// `cmd /c ping`: a child that starts a grandchild, as uv, yt-dlp and
    /// the venv launcher do.
    #[cfg(windows)]
    fn parent_and_child() -> tokio::process::Command {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.args(["/d", "/c", "ping", "-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true);
        no_window(&mut c);
        c
    }

    #[cfg(windows)]
    async fn wait_for_two(job: &Job) -> Vec<u32> {
        for _ in 0..100 {
            let pids = job_pids(job);
            if pids.len() >= 2 {
                return pids;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the grandchild never joined the job: {:?}", job_pids(job));
    }

    #[cfg(windows)]
    #[test]
    fn identity_of_real_processes_windows() {
        let me = identity(std::process::id()).unwrap();
        assert!(me.exe.is_absolute());
        assert_eq!(identity(std::process::id()), Some(me));
        let mut c = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let i = identity(c.id()).unwrap();
        let name = i.exe.file_name().unwrap().to_string_lossy().to_lowercase();
        assert_eq!(name, "ping.exe", "{}", i.exe.display());
        assert_eq!(identity(c.id()), Some(i), "stable");
        c.kill().unwrap();
        c.wait().unwrap();
        // Our handle keeps the exited process's object: still not alive.
        assert_eq!(identity(c.id()), None, "exited: gone");
        assert_eq!(identity(0), None);
    }

    /// Closing the job's handle, which the kernel does when the app dies
    /// however it dies, kills the child and the grandchild it started.
    #[cfg(windows)]
    #[tokio::test]
    async fn job_kills_the_whole_tree_when_its_handle_closes() {
        let mut parent = parent_and_child().spawn().unwrap();
        let job = spawn_watchdog(parent.id().unwrap()).unwrap();
        let pids = wait_for_two(&job).await;
        assert!(parent.try_wait().unwrap().is_none());
        drop(job);
        // A job closed with KILL_ON_JOB_CLOSE ends its processes with exit
        // code 0: only that it ended is checked.
        tokio::time::timeout(Duration::from_secs(5), parent.wait())
            .await
            .expect("the job killed the child")
            .unwrap();
        for pid in pids {
            let gone = tokio::task::spawn_blocking(move || wait_dead(pid, 5))
                .await
                .unwrap();
            assert!(gone, "pid {pid} of the tree survived");
        }
    }

    /// The helper process of the next test (run only with its variable): a
    /// stand-in for the app that puts a child in a job and crashes.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn job_helper_app_that_crashes() {
        if std::env::var_os("CS_JOB_HELPER").is_none() {
            return;
        }
        let child = std::process::Command::new("ping")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let job = spawn_watchdog(child.id()).unwrap();
        println!("CHILD={}", child.id());
        use std::io::Write;
        std::io::stdout().flush().unwrap();
        std::mem::forget(job);
        // No unwinding, no destructor: what a crash does.
        std::process::abort();
    }

    /// The app dying without running any code (an abort) still kills the
    /// child: the kernel closes the job handle with the process.
    #[cfg(windows)]
    #[test]
    fn the_child_dies_when_the_app_crashes() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "children::tests::job_helper_app_that_crashes",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("CS_JOB_HELPER", "1")
            .output()
            .unwrap();
        assert!(!out.status.success(), "the helper aborted");
        let text = String::from_utf8_lossy(&out.stdout);
        let pid: u32 = text
            .lines()
            // The harness prints the test's name on the same line.
            .find_map(|l| l.split("CHILD=").nth(1))
            .unwrap_or_else(|| panic!("no child pid in {text}"))
            .trim()
            .parse()
            .unwrap();
        assert!(
            wait_dead(pid, 5),
            "the child {pid} outlived the crashed app"
        );
    }

    /// `Tree::kill` reaches the grandchild, which `Child::kill` does not.
    #[cfg(windows)]
    #[tokio::test]
    async fn tree_kill_reaches_grandchildren() {
        let mut parent = parent_and_child().spawn().unwrap();
        let tree = Tree::of(&parent);
        let pids = wait_for_two(tree.job.as_ref().unwrap()).await;
        tree.kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), parent.wait()).await;
        for pid in pids {
            let gone = tokio::task::spawn_blocking(move || wait_dead(pid, 5))
                .await
                .unwrap();
            assert!(gone, "pid {pid} survived");
        }
    }

    /// Windows: a tracked child is in its own job; dropping the guard (the
    /// engine stopped it) forgets the pid and kills what is left.
    #[cfg(windows)]
    #[tokio::test]
    async fn guard_holds_a_job_and_forgets_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let reg = Arc::new(ChildRegistry::in_data_dir(dir.path()));
        let mut server = parent_and_child().spawn().unwrap();
        let pid = server.id().unwrap();
        // Without asking for a watchdog: on Windows every tracked child
        // gets its job.
        let guard = reg.track("omnivoice-sidecar", pid, false).await;
        assert_eq!(reg.read().len(), 1);
        assert_eq!(reg.read()[0].kind, "omnivoice-sidecar");
        let pids = wait_for_two(guard._watchdog.as_ref().unwrap()).await;
        drop(guard);
        tokio::time::timeout(Duration::from_secs(5), server.wait())
            .await
            .expect("closing the job ended the child")
            .unwrap();
        for p in pids {
            let gone = tokio::task::spawn_blocking(move || wait_dead(p, 5))
                .await
                .unwrap();
            assert!(gone);
        }
        for _ in 0..50 {
            if reg.read().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(reg.read().is_empty());
    }

    /// The startup sweep kills a leftover whose identity matches and spares
    /// a live process whose recorded start time differs (a recycled pid).
    #[cfg(windows)]
    #[test]
    fn sweep_kills_a_real_orphan_and_spares_a_recycled_pid_windows() {
        let dir = tempfile::tempdir().unwrap();
        let reg = ChildRegistry::in_data_dir(dir.path());
        let ping = || {
            std::process::Command::new("ping")
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut orphan = ping();
        let mut survivor = ping();
        let dead_parent = id(1, r"C:\no\such\app.exe");
        let orphan_id = identity(orphan.id()).unwrap();
        let mut recycled = identity(survivor.id()).unwrap();
        recycled.start += 1;
        reg.update(|v| {
            v.push(entry(orphan.id(), orphan_id, 999_999, dead_parent.clone()));
            v.push(entry(survivor.id(), recycled, 999_999, dead_parent));
        });
        let r = reg.sweep();
        assert_eq!(r.killed.len(), 1);
        assert_eq!(r.forgotten, 1);
        assert!(orphan.wait().is_ok_and(|s| !s.success()), "killed");
        assert!(
            survivor.try_wait().unwrap().is_none(),
            "the recycled pid lives"
        );
        survivor.kill().unwrap();
        survivor.wait().unwrap();
        assert!(!reg.path().exists());
    }
}
