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

//! A program run in a pseudo-terminal, its screen mirrored.
//!
//! A vendor CLI shows its sign-in menu only to a terminal. [`PtySession`]
//! gives it one (ConPTY on Windows, a Unix pty elsewhere, through
//! `portable-pty`), feeds what it writes to a [`Screen`] and sends it the
//! keys the user chooses. The caller reads [`PtySession::snapshot`], waits
//! for [`PtySession::changed`], and decides what the screen means.
//!
//! Three plain threads per session, none of the async runtime's: one reads
//! the terminal (and answers the program's terminal queries), one waits for
//! the program to end, one enforces the lifetime. The async methods only
//! hand a write to the blocking pool or wait on a channel.
//!
//! **The screen is data.** It may show an account name or a one-time code.
//! Nothing read from the program and nothing sent to it is logged; the log
//! gets the lifecycle only (started, exited with a code, stopped, timed
//! out), and the `Debug` of these types prints no screen content and no
//! sent text.
//!
//! **Bounds.** A lifetime given by the caller, after which everything is
//! killed; a cap on the bytes read per second, so a program that floods
//! cannot keep a thread of the app busy (on Unix it is slowed down by the
//! terminal filling up, as behind a slow terminal; on Windows the console
//! host draws fewer frames); a bounded screen (see [`super::screen`]).
//!
//! **What dies with the session** ([`PtySession::stop`], the drop, the
//! lifetime, and the app's own death):
//!
//! - Windows: the program is put in a Job Object right after it starts
//!   (`KILL_ON_JOB_CLOSE`, see [`super::job`]); stopping terminates the job,
//!   and the kernel closes it when the app dies. The program is not created
//!   suspended (the pty library starts it), so a process it would start in
//!   its very first instants, before it is in the job, would not be in it;
//!   such a process still loses its console when the pseudo-console closes.
//!   When no job can be made (logged), only the program itself is killed.
//! - Unix: the program leads its own session and process group
//!   (`setsid`); stopping sends SIGKILL to the group. When the app dies the
//!   kernel closes the terminal, which sends SIGHUP to the group, and the
//!   watchdog of the child registry kills the program itself. A descendant
//!   that left the group (its own `setsid`) and ignores SIGHUP is not
//!   reached.
//!
//! A program that ends by itself may have started something meant to stay
//! (the browser of a sign-in): [`PtyOptions::keep_survivors`]. On Windows
//! the job then lets it go. On Unix the end of the terminal still hangs up
//! what is attached to it; only what detached itself stays, and while such
//! a process holds the terminal open the reading thread stays with it.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[cfg(not(unix))]
use portable_pty::ChildKiller;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::watch;

use super::process::Spawn;
use super::screen::{self, Cursor, MenuOption, Screen, StyleRun};
use cs_engine::children::ChildRegistry;

/// The longest text [`PtySession::send_text`] takes (a pasted code is a few
/// dozen characters).
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// How long the end of the program waits for the last of its output to be
/// read before the session is reported ended.
const DRAIN_WAIT: Duration = Duration::from_secs(2);

/// The terminal given to the program and the session's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtyOptions {
    pub cols: u16,
    pub rows: u16,
    /// Everything is killed after this long, whatever the program does.
    pub lifetime: Duration,
    /// Bytes of output read per second at most.
    pub max_bytes_per_sec: usize,
    /// When the program ends by itself, what it started and left running
    /// is let go (a browser opened for a sign-in) instead of being killed.
    /// A stop, the drop, the lifetime and the app's death kill it all in
    /// either case.
    pub keep_survivors: bool,
}

impl Default for PtyOptions {
    fn default() -> Self {
        Self {
            cols: screen::DEFAULT_COLS,
            rows: screen::DEFAULT_ROWS,
            lifetime: Duration::from_secs(600),
            // A full redraw of the default screen is a few kilobytes; this
            // leaves room for dozens per second.
            max_bytes_per_sec: 256 * 1024,
            keep_survivors: false,
        }
    }
}

/// A key to press.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Up,
    Down,
    Left,
    Right,
    Tab,
    Escape,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    /// Shift+Tab.
    BackTab,
    /// An arrow with Shift, Alt or Control held (a program's pager moves
    /// with them): `arrow` is one of [`Key::Up`], [`Key::Down`],
    /// [`Key::Left`], [`Key::Right`]; anything else sends nothing.
    Modified {
        arrow: Arrow,
        shift: bool,
        alt: bool,
        ctrl: bool,
    },
    /// Control with a letter (or one of `@ [ \ ] ^ _`): its C0 code.
    Ctrl(char),
    /// A digit, a letter, any character.
    Char(char),
}

/// The four arrows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Key::Enter => "Enter",
            Key::Up => "Up",
            Key::Down => "Down",
            Key::Left => "Left",
            Key::Right => "Right",
            Key::Tab => "Tab",
            Key::Escape => "Escape",
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::BackTab => "BackTab",
            // Which character is what the user typed: not printed.
            Key::Ctrl(_) => "Ctrl(..)",
            Key::Modified { .. } => "Modified(..)",
            Key::Char(_) => "Char(..)",
        })
    }
}

impl Key {
    /// The bytes a terminal sends for the key. `app_cursor_keys`: the
    /// program asked for the application form of the arrows.
    fn bytes(self, app_cursor_keys: bool) -> Vec<u8> {
        let arrow = |c: u8| vec![0x1B, if app_cursor_keys { b'O' } else { b'[' }, c];
        match self {
            Key::Enter => vec![b'\r'],
            Key::Up => arrow(b'A'),
            Key::Down => arrow(b'B'),
            Key::Right => arrow(b'C'),
            Key::Left => arrow(b'D'),
            Key::Tab => vec![b'\t'],
            Key::Escape => vec![0x1B],
            Key::Backspace => vec![0x7F],
            Key::Delete => b"\x1b[3~".to_vec(),
            // Home and End follow the cursor keys' mode, as in xterm.
            Key::Home => arrow(b'H'),
            Key::End => arrow(b'F'),
            Key::PageUp => b"\x1b[5~".to_vec(),
            Key::PageDown => b"\x1b[6~".to_vec(),
            Key::BackTab => b"\x1b[Z".to_vec(),
            // xterm's form for a modified cursor key, in both cursor-key
            // modes: `CSI 1 ; m X`, m being 1 plus Shift (1), Alt (2) and
            // Control (4).
            Key::Modified {
                arrow,
                shift,
                alt,
                ctrl,
            } => {
                let m = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);
                let letter = match arrow {
                    Arrow::Up => 'A',
                    Arrow::Down => 'B',
                    Arrow::Right => 'C',
                    Arrow::Left => 'D',
                };
                if m == 1 {
                    return arrow_key(arrow).bytes(app_cursor_keys);
                }
                format!("\x1b[1;{m}{letter}").into_bytes()
            }
            // The C0 code of the key: its low five bits. Anything that
            // has none sends nothing.
            Key::Ctrl(c) => match c.to_ascii_uppercase() {
                c @ ('@'..='_') => vec![c as u8 & 0x1F],
                _ => Vec::new(),
            },
            Key::Char(c) => c.to_string().into_bytes(),
        }
    }
}

/// The plain key of an arrow.
fn arrow_key(arrow: Arrow) -> Key {
    match arrow {
        Arrow::Up => Key::Up,
        Arrow::Down => Key::Down,
        Arrow::Left => Key::Left,
        Arrow::Right => Key::Right,
    }
}

/// The environment of a program shown in the pseudo-terminal: it is a
/// terminal that draws colours, whatever the environment it was built
/// from says. The environment of a piped run (`command`) sets `NO_COLOR`
/// and `TERM=dumb`, with which a program draws its screen without any
/// colour; the sequences the screen model reads are xterm's.
fn terminal_environment(env: &mut Vec<(std::ffi::OsString, std::ffi::OsString)>) {
    env.retain(|(k, _)| {
        !["NO_COLOR", "TERM", "COLORTERM"]
            .iter()
            .any(|name| super::platform::same_key(k, name))
    });
    env.push(("TERM".into(), "xterm-256color".into()));
    env.push(("COLORTERM".into(), "truecolor".into()));
}

/// What a terminal sends for a pasted `text` (see
/// [`PtySession::send_paste`]).
fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                clean.push('\r');
            }
            '\n' => clean.push('\r'),
            '\t' => clean.push('\t'),
            c if c.is_control() => {}
            c => clean.push(c),
        }
    }
    if bracketed {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.into_bytes()
    }
}

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtyEnd {
    /// The program ended by itself, with this exit code (`None` when the
    /// system gave none).
    Exited(Option<u32>),
    /// [`PtySession::stop`] or the drop.
    Stopped,
    /// The lifetime was over.
    TimedOut,
}

/// The screen at one moment.
#[derive(Clone, PartialEq, Eq)]
pub struct PtySnapshot {
    /// The rows as text (see [`Screen::lines`]).
    pub lines: Vec<String>,
    /// How each row is drawn (see [`Screen::styles`]): one list of runs
    /// per row of `lines`.
    pub styles: Vec<Vec<StyleRun>>,
    /// The rows that scrolled off the top, oldest first, and how each is
    /// drawn (see [`Screen::history`]).
    pub history: Vec<String>,
    pub history_styles: Vec<Vec<StyleRun>>,
    pub cursor: Cursor,
    /// The program shows the cursor: usually where it expects typed text.
    pub cursor_visible: bool,
    /// The numbered choices on the screen (see [`Screen::options`]).
    pub options: Vec<MenuOption>,
    /// The URLs on the screen (see [`Screen::urls`]).
    pub urls: Vec<String>,
    /// Grows with every change of the screen and when the session ends:
    /// what [`PtySession::changed`] takes.
    pub revision: u64,
    /// `Some` once the program is gone and its last output was read.
    pub ended: Option<PtyEnd>,
}

impl std::fmt::Debug for PtySnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Counts only: the text is the program's.
        f.debug_struct("PtySnapshot")
            .field("lines", &self.lines.len())
            .field("options", &self.options.len())
            .field("urls", &self.urls.len())
            .field("revision", &self.revision)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

/// Why a session could not start or a key not be sent. The messages may
/// hold the program's path: for the user, not for a model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PtyError {
    #[error("no pseudo-terminal: {0}")]
    Open(String),
    #[error("could not start {program}: {reason}")]
    Start { program: String, reason: String },
    #[error("the program has ended")]
    Ended,
    #[error("the text is too long")]
    TooLong,
    #[error("could not write to the program: {0}")]
    Write(String),
}

/// A mutex whose holder panicked still guards valid data here (every
/// critical section leaves its value whole).
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
struct Status {
    /// Why it was killed, when it was.
    killed: Option<PtyEnd>,
    /// The program was waited for: its process id may be reused.
    reaped: bool,
    ended: Option<PtyEnd>,
}

struct Shared {
    label: &'static str,
    pid: Option<u32>,
    keep_survivors: bool,
    screen: Mutex<Screen>,
    /// Bumped (under the screen lock) at every change and at the end.
    revision: watch::Sender<u64>,
    status: Mutex<Status>,
    /// Output bytes read so far.
    read: AtomicU64,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    /// Unix kills the process group by signal instead.
    #[cfg(not(unix))]
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// Dropped when the program has ended: closes the pseudo-console.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    reader_done: (Mutex<bool>, Condvar),
    #[cfg(windows)]
    job: Mutex<Option<super::job::Job>>,
    /// Windows: the record of the child in the app's registry, for the
    /// startup sweep (elsewhere the registry's own guard holds it).
    #[cfg(windows)]
    registry: Option<Arc<ChildRegistry>>,
}

impl Shared {
    /// Kills the program and what it started, once; `why` is what the
    /// session will report.
    fn kill(&self, why: PtyEnd) {
        let mut status = lock(&self.status);
        if status.reaped || status.killed.is_some() {
            return;
        }
        status.killed = Some(why);
        #[cfg(unix)]
        if let Some(pid) = self.pid.and_then(|p| libc::pid_t::try_from(p).ok())
            && pid > 1
        {
            // SAFETY: kill(2) has no memory effects. The program leads its
            // own process group (the pty library calls setsid), named by
            // the negative id; it was not waited for yet (`reaped` is
            // false under the lock), so the id is still its own.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
                libc::kill(pid, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        {
            if let Some(job) = lock(&self.job).as_ref() {
                job.terminate();
            }
            let _ = lock(&self.killer).kill();
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = lock(&self.killer).kill();
        }
        drop(status);
        match why {
            PtyEnd::TimedOut => log::warn!("pty {}: timed out, killed", self.label),
            _ => log::info!("pty {}: stopped", self.label),
        }
    }

    fn write(&self, bytes: &[u8]) -> Result<(), PtyError> {
        if lock(&self.status).reaped {
            return Err(PtyError::Ended);
        }
        let mut writer = lock(&self.writer);
        let w = writer.as_mut().ok_or(PtyError::Ended)?;
        w.write_all(bytes)
            .and_then(|()| w.flush())
            .map_err(|e| PtyError::Write(e.kind().to_string()))
    }

    fn bump(&self) {
        self.revision.send_modify(|r| *r += 1);
    }
}

/// The reading thread: the program's output into the screen, its terminal
/// queries answered, at most `cap` bytes per second.
fn read_loop(shared: &Shared, mut reader: Box<dyn Read + Send>, cap: usize) {
    let cap = cap.max(1024);
    let mut chunk = vec![0u8; cap.min(8192)];
    let mut window = Instant::now();
    let mut used = 0usize;
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        shared.read.fetch_add(n as u64, Ordering::Relaxed);
        let replies = {
            let mut screen = lock(&shared.screen);
            let before = screen.changes();
            screen.feed(&chunk[..n]);
            if screen.changes() != before {
                shared.bump();
            }
            screen.take_replies()
        };
        if !replies.is_empty() {
            let _ = shared.write(&replies);
        }
        if window.elapsed() >= Duration::from_secs(1) {
            window = Instant::now();
            used = 0;
        }
        used += n;
        if used >= cap {
            // Not reading is the brake: the terminal's buffer fills and
            // the program blocks on its write.
            std::thread::sleep(Duration::from_secs(1).saturating_sub(window.elapsed()));
            window = Instant::now();
            used = 0;
        }
    }
    let (done, signal) = &shared.reader_done;
    *lock(done) = true;
    signal.notify_all();
}

/// The waiting thread: when the program is gone, closes the terminal, lets
/// the last output be read, then reports the end.
fn wait_loop(shared: &Shared, mut child: Box<dyn portable_pty::Child + Send + Sync>) {
    let code = child.wait().ok().map(|s| s.exit_code());
    let killed = {
        let mut status = lock(&shared.status);
        status.reaped = true;
        status.killed
    };
    #[cfg(unix)]
    if killed.is_none()
        && !shared.keep_survivors
        && let Some(pid) = shared.pid.and_then(|p| libc::pid_t::try_from(p).ok())
        && pid > 1
    {
        // SAFETY: kill(2) has no memory effects; what is left of the
        // group the program led. The same call, at the same moment, as
        // the piped runs make (`process::Running::kill_tree`).
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
    #[cfg(windows)]
    if let Some(job) = lock(&shared.job).take() {
        if killed.is_none() && shared.keep_survivors {
            job.release_survivors();
        }
        // Closed here: what is left in it is killed, unless released.
        drop(job);
    }
    // Closing the pseudo-console flushes what the program wrote last and
    // ends the reader (on Unix the reader ends when the last process
    // holding the terminal is gone).
    drop(lock(&shared.master).take());
    {
        let (done, signal) = &shared.reader_done;
        let guard = lock(done);
        let _ = signal.wait_timeout_while(guard, DRAIN_WAIT, |done| !*done);
    }
    drop(lock(&shared.writer).take());
    #[cfg(windows)]
    if let (Some(registry), Some(pid)) = (&shared.registry, shared.pid) {
        registry.remove(pid);
    }
    let end = killed.unwrap_or(PtyEnd::Exited(code));
    if let PtyEnd::Exited(code) = end {
        match code {
            Some(code) => log::info!("pty {}: exited with code {code}", shared.label),
            None => log::info!("pty {}: exited", shared.label),
        }
    }
    // Under the screen lock, as every bump: a snapshot sees the end and
    // its revision together.
    let _screen = lock(&shared.screen);
    lock(&shared.status).ended = Some(end);
    shared.bump();
}

/// What `open` hands back from the blocking pool.
struct Opened {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
}

/// Opens the terminal and starts the program in it (blocking).
fn open(spawn: &Spawn, opts: PtyOptions) -> Result<Opened, PtyError> {
    let program = || spawn.program.display().to_string();
    let (launch, mut env) = super::process::launch_of(spawn).map_err(|e| PtyError::Start {
        program: program(),
        reason: e.to_string(),
    })?;
    terminal_environment(&mut env);
    let (cols, rows) = screen::clamp_size(opts.cols, opts.rows);
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| PtyError::Open(e.to_string()))?;
    let mut cmd = CommandBuilder::new(&launch.program);
    cmd.args(&launch.prefix);
    cmd.args(&spawn.args);
    cmd.env_clear();
    for (k, v) in &env {
        cmd.env(k, v);
    }
    cmd.cwd(&spawn.cwd);
    // On Windows the program's console is the pseudo-console: no window.
    let child = pair.slave.spawn_command(cmd).map_err(|e| PtyError::Start {
        program: program(),
        reason: e.to_string(),
    })?;
    // The program holds its own end; ours would keep the terminal open
    // after it ended.
    drop(pair.slave);
    let wired = pair
        .master
        .try_clone_reader()
        .and_then(|reader| pair.master.take_writer().map(|writer| (reader, writer)));
    match wired {
        Ok((reader, writer)) => Ok(Opened {
            master: pair.master,
            child,
            reader,
            writer,
        }),
        Err(e) => {
            let mut child = child;
            // Named in full: the trait is only imported where a killer is
            // kept (not on Unix).
            let _ = portable_pty::ChildKiller::kill(&mut *child);
            Err(PtyError::Open(e.to_string()))
        }
    }
}

/// A program running in a pseudo-terminal. Dropped, it is killed with what
/// it started (see the module doc).
pub struct PtySession {
    shared: Arc<Shared>,
    /// Its drop ends the lifetime thread.
    _alive: mpsc::Sender<()>,
    /// Unix: the record in the app's child registry and the watchdog that
    /// kills the program when the app dies.
    #[cfg(not(windows))]
    _guard: Option<cs_engine::children::Guard>,
}

impl std::fmt::Debug for PtySession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PtySession")
            .field("label", &self.shared.label)
            .field("pid", &self.shared.pid)
            .field("ended", &lock(&self.shared.status).ended)
            .finish_non_exhaustive()
    }
}

impl PtySession {
    /// Starts `spawn` in a pseudo-terminal: its program, arguments, working
    /// directory and whole environment (nothing is inherited; `TERM` is
    /// added when absent); `spawn.stdin` is not used. `registry`: the
    /// app's child registry, so that the program cannot outlive the app.
    /// `label` names it in the log.
    pub async fn start(
        spawn: &Spawn,
        opts: PtyOptions,
        registry: Option<&Arc<ChildRegistry>>,
        label: &'static str,
    ) -> Result<Self, PtyError> {
        let owned = spawn.clone();
        let Opened {
            master,
            child,
            reader,
            writer,
        } = tokio::task::spawn_blocking(move || open(&owned, opts))
            .await
            .map_err(|e| PtyError::Open(e.to_string()))??;
        let pid = child.process_id();
        #[cfg(windows)]
        let job = pid.and_then(|pid| {
            super::job::hold(pid)
                .map_err(|e| {
                    log::warn!("pty {label}: no job object ({e}); only the program can be stopped");
                })
                .ok()
        });
        #[cfg(windows)]
        if let (Some(registry), Some(pid)) = (registry, pid) {
            let registry = registry.clone();
            let _ = tokio::task::spawn_blocking(move || registry.add(label, pid)).await;
        }
        #[cfg(not(windows))]
        let guard = match (registry, pid) {
            (Some(registry), Some(pid)) => Some(registry.track(label, pid, true).await),
            _ => None,
        };
        let (cols, rows) = screen::clamp_size(opts.cols, opts.rows);
        let shared = Arc::new(Shared {
            label,
            pid,
            keep_survivors: opts.keep_survivors,
            screen: Mutex::new(Screen::new(cols, rows)),
            revision: watch::Sender::new(0),
            status: Mutex::new(Status::default()),
            read: AtomicU64::new(0),
            writer: Mutex::new(Some(writer)),
            #[cfg(not(unix))]
            killer: Mutex::new(child.clone_killer()),
            master: Mutex::new(Some(master)),
            reader_done: (Mutex::new(false), Condvar::new()),
            #[cfg(windows)]
            job: Mutex::new(job),
            #[cfg(windows)]
            registry: registry.cloned(),
        });
        let (alive, lifetime_over) = mpsc::channel::<()>();
        let threads = {
            let (a, b, c) = (shared.clone(), shared.clone(), shared.clone());
            let cap = opts.max_bytes_per_sec;
            let lifetime = opts.lifetime;
            let named = |name: &str| std::thread::Builder::new().name(name.to_string());
            named("pty-read")
                .spawn(move || read_loop(&a, reader, cap))
                .and_then(|_| named("pty-wait").spawn(move || wait_loop(&b, child)))
                .and_then(|_| {
                    named("pty-lifetime").spawn(move || {
                        // Disconnected: the session was dropped (which
                        // kills by itself).
                        if lifetime_over.recv_timeout(lifetime)
                            == Err(mpsc::RecvTimeoutError::Timeout)
                        {
                            c.kill(PtyEnd::TimedOut);
                        }
                    })
                })
        };
        let session = Self {
            shared,
            _alive: alive,
            #[cfg(not(windows))]
            _guard: guard,
        };
        if let Err(e) = threads {
            // `session` is dropped: the program is killed.
            return Err(PtyError::Open(e.to_string()));
        }
        log::info!("pty {label}: started");
        Ok(session)
    }

    /// The program's process id, for the caller's own bookkeeping.
    pub fn pid(&self) -> Option<u32> {
        self.shared.pid
    }

    /// How many bytes of output were read so far (a count, never the
    /// bytes): what the cap of [`PtyOptions::max_bytes_per_sec`] bounds.
    pub fn bytes_read(&self) -> u64 {
        self.shared.read.load(Ordering::Relaxed)
    }

    /// The screen now.
    pub fn snapshot(&self) -> PtySnapshot {
        let screen = lock(&self.shared.screen);
        let (history, history_styles) = screen.history();
        PtySnapshot {
            history,
            history_styles,
            lines: screen.lines(),
            styles: screen.styles(),
            cursor: screen.cursor(),
            cursor_visible: screen.cursor_visible(),
            options: screen.options(),
            urls: screen.urls(),
            revision: *self.shared.revision.borrow(),
            ended: lock(&self.shared.status).ended,
        }
    }

    /// Waits until the revision is no longer `seen` (the screen changed or
    /// the session ended), at most `timeout`, and returns the screen then.
    /// With the revision of the snapshot in hand, no change is missed.
    pub async fn changed(&self, seen: u64, timeout: Duration) -> PtySnapshot {
        let mut revision = self.shared.revision.subscribe();
        let _ = tokio::time::timeout(timeout, revision.wait_for(|r| *r != seen)).await;
        self.snapshot()
    }

    /// Presses a key.
    pub async fn send_key(&self, key: Key) -> Result<(), PtyError> {
        let app = lock(&self.shared.screen).app_cursor_keys();
        self.write(key.bytes(app)).await
    }

    /// Types `text` as it is (a pasted code); the caller presses
    /// [`Key::Enter`] after it.
    pub async fn send_text(&self, text: &str) -> Result<(), PtyError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(PtyError::TooLong);
        }
        self.write(text.as_bytes().to_vec()).await
    }

    /// Pastes `text` as a terminal does: line ends become carriage
    /// returns, control characters other than tab are dropped (an escape
    /// character could end the bracket or be read as a key), and the text
    /// is put between the paste markers when the program asked for them.
    pub async fn send_paste(&self, text: &str) -> Result<(), PtyError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(PtyError::TooLong);
        }
        let bracketed = lock(&self.shared.screen).bracketed_paste();
        self.write(paste_bytes(text, bracketed)).await
    }

    /// Gives the terminal a new size (clamped as at the start): the
    /// program is told and draws again; the screen keeps what fits.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), PtyError> {
        let (cols, rows) = screen::clamp_size(cols, rows);
        {
            let master = lock(&self.shared.master);
            let master = master.as_ref().ok_or(PtyError::Ended)?;
            master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| PtyError::Write(e.to_string()))?;
        }
        let mut screen = lock(&self.shared.screen);
        if screen.resize(cols, rows) {
            self.shared.bump();
        }
        Ok(())
    }

    /// A write to the terminal blocks while the program does not read: on
    /// the blocking pool.
    async fn write(&self, bytes: Vec<u8>) -> Result<(), PtyError> {
        let shared = self.shared.clone();
        tokio::task::spawn_blocking(move || shared.write(&bytes))
            .await
            .map_err(|e| PtyError::Write(e.to_string()))?
    }

    /// Kills the program and what it started. Returns at once; the
    /// snapshot's `ended` says [`PtyEnd::Stopped`] when it is gone.
    pub fn stop(&self) {
        self.shared.kill(PtyEnd::Stopped);
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        self.shared.kill(PtyEnd::Stopped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_the_bytes_a_terminal_sends() {
        assert_eq!(Key::Enter.bytes(false), b"\r");
        assert_eq!(Key::Down.bytes(false), b"\x1b[B");
        assert_eq!(Key::Down.bytes(true), b"\x1bOB");
        assert_eq!(Key::Up.bytes(false), b"\x1b[A");
        assert_eq!(Key::Right.bytes(false), b"\x1b[C");
        assert_eq!(Key::Left.bytes(false), b"\x1b[D");
        assert_eq!(Key::Tab.bytes(false), b"\t");
        assert_eq!(Key::Escape.bytes(false), b"\x1b");
        // A terminal's environment: colours on, whatever came in.
        let mut env = vec![
            ("NO_COLOR".into(), "1".into()),
            ("TERM".into(), "dumb".into()),
            ("PATH".into(), "x".into()),
        ];
        terminal_environment(&mut env);
        let get = |k: &str| {
            crate::cli::platform::env_get(&env, k).map(|v| v.to_string_lossy().into_owned())
        };
        assert_eq!(get("NO_COLOR"), None);
        assert_eq!(get("TERM").as_deref(), Some("xterm-256color"));
        assert_eq!(get("COLORTERM").as_deref(), Some("truecolor"));
        assert_eq!(get("PATH").as_deref(), Some("x"));
        assert_eq!(Key::Delete.bytes(false), b"\x1b[3~");
        assert_eq!(Key::Home.bytes(false), b"\x1b[H");
        assert_eq!(Key::End.bytes(true), b"\x1bOF");
        assert_eq!(Key::PageUp.bytes(false), b"\x1b[5~");
        assert_eq!(Key::PageDown.bytes(false), b"\x1b[6~");
        assert_eq!(Key::BackTab.bytes(false), b"\x1b[Z");
        // Modified arrows: the same form whatever the cursor-key mode.
        let held = |arrow, shift, alt, ctrl| Key::Modified {
            arrow,
            shift,
            alt,
            ctrl,
        };
        assert_eq!(
            held(Arrow::Up, true, false, false).bytes(false),
            b"\x1b[1;2A"
        );
        assert_eq!(
            held(Arrow::Down, true, false, false).bytes(true),
            b"\x1b[1;2B"
        );
        assert_eq!(
            held(Arrow::Right, false, true, false).bytes(false),
            b"\x1b[1;3C"
        );
        assert_eq!(
            held(Arrow::Left, false, false, true).bytes(false),
            b"\x1b[1;5D"
        );
        assert_eq!(held(Arrow::Up, true, true, true).bytes(false), b"\x1b[1;8A");
        assert_eq!(held(Arrow::Up, false, false, false).bytes(true), b"\x1bOA");
        assert_eq!(Key::Ctrl('c').bytes(false), [3]);
        assert_eq!(Key::Ctrl('D').bytes(false), [4]);
        assert_eq!(Key::Ctrl('u').bytes(false), [0x15]);
        assert_eq!(Key::Ctrl('w').bytes(false), [0x17]);
        assert_eq!(Key::Ctrl('1').bytes(false), b"");
        // A paste: line ends as carriage returns, no control character
        // but tab, the markers only when asked for.
        assert_eq!(
            paste_bytes("a\r\nb\nc\x1b[201~\td\u{e9}", false),
            "a\rb\rc[201~\td\u{e9}".as_bytes()
        );
        assert_eq!(paste_bytes("x\ny", true), b"\x1b[200~x\ry\x1b[201~");
        assert_eq!(Key::Backspace.bytes(false), b"\x7f");
        assert_eq!(Key::Char('2').bytes(false), b"2");
        assert_eq!(Key::Char('\u{E9}').bytes(false), "\u{E9}".as_bytes());
    }

    #[test]
    fn debug_prints_no_typed_character_and_no_screen_text() {
        assert_eq!(format!("{:?}", Key::Char('7')), "Char(..)");
        let snapshot = PtySnapshot {
            lines: vec!["secret line".into()],
            styles: Vec::new(),
            history: vec!["secret history".into()],
            history_styles: Vec::new(),
            cursor: Cursor::default(),
            cursor_visible: true,
            options: vec![MenuOption {
                number: 1,
                label: "secret label".into(),
                selected: true,
                row: 0,
            }],
            urls: vec!["https://example.org/secret".into()],
            revision: 3,
            ended: None,
        };
        let text = format!("{snapshot:?}");
        assert!(!text.contains("secret"), "{text}");
    }
}
