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

//! Windows: a CLI run and everything it starts live in one Job Object, the
//! counterpart of the Unix process group. The child is created suspended,
//! put in the job, then resumed, so nothing it starts can escape the job
//! (a child assigned after it started could already have spawned one).
//! The job is created with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: when the
//! handle closes (the run's end, a cancel, the future dropped, or the app
//! dying, since Windows closes a dead process's handles) every process left
//! in it is killed.

use std::io;
use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    OpenProcess, OpenThread, PROCESS_SET_QUOTA, PROCESS_TERMINATE, ResumeThread,
    THREAD_SUSPEND_RESUME,
};

/// `CREATE_SUSPENDED | CREATE_NO_WINDOW`: started suspended (see the module
/// doc), and no console window pops up for a console program started by a
/// windowed app.
pub const CREATION_FLAGS: u32 = 0x0000_0004 | 0x0800_0000;

/// One job; closing it kills what is left in it.
pub struct Job(HANDLE);

// SAFETY: a job handle is a kernel object handle, usable from any thread.
unsafe impl Send for Job {}
// SAFETY: as above; every call on it is a thread-safe kernel call.
unsafe impl Sync for Job {}

fn win(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
}

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: no security attributes, no name: a fresh anonymous job.
        let h = unsafe { CreateJobObjectW(None, None) }.map_err(win)?;
        let job = Job(h);
        job.set_kill_on_close(true)?;
        Ok(job)
    }

    fn set_kill_on_close(&self, on: bool) -> io::Result<()> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if on {
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: `info` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION of
        // the size passed, alive for the call; the handle is ours.
        unsafe {
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(win)
    }

    /// Kills every process in the job now.
    pub fn terminate(&self) {
        // SAFETY: our handle; exit code 1 like a failed run.
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }

    /// Lets the processes still running when the handle closes go on (an
    /// installer that ended normally may have started something meant to
    /// stay); used only on a normal end.
    pub fn release_survivors(&self) {
        let _ = self.set_kill_on_close(false);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: our handle, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Puts the suspended process `process` (id `pid`) in a new job and
/// resumes it. A job that cannot be made or assigned (a parent job that
/// forbids it) is logged and the process resumed without one: then only the
/// program itself can be stopped. `Err` only when it could not be resumed.
pub fn adopt(process: HANDLE, pid: u32) -> io::Result<Option<Job>> {
    match Job::new() {
        Ok(job) => {
            // SAFETY: `process` is the live child's handle (tokio holds it).
            match unsafe { AssignProcessToJobObject(job.0, process) } {
                Ok(()) => {
                    resume_threads(pid)?;
                    Ok(Some(job))
                }
                Err(e) => {
                    log::warn!(
                        "cli process: not put in a job ({e}); only the program can be stopped"
                    );
                    resume_threads(pid).map(|()| None)
                }
            }
        }
        Err(e) => {
            log::warn!("cli process: no job object ({e}); only the program can be stopped");
            resume_threads(pid).map(|()| None)
        }
    }
}

/// Puts the running process `pid` in a new job: for a child that cannot be
/// created suspended (a pseudo-terminal's, started by the pty library).
/// What it started before this call is not in the job; what it starts
/// afterwards is. The caller holds the child's handle, so the id cannot
/// have been recycled.
pub fn hold(pid: u32) -> io::Result<Job> {
    let job = Job::new()?;
    // SAFETY: plain call; the handle it returns is closed below.
    let process =
        unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) }.map_err(win)?;
    // SAFETY: both handles are valid for the duration of the call.
    let assigned = unsafe { AssignProcessToJobObject(job.0, process) }.map_err(win);
    // SAFETY: opened just above, closed once.
    let _ = unsafe { CloseHandle(process) };
    assigned.map(|()| job)
}

/// Resumes the threads of `pid` (a process created suspended has exactly
/// one, its primary thread; std does not hand out its handle).
fn resume_threads(pid: u32) -> io::Result<()> {
    // SAFETY: a snapshot of every thread; closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }.map_err(win)?;
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut resumed = 0;
    // SAFETY: `entry` is a THREADENTRY32 with its size set, as required.
    let mut ok = unsafe { Thread32First(snap, &mut entry) }.is_ok();
    while ok {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: a thread of our own child; its handle is closed at once.
            if let Ok(t) = unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) } {
                // SAFETY: a valid thread handle opened with SUSPEND_RESUME.
                if unsafe { ResumeThread(t) } != u32::MAX {
                    resumed += 1;
                }
                // SAFETY: opened just above.
                let _ = unsafe { CloseHandle(t) };
            }
        }
        // SAFETY: as for Thread32First.
        ok = unsafe { Thread32Next(snap, &mut entry) }.is_ok();
    }
    // SAFETY: the snapshot handle, closed once.
    let _ = unsafe { CloseHandle(snap) };
    if resumed == 0 {
        return Err(io::Error::other("could not resume the new process"));
    }
    Ok(())
}
