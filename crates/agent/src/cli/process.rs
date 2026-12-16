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

//! Running a CLI: one process per turn, in its own process group (on
//! Windows its own Job Object, see [`super::job`]), recorded
//! in the app's child registry (with a watchdog) so it dies with the app,
//! its stdout read line by line as it streams, stderr kept (bounded) for the
//! error messages, cancellable at any point and bounded in time.
//!
//! One process per turn rather than a long-lived one: measured on the
//! target machine (M2 Pro, 2026-11-20), spawn to first API request is about
//! 0.35 to 0.45 s for both CLIs, against 1.5 to 2 s for the model's first
//! words; a persistent process would save that fraction at the cost of a
//! stateful protocol, and both CLIs resume a session from disk anyway.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio_util::sync::CancellationToken;

use crate::provider::ProviderError;
use cs_engine::children::ChildRegistry;

/// A command to run. `env` is the whole environment (nothing is
/// inherited), see `command::environment`.
#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    pub cwd: PathBuf,
    /// Written to stdin, which is then closed (the prompt, never on the
    /// command line).
    pub stdin: Option<String>,
}

/// Longest stdout line kept; a longer one is a protocol error.
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
/// stderr kept for messages (the end of it).
const MAX_STDERR_BYTES: usize = 64 * 1024;
/// After SIGTERM, how long before SIGKILL.
#[cfg(unix)]
const KILL_GRACE: Duration = Duration::from_millis(1500);

/// What a line decides.
pub enum Verdict {
    Continue,
    /// Stop the process now and fail with this error.
    Abort(ProviderError),
}

/// How a streamed run ended (the process exited by itself).
#[derive(Debug, Clone, PartialEq)]
pub struct Exit {
    /// `None` when killed by a signal.
    pub code: Option<i32>,
    /// The end of stderr, for error messages. May hold paths; never logged
    /// in full.
    pub stderr: String,
}

/// A started child and, on Windows, the job holding it and everything it
/// starts. Dropped together: the child is killed (`kill_on_drop`) and the
/// job's handle closes, which kills what is left in it.
struct Running {
    child: tokio::process::Child,
    #[cfg(windows)]
    job: Option<super::job::Job>,
}

/// What to really start for `s` and the environment to give it: on Windows
/// a `.cmd` shim is replaced by its target ([`super::launch`]), whose
/// interpreter's folder joins the child's PATH. Shared by the piped runs
/// here and by the pseudo-terminal ones ([`super::pty`]).
pub(super) fn launch_of(
    s: &Spawn,
) -> Result<(super::launch::Launch, Vec<(OsString, OsString)>), super::launch::LaunchError> {
    let mut env = s.env.clone();
    let path_dirs: Vec<PathBuf> = super::platform::env_get(&env, "PATH")
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain(
            std::env::var_os("PATH")
                .iter()
                .flat_map(std::env::split_paths),
        )
        .chain(super::platform::registry_path())
        .collect();
    let launch = super::launch::resolve(&s.program, &path_dirs)?;
    if let Some(dir) = &launch.interpreter_dir {
        // The interpreter's folder joins the child's PATH (last: the
        // program's own folder still comes first).
        let mut dirs: Vec<PathBuf> = super::platform::env_get(&env, "PATH")
            .map(|p| std::env::split_paths(p).collect())
            .unwrap_or_default();
        if !dirs.contains(dir) {
            dirs.push(dir.clone());
            if let Ok(joined) = std::env::join_paths(dirs) {
                env.retain(|(k, _)| !super::platform::same_key(k, "PATH"));
                env.push(("PATH".into(), joined));
            }
        }
    }
    Ok((launch, env))
}

/// Starts `s`. Unix: in a new process group (killed as a whole). Windows: a
/// `.cmd` shim is run through its target ([`super::launch`]), the child
/// starts suspended, goes into a Job Object, then runs; no console window.
fn start(s: &Spawn) -> Result<Running, ProviderError> {
    let (launch, env) = launch_of(s).map_err(|e| ProviderError::Local(e.to_string()))?;
    let mut c = tokio::process::Command::new(&launch.program);
    c.args(&launch.prefix)
        .args(&s.args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(&s.cwd)
        .stdin(if s.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    c.process_group(0);
    #[cfg(windows)]
    c.creation_flags(super::job::CREATION_FLAGS);
    let child = c.spawn().map_err(|e| spawn_error(&s.program, e))?;
    #[cfg(windows)]
    {
        match adopt(&child) {
            Ok(job) => Ok(Running { child, job }),
            Err(e) => {
                // Still suspended: nothing of it ran.
                let mut child = child;
                let _ = child.start_kill();
                Err(ProviderError::Local(format!(
                    "Could not start {}: {e}",
                    s.program.display()
                )))
            }
        }
    }
    #[cfg(not(windows))]
    Ok(Running { child })
}

/// A job for the suspended `child`, which is then resumed (see
/// [`super::job::adopt`]). `Err` when it could not be resumed at all.
#[cfg(windows)]
fn adopt(child: &tokio::process::Child) -> std::io::Result<Option<super::job::Job>> {
    use windows::Win32::Foundation::HANDLE;
    match (child.id(), child.raw_handle()) {
        (Some(pid), Some(raw)) => super::job::adopt(HANDLE(raw), pid),
        _ => Err(std::io::Error::other("the new process has no handle")),
    }
}

impl Running {
    /// Unix: SIGTERM to the whole group, SIGKILL after a grace period if
    /// the leader is still there. Windows: the whole job at once (Windows
    /// has no polite signal for a console program without a console).
    async fn kill_tree(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.child.id() {
            signal_group(pid, libc::SIGTERM);
            if tokio::time::timeout(KILL_GRACE, self.child.wait())
                .await
                .is_ok()
            {
                // The leader is gone; make sure nothing of the group lingers.
                signal_group(pid, libc::SIGKILL);
                return;
            }
            signal_group(pid, libc::SIGKILL);
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.terminate();
        }
        let _ = self.child.kill().await;
    }

    /// A normal end: on Windows, processes the program left running are
    /// let go when `keep` (an installer's), else killed with the job.
    fn finish(self, keep: bool) {
        #[cfg(windows)]
        if keep && let Some(job) = &self.job {
            job.release_survivors();
        }
        let _ = keep;
    }
}

/// Sends `sig` to the process group `pgid` (the child is its leader).
#[cfg(unix)]
fn signal_group(pgid: u32, sig: libc::c_int) {
    if let Ok(p) = libc::pid_t::try_from(pgid)
        && p > 1
    {
        // SAFETY: kill(2) has no memory effects; a negative pid names the
        // process group the child leads (spawned with process_group(0)).
        unsafe { libc::kill(-p, sig) };
    }
}

async fn read_tail(mut r: impl tokio::io::AsyncRead + Unpin) -> String {
    let mut buf = Vec::new();
    // On the heap: an array held across `.await` is laid out in the future,
    // and every future that awaits this one grows by as much (see
    // `output`).
    let mut chunk = vec![0u8; 8192];
    loop {
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_STDERR_BYTES * 2 {
                    buf.drain(..buf.len() - MAX_STDERR_BYTES);
                }
            }
        }
    }
    if buf.len() > MAX_STDERR_BYTES {
        buf.drain(..buf.len() - MAX_STDERR_BYTES);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn spawn_error(program: &std::path::Path, e: std::io::Error) -> ProviderError {
    if e.kind() == std::io::ErrorKind::NotFound {
        ProviderError::CliNotFound {
            program: program.display().to_string(),
        }
    } else {
        ProviderError::Local(format!("Could not start {}: {e}", program.display()))
    }
}

/// Runs a short command to completion (version, login status, model list):
/// exit code, stdout (at most `max_stdout` bytes) and stderr.
pub async fn output(
    s: &Spawn,
    timeout: Duration,
    max_stdout: usize,
) -> Result<(Option<i32>, String, String), ProviderError> {
    let mut run = start(s)?;
    let child = &mut run.child;
    if let (Some(text), Some(mut stdin)) = (s.stdin.as_ref(), child.stdin.take()) {
        let _ = stdin.write_all(text.as_bytes()).await;
    }
    let mut out = child.stdout.take();
    let err = child.stderr.take();
    let work = async {
        let mut buf = Vec::new();
        if let Some(o) = out.as_mut() {
            // On the heap, not `[u8; 16384]`: an array held across `.await`
            // lives in the future, which then grew every caller (discovery,
            // status, the CLI turn, the hands-free turn) by 16 KiB; debug
            // builds copy such futures in several frames and a tokio worker
            // overflowed its stack (2026-11-25).
            let mut chunk = vec![0u8; 16384];
            loop {
                match o.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if buf.len() + n > max_stdout {
                            return Err(ProviderError::Protocol(format!(
                                "{} wrote more than {max_stdout} bytes",
                                s.program.display()
                            )));
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                }
            }
        }
        let e = match err {
            Some(e) => read_tail(e).await,
            None => String::new(),
        };
        let status = child
            .wait()
            .await
            .map_err(|e| ProviderError::Local(e.to_string()))?;
        Ok((status.code(), String::from_utf8_lossy(&buf).into_owned(), e))
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(r) => r,
        Err(_) => Err(ProviderError::Timeout(format!(
            "{} did not answer within {} s",
            s.program.display(),
            timeout.as_secs()
        ))),
    }
    // `run` is dropped here if it timed out: kill_on_drop (and on Windows
    // the job, with whatever the program started).
}

/// How [`stream_with`] treats stderr and what the program leaves running.
#[derive(Debug, Clone, Copy, Default)]
pub struct StreamOptions {
    /// stderr lines go to `on_line` too, as they arrive (installers write
    /// their progress there). Without it, stderr is only kept for
    /// [`Exit::stderr`].
    pub merge_stderr: bool,
    /// On a normal end, processes the program started and left running are
    /// let go (Windows; on Unix they always are). An installer may start
    /// something meant to stay; a CLI turn must not.
    pub keep_survivors: bool,
}

/// Runs a streaming command: each stdout line goes to `on_line` as it
/// arrives. Ends when the process exits (stdout closed), when `on_line`
/// aborts, on `cancel` (the group is killed: `Cancelled`), or after
/// `timeout` (`Timeout`). `registry`: the app's child registry, so the
/// process cannot outlive the app (watchdog + pidfile).
pub async fn stream(
    s: &Spawn,
    registry: Option<&Arc<ChildRegistry>>,
    label: &'static str,
    on_line: impl FnMut(&str) -> Verdict + Send,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<Exit, ProviderError> {
    stream_with(
        s,
        registry,
        label,
        on_line,
        cancel,
        timeout,
        StreamOptions::default(),
    )
    .await
}

/// [`stream`] with [`StreamOptions`].
pub async fn stream_with(
    s: &Spawn,
    registry: Option<&Arc<ChildRegistry>>,
    label: &'static str,
    mut on_line: impl FnMut(&str) -> Verdict + Send,
    cancel: &CancellationToken,
    timeout: Duration,
    opts: StreamOptions,
) -> Result<Exit, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let mut run = start(s)?;
    crate::timing::mark(|t| t.request(std::time::Instant::now()));
    let _guard = match (registry, run.child.id()) {
        (Some(r), Some(pid)) => Some(r.track(label, pid, true).await),
        _ => None,
    };
    if let Some(mut stdin) = run.child.stdin.take() {
        let text = s.stdin.clone().unwrap_or_default();
        // Small prompt; the CLI reads stdin to EOF before it starts.
        tokio::spawn(async move {
            let _ = stdin.write_all(text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }
    let (err_tx, mut err_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let stderr_task = run.child.stderr.take().map(|e| {
        if opts.merge_stderr {
            tokio::spawn(async move {
                let mut lines = BufReader::new(e).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let _ = err_tx.send(l);
                }
                String::new()
            })
        } else {
            drop(err_tx);
            tokio::spawn(read_tail(e))
        }
    });
    let Some(stdout) = run.child.stdout.take() else {
        run.kill_tree().await;
        return Err(ProviderError::Local("no output from the CLI".into()));
    };
    let mut reader = BufReader::new(stdout);
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut line = Vec::new();
    let mut give = |text: &str| -> Option<ProviderError> {
        let text = text.trim_end_matches(['\n', '\r']);
        if text.trim().is_empty() {
            return None;
        }
        match on_line(text) {
            Verdict::Abort(e) => Some(e),
            Verdict::Continue => None,
        }
    };
    let outcome: Result<(), ProviderError> = loop {
        line.clear();
        let read = async {
            // Bounded: read_until on a Take would cut a line in two; check
            // the length instead (a line this long is a broken stream).
            reader.read_until(b'\n', &mut line).await
        };
        tokio::select! {
            _ = cancel.cancelled() => break Err(ProviderError::Cancelled),
            _ = &mut deadline => break Err(ProviderError::Timeout(format!(
                "no complete answer within {} s", timeout.as_secs()))),
            Some(l) = err_rx.recv() => {
                if let Some(e) = give(&l) {
                    break Err(e);
                }
            }
            r = read => match r {
                Ok(0) => break Ok(()),
                Ok(_) if line.len() > MAX_LINE_BYTES => {
                    break Err(ProviderError::Protocol("an output line was too long".into()))
                }
                Ok(_) => {
                    if let Some(e) = give(&String::from_utf8_lossy(&line)) {
                        break Err(e);
                    }
                }
                Err(e) => break Err(ProviderError::Interrupted(e.to_string())),
            },
        }
    };
    match outcome {
        Ok(()) => {
            // stdout closed: the process is exiting.
            let status = tokio::select! {
                s = run.child.wait() => s.ok(),
                _ = cancel.cancelled() => { run.kill_tree().await; return Err(ProviderError::Cancelled) }
                _ = tokio::time::sleep(Duration::from_secs(10)) => { run.kill_tree().await; None }
            };
            // Bounded: a process the program left running may still hold
            // stderr open.
            let stderr = match stderr_task {
                Some(t) => tokio::time::timeout(Duration::from_secs(5), t)
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default(),
                None => String::new(),
            };
            while let Ok(l) = err_rx.try_recv() {
                if let Some(e) = give(&l) {
                    run.kill_tree().await;
                    return Err(e);
                }
            }
            run.finish(opts.keep_survivors);
            Ok(Exit {
                code: status.and_then(|s| s.code()),
                stderr,
            })
        }
        Err(e) => {
            run.kill_tree().await;
            if let Some(t) = stderr_task {
                t.abort();
            }
            Err(e)
        }
    }
}

/// Runs a program the user answers while it runs (a vendor's sign-in): the
/// same start as a turn (own process group or Job Object, the whole
/// environment given, recorded in the child registry with a watchdog), its
/// stdin kept open. Both outputs go to `on_output` in the chunks they
/// arrive in, not line by line: a prompt has no newline. Each string
/// received on `input` is written to stdin followed by a newline. Ends
/// when the process exits (its exit code), on `cancel` (`Cancelled`) or
/// after `timeout` (`Timeout`); the whole group is killed in the last two
/// cases, which also closes its stdin. Nothing read or written is logged.
pub async fn interact(
    s: &Spawn,
    registry: Option<&Arc<ChildRegistry>>,
    label: &'static str,
    mut on_output: impl FnMut(&[u8]) + Send,
    mut input: tokio::sync::mpsc::UnboundedReceiver<String>,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<Option<i32>, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let mut spec = s.clone();
    spec.stdin = Some(String::new());
    let mut run = start(&spec)?;
    let _guard = match (registry, run.child.id()) {
        (Some(r), Some(pid)) => Some(r.track(label, pid, true).await),
        _ => None,
    };
    let (Some(mut stdin), Some(mut stdout)) = (run.child.stdin.take(), run.child.stdout.take())
    else {
        run.kill_tree().await;
        return Err(ProviderError::Local("no pipes to the CLI".into()));
    };
    let (err_tx, mut err_rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let stderr_task = run.child.stderr.take().map(|mut e| {
        tokio::spawn(async move {
            let mut chunk = vec![0u8; 4096];
            while let Ok(n) = e.read(&mut chunk).await {
                if n == 0 || err_tx.send(chunk[..n].to_vec()).is_err() {
                    break;
                }
            }
        })
    });
    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    // On the heap: an array held across `.await` grows the future (see
    // `output`).
    let mut chunk = vec![0u8; 4096];
    let outcome: Result<(), ProviderError> = loop {
        tokio::select! {
            _ = cancel.cancelled() => break Err(ProviderError::Cancelled),
            _ = &mut deadline => break Err(ProviderError::Timeout(format!(
                "not finished within {} s", timeout.as_secs()))),
            Some(line) = input.recv() => {
                let mut bytes = line.into_bytes();
                bytes.push(b'\n');
                if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
                    break Err(ProviderError::Interrupted(
                        "the program closed its input".into(),
                    ));
                }
            }
            Some(bytes) = err_rx.recv() => on_output(&bytes),
            r = stdout.read(&mut chunk) => match r {
                Ok(0) => break Ok(()),
                Ok(n) => on_output(&chunk[..n]),
                Err(e) => break Err(ProviderError::Interrupted(e.to_string())),
            },
        }
    };
    match outcome {
        Ok(()) => {
            // stdout closed: the process is exiting.
            let status = tokio::select! {
                s = run.child.wait() => s.ok(),
                _ = cancel.cancelled() => { run.kill_tree().await; return Err(ProviderError::Cancelled) }
                _ = tokio::time::sleep(Duration::from_secs(10)) => { run.kill_tree().await; None }
            };
            if let Some(t) = stderr_task {
                let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
            }
            while let Ok(bytes) = err_rx.try_recv() {
                on_output(&bytes);
            }
            run.finish(false);
            Ok(status.and_then(|s| s.code()))
        }
        Err(e) => {
            run.kill_tree().await;
            if let Some(t) = stderr_task {
                t.abort();
            }
            Err(e)
        }
    }
}

/// A CLI process kept open and fed line by line (the interpreter's
/// Claude Code with `--input-format stream-json`): the same start as a turn
/// (its own process group or Job Object, the whole environment given,
/// recorded in the child registry with a watchdog), its stdin kept open.
/// Dropped or closed, the whole group is killed.
pub struct Session {
    run: Running,
    stdin: tokio::process::ChildStdin,
    out: BufReader<tokio::process::ChildStdout>,
    stderr: Option<tokio::task::JoinHandle<String>>,
    _guard: Option<cs_engine::children::Guard>,
}

impl Session {
    /// Starts `s` (its `stdin` is ignored: the pipe stays open).
    pub async fn open(
        s: &Spawn,
        registry: Option<&Arc<ChildRegistry>>,
        label: &'static str,
    ) -> Result<Self, ProviderError> {
        let mut spec = s.clone();
        spec.stdin = Some(String::new());
        let mut run = start(&spec)?;
        let guard = match (registry, run.child.id()) {
            (Some(r), Some(pid)) => Some(r.track(label, pid, true).await),
            _ => None,
        };
        let (Some(stdin), Some(stdout)) = (run.child.stdin.take(), run.child.stdout.take()) else {
            run.kill_tree().await;
            return Err(ProviderError::Local("no pipes to the CLI".into()));
        };
        let stderr = run.child.stderr.take().map(|e| tokio::spawn(read_tail(e)));
        Ok(Self {
            run,
            stdin,
            out: BufReader::new(stdout),
            stderr,
            _guard: guard,
        })
    }

    /// Writes one line (a newline is added).
    pub async fn send(&mut self, line: &str) -> Result<(), ProviderError> {
        let mut bytes = line.as_bytes().to_vec();
        bytes.push(b'\n');
        self.stdin
            .write_all(&bytes)
            .await
            .map_err(|e| ProviderError::Interrupted(e.to_string()))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| ProviderError::Interrupted(e.to_string()))
    }

    /// The next non-empty stdout line; `None` once the process closed it.
    pub async fn line(&mut self) -> Result<Option<String>, ProviderError> {
        let mut line = Vec::new();
        loop {
            line.clear();
            match self.out.read_until(b'\n', &mut line).await {
                Ok(0) => return Ok(None),
                Ok(_) if line.len() > MAX_LINE_BYTES => {
                    return Err(ProviderError::Protocol(
                        "an output line was too long".into(),
                    ));
                }
                Ok(_) => {
                    let t = String::from_utf8_lossy(&line);
                    let t = t.trim_end_matches(['\n', '\r']);
                    if !t.trim().is_empty() {
                        return Ok(Some(t.to_string()));
                    }
                }
                Err(e) => return Err(ProviderError::Interrupted(e.to_string())),
            }
        }
    }

    /// Ends it politely: stdin is closed and the program gets `grace` to
    /// end by itself (one that saves its state while it ends), then the
    /// whole group is killed anyway. Its exit code, when it ended by
    /// itself, and the end of stderr.
    pub async fn finish(mut self, grace: Duration) -> (Option<i32>, String) {
        let _ = self.stdin.shutdown().await;
        drop(self.stdin);
        let out = &mut self.out;
        let child = &mut self.run.child;
        let ended = tokio::time::timeout(grace, async {
            // Read to the end: a program blocked on a full pipe would
            // never exit.
            let mut sink = Vec::new();
            let _ = out.read_to_end(&mut sink).await;
            child.wait().await.ok()
        })
        .await
        .ok()
        .flatten();
        self.run.kill_tree().await;
        let stderr = match self.stderr.take() {
            Some(t) => tokio::time::timeout(Duration::from_secs(2), t)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default(),
            None => String::new(),
        };
        (ended.and_then(|s| s.code()), stderr)
    }

    /// Ends it: the whole group killed; the end of stderr returned.
    pub async fn close(mut self) -> String {
        self.run.kill_tree().await;
        match self.stderr.take() {
            Some(t) => tokio::time::timeout(Duration::from_secs(2), t)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default(),
            None => String::new(),
        }
    }
}
