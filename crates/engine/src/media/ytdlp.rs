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

//! Finding (or installing) yt-dlp and running it: argument vectors only,
//! never a shell; the child and anything it spawns are killed on
//! cancellation, on a stall and on drop.

use crate::error::{EngineError, Result};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

/// The release downloaded when no usable yt-dlp is installed.
pub const YT_DLP_DOWNLOAD_VERSION: &str = "2026.08.19";
pub(crate) const YT_DLP_RELEASES: &str = "https://github.com/yt-dlp/yt-dlp/releases/download";
/// The checksum file published with every release.
const SUMS_FILE: &str = "SHA2-256SUMS";
/// Older releases no longer work with YouTube (2025.11.12 is the first that
/// solves YouTube's JavaScript challenges with an external runtime).
pub const YT_DLP_MIN_VERSION: (u32, u32, u32) = (2025, 11, 12);

/// Standalone release asset for an OS and architecture
/// (`std::env::consts` names).
pub(crate) fn release_asset(os: &str, arch: &str) -> Option<&'static str> {
    Some(match (os, arch) {
        // Universal binary (arm64 and x86_64), macOS 10.15+.
        ("macos", "aarch64" | "x86_64") => "yt-dlp_macos",
        ("linux", "x86_64") => "yt-dlp_linux",
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        ("windows", "x86_64") => "yt-dlp.exe",
        ("windows", "aarch64") => "yt-dlp_arm64.exe",
        ("windows", "x86") => "yt-dlp_x86.exe",
        _ => return None,
    })
}

pub(crate) fn release_url(base: &str, version: &str, file: &str) -> String {
    format!("{}/{version}/{file}", base.trim_end_matches('/'))
}

/// The SHA-256 of `asset` in a `SHA2-256SUMS` file (`<hex>  <name>` lines,
/// `*<name>` in binary mode). Lowercase hex, or `None` if absent or malformed.
pub(crate) fn sha256_from_sums(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let valid = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        (name == asset && valid && parts.next().is_none()).then(|| hash.to_ascii_lowercase())
    })
}

/// "2026.08.19" (also "2026.08.19.1", nightly "2026.08.19.232815") ->
/// (2026, 8, 19).
pub(crate) fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.trim().split('.').map(|p| p.parse::<u32>().ok());
    let v = (it.next()??, it.next()??, it.next()??);
    (v.0 >= 2000).then_some(v)
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The app's PATH plus the usual install locations: a macOS GUI app gets
/// only /usr/bin:/bin:/usr/sbin:/sbin. Used to find yt-dlp and given to it,
/// so it finds a JavaScript runtime (deno, node) for YouTube's challenges.
pub(crate) fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let home = home_dir();
    if let Some(h) = &home {
        dirs.push(h.join(".local").join("bin"));
        dirs.push(h.join(".deno").join("bin"));
    }
    if cfg!(unix) {
        dirs.push("/opt/homebrew/bin".into());
        dirs.push("/usr/local/bin".into());
        dirs.push("/usr/bin".into());
        dirs.push("/snap/bin".into());
    }
    if cfg!(windows) {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                PathBuf::from(local)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links"),
            );
        }
        if let Some(h) = &home {
            dirs.push(h.join("scoop").join("shims"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| d.is_dir() && seen.insert(d.clone()));
    dirs
}

pub(crate) fn child_path_env() -> Option<OsString> {
    std::env::join_paths(search_dirs()).ok()
}

/// A command for yt-dlp with a clean environment: UTF-8 output, no stray
/// Python settings, the extended PATH. No console window on Windows.
pub(crate) fn command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    for k in ["PYTHONHOME", "PYTHONPATH", "PYTHONSTARTUP", "VIRTUAL_ENV"] {
        cmd.env_remove(k);
    }
    if let Some(path) = child_path_env() {
        cmd.env("PATH", path);
    }
    #[cfg(unix)]
    {
        // Own process group, so a cancel kills what yt-dlp spawns too (the
        // standalone builds run Python in a child of a bootloader process).
        cmd.process_group(0);
    }
    crate::children::no_window(&mut cmd);
    cmd
}

/// Kills the child's whole process group (Unix) or its Job Object
/// (Windows: the standalone yt-dlp.exe is a bootloader running Python as
/// its child, which `Child::kill` would not reach) when dropped; the child
/// itself is killed by `kill_on_drop` on every platform.
struct GroupGuard {
    #[cfg_attr(not(unix), allow(dead_code))]
    pgid: Option<u32>,
    tree: crate::children::Tree,
}

impl GroupGuard {
    fn kill(&self) {
        self.tree.kill();
        #[cfg(unix)]
        if let Some(pgid) = self.pgid
            && let Ok(pgid) = libc::pid_t::try_from(pgid)
            && pgid > 1
        {
            // SAFETY: killpg only sends a signal; the group was created by
            // `process_group(0)` for this child, so its id is the child's pid.
            // ESRCH (group already gone) is fine.
            unsafe {
                libc::killpg(pgid, libc::SIGKILL);
            }
        }
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        self.kill();
    }
}

/// How a run ended when it did not exit by itself.
#[derive(Debug)]
pub(crate) enum RunError {
    Cancelled,
    /// No output and no progress for this long.
    Stalled(Duration),
    Spawn(std::io::Error),
    Wait(std::io::Error),
}

pub(crate) struct RunOutput {
    pub status: ExitStatus,
    /// stdout lines, if asked to keep them.
    pub stdout: Vec<String>,
    /// The last lines of stderr, for error messages.
    pub stderr_tail: String,
}

enum Line {
    Out(String),
    Err(String),
}

const STDERR_TAIL_LINES: usize = 40;

/// Runs `cmd`, handing every stdout and stderr line to `on_line`. `on_line`
/// returns true when the line shows progress; the run is killed when neither
/// progress nor any other output came for `idle` (`progress_only`: only
/// progress lines count). Kills the process group on cancel, stall or drop.
pub(crate) async fn run(
    mut cmd: Command,
    keep_stdout: bool,
    idle: Duration,
    progress_only: bool,
    on_line: &mut (dyn FnMut(&str, bool) -> bool + Send),
    cancel: &CancellationToken,
) -> std::result::Result<RunOutput, RunError> {
    let mut child: Child = cmd.spawn().map_err(RunError::Spawn)?;
    let guard = GroupGuard {
        pgid: child.id(),
        tree: crate::children::Tree::of(&child),
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Line>();
    if let Some(out) = child.stdout.take() {
        tokio::spawn(forward(out, tx.clone(), Line::Out));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(forward(err, tx.clone(), Line::Err));
    }
    drop(tx);

    let mut stdout = Vec::new();
    let mut tail: std::collections::VecDeque<String> = Default::default();
    let mut lines_open = true;
    let deadline = tokio::time::sleep(idle);
    tokio::pin!(deadline);
    let result = loop {
        tokio::select! {
            _ = cancel.cancelled() => break Err(RunError::Cancelled),
            _ = &mut deadline => break Err(RunError::Stalled(idle)),
            line = rx.recv(), if lines_open => match line {
                Some(Line::Out(l)) => {
                    let progressed = on_line(&l, false);
                    if progressed || !progress_only {
                        deadline.as_mut().reset(tokio::time::Instant::now() + idle);
                    }
                    if keep_stdout && !progressed {
                        stdout.push(l);
                    }
                }
                Some(Line::Err(l)) => {
                    let progressed = on_line(&l, true);
                    if progressed || !progress_only {
                        deadline.as_mut().reset(tokio::time::Instant::now() + idle);
                    }
                    if tail.len() == STDERR_TAIL_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(l);
                }
                None => lines_open = false,
            },
            status = child.wait(), if !lines_open => {
                break status.map_err(RunError::Wait).map(|status| RunOutput {
                    status,
                    stdout: std::mem::take(&mut stdout),
                    stderr_tail: tail.iter().cloned().collect::<Vec<_>>().join("\n"),
                });
            }
        }
    };
    if result.is_err() {
        guard.kill();
        let _ = child.kill().await;
    }
    // The guard also reaps leftovers of a finished run (a grandchild that
    // outlived its parent).
    drop(guard);
    result
}

async fn forward<R: AsyncRead + Unpin>(
    r: R,
    tx: tokio::sync::mpsc::UnboundedSender<Line>,
    wrap: fn(String) -> Line,
) {
    // yt-dlp may end progress updates with '\r' only; split on both.
    let mut reader = BufReader::new(r);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buf);
                for part in text.split('\r') {
                    let l = part.trim_end_matches(['\n', '\r']).trim_end();
                    if !l.is_empty() && tx.send(wrap(l.to_string())).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// `yt-dlp --version`, parsed. `None` if it does not run.
pub(crate) async fn version(path: &Path) -> Option<(u32, u32, u32)> {
    let mut cmd = command(path);
    cmd.arg("--version");
    let mut first = None;
    let out = run(
        cmd,
        true,
        Duration::from_secs(30),
        false,
        &mut |_, _| false,
        &CancellationToken::new(),
    )
    .await
    .ok()?;
    if !out.status.success() {
        return None;
    }
    for l in &out.stdout {
        if let Some(v) = parse_version(l) {
            first = Some(v);
            break;
        }
    }
    first
}

pub(crate) fn fmt_version(v: (u32, u32, u32)) -> String {
    format!("{}.{:02}.{:02}", v.0, v.1, v.2)
}

/// Where the downloaded copy lives.
pub(crate) fn bundled_path(root: &Path) -> PathBuf {
    root.join("bin").join(exe("yt-dlp"))
}

/// Places to look, in order: the app's PATH and the usual install locations,
/// then a copy downloaded earlier into `<root>/bin`.
pub(crate) fn candidates(root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = search_dirs()
        .into_iter()
        .map(|d| d.join(exe("yt-dlp")))
        .collect();
    out.push(bundled_path(root));
    out.retain(|p| p.is_file());
    out.dedup();
    out
}

/// Downloads the pinned standalone release into `<root>/bin`, checking it
/// against the release's published SHA-256. `progress(downloaded, total)`.
pub(crate) async fn download(
    root: &Path,
    base: &str,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let asset = release_asset(std::env::consts::OS, std::env::consts::ARCH).ok_or_else(|| {
        EngineError::YtDlpUnavailable(
            "no yt-dlp build exists for this platform; install yt-dlp".into(),
        )
    })?;
    let client = reqwest::Client::new();
    let ctx = "downloading yt-dlp";
    let sums_url = release_url(base, YT_DLP_DOWNLOAD_VERSION, SUMS_FILE);
    let sums = tokio::select! {
        _ = cancel.cancelled() => return Err(EngineError::Cancelled),
        r = async {
            client.get(&sums_url).send().await
                .and_then(|r| r.error_for_status())
                .map_err(|e| EngineError::network(ctx, e))?
                .text().await
                .map_err(|e| EngineError::network(ctx, e))
        } => r?,
    };
    let expected = sha256_from_sums(&sums, asset).ok_or_else(|| {
        EngineError::YtDlpUnavailable(format!("{SUMS_FILE} has no checksum for {asset}"))
    })?;

    let bin_dir = root.join("bin");
    tokio::fs::create_dir_all(&bin_dir)
        .await
        .map_err(|e| EngineError::io(&bin_dir, e))?;
    let dest = bundled_path(root);
    let part = bin_dir.join(format!("{}.part", exe("yt-dlp")));
    let result = async {
        let resp = client
            .get(release_url(base, YT_DLP_DOWNLOAD_VERSION, asset))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| EngineError::network(ctx, e))?;
        let total = resp.content_length();
        let mut file = tokio::fs::File::create(&part)
            .await
            .map_err(|e| EngineError::io(&part, e))?;
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        let mut stream = resp.bytes_stream();
        let mut throttle = crate::progress::Throttle::new(Duration::from_millis(200));
        loop {
            let chunk = tokio::select! {
                _ = cancel.cancelled() => return Err(EngineError::Cancelled),
                c = stream.next() => c,
            };
            let Some(chunk) = chunk else { break };
            let chunk = chunk.map_err(|e| EngineError::network(ctx, e))?;
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .map_err(|e| EngineError::io(&part, e))?;
            done += chunk.len() as u64;
            if throttle.ready() {
                progress(done, total);
            }
        }
        file.flush().await.map_err(|e| EngineError::io(&part, e))?;
        drop(file);
        progress(done, total);
        let actual = hex(&hasher.finalize());
        if actual != expected {
            return Err(EngineError::YtDlpUnavailable(format!(
                "checksum mismatch for {asset} (expected {expected}, got {actual})"
            )));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))
                .await
                .map_err(|e| EngineError::io(&part, e))?;
        }
        tokio::fs::rename(&part, &dest)
            .await
            .map_err(|e| EngineError::io(&dest, e))
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    result?;
    if version(&dest).await.is_none() {
        return Err(EngineError::YtDlpUnavailable(format!(
            "the downloaded yt-dlp at {} does not run",
            dest.display()
        )));
    }
    Ok(dest)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_assets_per_platform() {
        assert_eq!(release_asset("macos", "aarch64"), Some("yt-dlp_macos"));
        assert_eq!(release_asset("macos", "x86_64"), Some("yt-dlp_macos"));
        assert_eq!(release_asset("linux", "x86_64"), Some("yt-dlp_linux"));
        assert_eq!(
            release_asset("linux", "aarch64"),
            Some("yt-dlp_linux_aarch64")
        );
        assert_eq!(release_asset("windows", "x86_64"), Some("yt-dlp.exe"));
        assert_eq!(
            release_asset("windows", "aarch64"),
            Some("yt-dlp_arm64.exe")
        );
        assert_eq!(release_asset("linux", "riscv64"), None);
        assert_eq!(release_asset("freebsd", "x86_64"), None);
        assert!(release_asset(std::env::consts::OS, std::env::consts::ARCH).is_some());
        assert_eq!(
            release_url(YT_DLP_RELEASES, YT_DLP_DOWNLOAD_VERSION, "yt-dlp_macos"),
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.08.19/yt-dlp_macos"
        );
        assert_eq!(release_url("http://h/", "v", "f"), "http://h/v/f");
    }

    #[test]
    fn checksums_file_lookup() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let sums = format!(
            "{a}  yt-dlp\n{b}  yt-dlp_macos\n{a} *yt-dlp_linux\n\
             short  yt-dlp.exe\n{a}  yt-dlp_macos.zip\n\n{}  yt-dlp_x86.exe\n",
            "g".repeat(64)
        );
        assert_eq!(
            sha256_from_sums(&sums, "yt-dlp_macos"),
            Some("b".repeat(64))
        );
        assert_eq!(sha256_from_sums(&sums, "yt-dlp_linux"), Some(a.clone()));
        assert_eq!(sha256_from_sums(&sums, "yt-dlp"), Some(a.clone()));
        assert_eq!(
            sha256_from_sums(&sums, "yt-dlp.exe"),
            None,
            "malformed hash"
        );
        assert_eq!(sha256_from_sums(&sums, "yt-dlp_x86.exe"), None, "not hex");
        assert_eq!(sha256_from_sums(&sums, "yt-dlp_linux_aarch64"), None);
        assert_eq!(sha256_from_sums("", "yt-dlp_macos"), None);
        assert_eq!(
            hex(&Sha256::digest(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn versions() {
        assert_eq!(parse_version("2026.08.19\n"), Some((2026, 8, 19)));
        assert_eq!(parse_version("2026.08.19.1"), Some((2026, 8, 19)));
        assert_eq!(parse_version("2025.10.22.232815"), Some((2025, 10, 22)));
        assert_eq!(parse_version("yt-dlp 2026.08.19"), None);
        assert_eq!(parse_version("1.2.3"), None);
        assert_eq!(parse_version(""), None);
        assert!(parse_version(YT_DLP_DOWNLOAD_VERSION).unwrap() >= YT_DLP_MIN_VERSION);
        assert_eq!(fmt_version((2026, 8, 9)), "2026.08.09");
    }
}
