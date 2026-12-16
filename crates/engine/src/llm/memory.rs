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

//! Does the local language model fit in memory right now?
//!
//! Loading Gemma (8 to 9.5 GB) on a 16 GB machine already under pressure
//! made everything fail without a clear reason. Before a load, the engine
//! compares the model's footprint (`LlmModel::approx_memory_bytes`, measured
//! on the trial machine) with what the system could give it, counting what
//! the engine itself frees first (OmniVoice, or another language model).
//!
//! The reading, per platform:
//! - macOS: `host_statistics64(HOST_VM_INFO64)`: free + inactive +
//!   purgeable pages, times the VM page size. XNU's `free_count` already
//!   includes the speculative pages (`vm_stat` subtracts them to print
//!   "Pages free"), so they are not added twice. Inactive and purgeable
//!   pages can be reclaimed without swapping; the compressor can do more,
//!   which is why the refusal threshold leaves a margin (`judge`).
//! - Linux: `MemAvailable` from `/proc/meminfo`.
//! - Windows: `GlobalMemoryStatusEx().ullAvailPhys`, the free, zeroed and
//!   standby pages: the standby list is the file cache Windows drops on
//!   demand, the counterpart of macOS's inactive pages. The resident size
//!   of a process is its working set (`K32GetProcessMemoryInfo`), which
//!   counts mapped model weights once touched, as `ps` does on macOS.
//! - Elsewhere: no reading, and no reading never refuses.

use serde::Serialize;

/// Needed and available memory of a refused or tight load (`MemoryShortfall`
/// in api.ts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryShortfall {
    /// The local model's id.
    pub model: String,
    /// The model's expected footprint.
    pub needed_bytes: u64,
    /// What the system has available, plus what unloading OmniVoice (or
    /// another language model) frees.
    pub available_bytes: u64,
}

impl MemoryShortfall {
    /// "9.5 GB needed, 6.1 GB available": for English messages.
    pub fn describe(&self) -> String {
        format!(
            "{:.1} GB needed, {:.1} GB available",
            self.needed_bytes as f64 / 1e9,
            self.available_bytes as f64 / 1e9
        )
    }
}

/// The verdict before a load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryFit {
    /// Room to spare, or no reading.
    Fits,
    /// It may fit, by evicting caches and compressing: load, and warn.
    Tight,
    /// Clearly not: refuse.
    DoesNotFit,
}

/// Below this share of the footprint available, the load is refused: what
/// is left would have to come from swap and compression of the user's
/// apps, which is what failed silently.
pub const REFUSE_BELOW: f64 = 0.75;
/// Headroom over the footprint under which a load is only tight: the app
/// itself and the system keep allocating while the model loads.
pub const HEADROOM_BYTES: u64 = 1_500_000_000;

/// The rule; `available` already counts what the engine will free.
pub fn judge(needed: u64, available: Option<u64>) -> MemoryFit {
    let Some(available) = available else {
        return MemoryFit::Fits;
    };
    if (available as f64) < needed as f64 * REFUSE_BELOW {
        MemoryFit::DoesNotFit
    } else if available < needed.saturating_add(HEADROOM_BYTES) {
        MemoryFit::Tight
    } else {
        MemoryFit::Fits
    }
}

/// Reads the system's available memory; `None` when the platform or the
/// call does not say.
pub type MemoryProbe = std::sync::Arc<dyn Fn() -> Option<u64> + Send + Sync>;

/// What the system has available now (see the module doc).
#[cfg(target_os = "macos")]
pub fn available_bytes() -> Option<u64> {
    // Declared here: libc marks its `mach_host_self` deprecated in favour
    // of the `mach2` crate, which this one call does not justify.
    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
        fn mach_port_deallocate(task: libc::mach_port_t, name: libc::mach_port_t) -> i32;
        static mach_task_self_: libc::mach_port_t;
    }
    // SAFETY: vm_statistics64 is plain old data; host_statistics64 writes
    // at most `count` integers into it and reports how many. The host port
    // right it hands out is released after the call.
    unsafe {
        let mut stats: libc::vm_statistics64 = std::mem::zeroed();
        let mut count = libc::HOST_VM_INFO64_COUNT;
        let host = mach_host_self();
        let kr = libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            (&mut stats as *mut libc::vm_statistics64).cast(),
            &mut count,
        );
        mach_port_deallocate(mach_task_self_, host);
        if kr != libc::KERN_SUCCESS {
            return None;
        }
        let page = libc::vm_page_size as u64;
        let pages =
            stats.free_count as u64 + stats.inactive_count as u64 + stats.purgeable_count as u64;
        Some(pages * page)
    }
}

#[cfg(target_os = "linux")]
pub fn available_bytes() -> Option<u64> {
    parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(windows)]
pub fn available_bytes() -> Option<u64> {
    windows_status().map(|s| s.ullAvailPhys)
}

#[cfg(windows)]
fn windows_status() -> Option<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain old data; the call requires `dwLength` set to the
    // structure's size and writes nothing beyond it.
    unsafe {
        let mut s: MEMORYSTATUSEX = std::mem::zeroed();
        s.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut s) != 0).then_some(s)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn available_bytes() -> Option<u64> {
    None
}

/// The machine's physical memory.
#[cfg(target_os = "macos")]
pub fn total_bytes() -> Option<u64> {
    let mut v: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: `hw.memsize` is a 64-bit integer; sysctlbyname writes at most
    // `len` bytes into `v` and the name is a NUL-terminated literal.
    let r = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut v as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    (r == 0 && len == std::mem::size_of::<u64>() && v > 0).then_some(v)
}

#[cfg(target_os = "linux")]
pub fn total_bytes() -> Option<u64> {
    parse_meminfo_key(&std::fs::read_to_string("/proc/meminfo").ok()?, "MemTotal:")
}

#[cfg(windows)]
pub fn total_bytes() -> Option<u64> {
    windows_status().map(|s| s.ullTotalPhys).filter(|t| *t > 0)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn total_bytes() -> Option<u64> {
    None
}

/// `MemAvailable` of a `/proc/meminfo` text, in bytes.
pub fn parse_meminfo(text: &str) -> Option<u64> {
    parse_meminfo_key(text, "MemAvailable:")
}

/// A `kB` line of a `/proc/meminfo` text, in bytes.
pub fn parse_meminfo_key(text: &str, key: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with(key))?;
    let mut parts = line.split_whitespace().skip(1);
    let value: u64 = parts.next()?.parse().ok()?;
    match parts.next() {
        Some("kB") | None => Some(value * 1024),
        _ => None,
    }
}

/// Resident memory of `pid` (what stopping it gives back, roughly).
#[cfg(target_os = "macos")]
pub fn resident_bytes(pid: u32) -> Option<u64> {
    let p = libc::c_int::try_from(pid).ok().filter(|p| *p > 0)?;
    // SAFETY: proc_taskinfo is plain old data; proc_pidinfo writes at most
    // `size` bytes into it and returns how many.
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    let n = unsafe {
        libc::proc_pidinfo(
            p,
            libc::PROC_PIDTASKINFO,
            0,
            (&mut info as *mut libc::proc_taskinfo).cast(),
            size,
        )
    };
    (n == size).then_some(info.pti_resident_size)
}

#[cfg(target_os = "linux")]
pub fn resident_bytes(pid: u32) -> Option<u64> {
    let statm = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    // SAFETY: sysconf has no memory effects.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(pages * u64::try_from(page).ok()?)
}

#[cfg(windows)]
pub fn resident_bytes(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    if pid == 0 {
        return None;
    }
    // SAFETY: no pointers; a null handle is an error.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: plain old data; the call writes at most `size` bytes into it.
    // The handle is ours and closed right after.
    let (ok, counters) = unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = size;
        let ok = K32GetProcessMemoryInfo(h, &mut c, size);
        CloseHandle(h);
        (ok != 0, c)
    };
    ok.then_some(counters.WorkingSetSize as u64)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn resident_bytes(_pid: u32) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    #[test]
    fn judges_fit() {
        let gemma = 9_500_000_000;
        assert_eq!(
            judge(gemma, None),
            MemoryFit::Fits,
            "no reading never refuses"
        );
        assert_eq!(judge(gemma, Some(12 * GB)), MemoryFit::Fits);
        assert_eq!(judge(gemma, Some(gemma + HEADROOM_BYTES)), MemoryFit::Fits);
        assert_eq!(judge(gemma, Some(10 * GB)), MemoryFit::Tight);
        assert_eq!(judge(gemma, Some(8 * GB)), MemoryFit::Tight);
        assert_eq!(judge(gemma, Some(7_200_000_000)), MemoryFit::Tight);
        assert_eq!(judge(gemma, Some(7 * GB)), MemoryFit::DoesNotFit);
        assert_eq!(judge(gemma, Some(0)), MemoryFit::DoesNotFit);
    }

    #[test]
    fn describes_in_gb() {
        let s = MemoryShortfall {
            model: "m".into(),
            needed_bytes: 9_500_000_000,
            available_bytes: 6_140_000_000,
        };
        assert_eq!(s.describe(), "9.5 GB needed, 6.1 GB available");
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"model": "m", "neededBytes": 9_500_000_000u64,
                "availableBytes": 6_140_000_000u64})
        );
    }

    #[test]
    fn parses_meminfo() {
        let text = "MemTotal:       16303428 kB\nMemFree:          512340 kB\nMemAvailable:    8123456 kB\n";
        assert_eq!(parse_meminfo(text), Some(8_123_456 * 1024));
        assert_eq!(parse_meminfo("MemTotal: 1 kB\n"), None);
        assert_eq!(
            parse_meminfo_key(text, "MemTotal:"),
            Some(16_303_428 * 1024)
        );
        assert_eq!(parse_meminfo("MemAvailable: x kB\n"), None);
    }

    #[test]
    fn reads_this_machine() {
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        {
            let a = available_bytes().expect("a reading on this platform");
            assert!(a > 0);
            let t = total_bytes().expect("a total on this platform");
            assert!(t > a && t > 1_000_000_000, "{t}");
            let rss = resident_bytes(std::process::id()).unwrap();
            assert!(rss > 1_000_000, "{rss}");
            assert_eq!(resident_bytes(0), None);
        }
    }
}
