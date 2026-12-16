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

//! The pseudo-terminal session against a real pseudo-terminal and a fake
//! program: no vendor CLI, no network, nothing to install.
//!
//! The fake program is this test binary itself, started again with
//! [`FAKE_ENV`] set and asked to run only [`fake_program`]: cargo gives an
//! integration test no other executable of the package to run. It draws a
//! numbered menu, reads keys in raw mode and redraws, as the real ones do.

use std::ffi::OsString;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cs_agent::cli::process::Spawn;
use cs_agent::cli::pty::{Key, PtyEnd, PtyError, PtyOptions, PtySession, PtySnapshot};

/// Set for the fake program: which one to be.
const FAKE_ENV: &str = "CS_PTY_FAKE_PROGRAM";
const LABELS: [&str; 3] = ["First method", "Second method", "Third method"];
/// Generous: a loaded machine starts a process slowly.
const WAIT: Duration = Duration::from_secs(30);

/// Not a test: the fake terminal program (see the module doc). Without the
/// variable it does nothing, so running the ignored tests is harmless.
#[test]
#[ignore = "the fake program the pty tests start; not a test"]
fn fake_program() {
    let Ok(mode) = std::env::var(FAKE_ENV) else {
        return;
    };
    std::process::exit(fake::run(&mode));
}

mod fake {
    use super::{FAKE_ENV, LABELS};
    use crossterm::cursor::MoveTo;
    use crossterm::event::{self, Event, KeyCode, KeyEventKind};
    use crossterm::style::Print;
    use crossterm::terminal::{self, Clear, ClearType};
    use crossterm::{execute, queue};
    use std::io::Write;
    use std::process::Stdio;
    use std::time::Duration;

    pub fn run(mode: &str) -> i32 {
        match mode {
            "menu" => menu().unwrap_or(90),
            // A sign-in screen: a menu moved by the arrows only, then a
            // link and a prompt that reads lines. `stuck`: its menu does
            // not move. `plain`: numbered lines without a marker and a
            // prompt that reads a line.
            "signin" => signin(true).unwrap_or(90),
            "stuck" => signin(false).unwrap_or(90),
            "plain" => plain().unwrap_or(90),
            // Numbered lines without a marker where the digit alone is
            // the choice, then a prompt that reads lines.
            "instant" => instant().unwrap_or(90),
            // Coloured rows, one colour sequence written in two pieces.
            "colours" => colours().unwrap_or(90),
            "sleep" => {
                say("ready");
                sleep_forever()
            }
            "nap" => {
                std::thread::sleep(Duration::from_secs(15));
                0
            }
            // A child of its own: what a stop must also kill. `leave` then
            // ends by itself, leaving the child (which ends a little later).
            "tree" | "leave" => {
                let child = std::env::current_exe().and_then(|exe| {
                    let mut cmd = std::process::Command::new(exe);
                    cmd.args(std::env::args_os().skip(1))
                        .env(FAKE_ENV, if mode == "tree" { "sleep" } else { "nap" })
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null());
                    // DETACHED_PROCESS: without the console, so that only
                    // the job reaches it, not the pseudo-console's close.
                    #[cfg(windows)]
                    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0000_0008);
                    cmd.spawn()
                });
                match child {
                    Ok(child) => say(&format!("child {} end", child.id())),
                    Err(_) => return 91,
                }
                if mode == "leave" {
                    return 0;
                }
                sleep_forever()
            }
            "flood" => {
                let line = [b'x'; 100];
                let mut out = std::io::stdout();
                loop {
                    if out
                        .write_all(&line)
                        .and_then(|()| out.write_all(b"\r\n"))
                        .is_err()
                    {
                        return 0;
                    }
                }
            }
            _ => 92,
        }
    }

    fn say(text: &str) {
        let mut out = std::io::stdout();
        let _ = execute!(out, Print(text), Print("\r\n"));
    }

    fn colours() -> std::io::Result<i32> {
        use crossterm::style::{Attribute, Color, SetAttribute, SetForegroundColor};
        let mut out = std::io::stdout();
        // No space next to a change of colour: a pseudo-console may draw a
        // blank in the colour before or after it, where it does not show.
        // The first command also turns on the console's own reading of
        // escape sequences, which the raw writes below rely on.
        execute!(
            out,
            SetAttribute(Attribute::Reset),
            SetForegroundColor(Color::DarkRed),
            Print("red"),
            SetAttribute(Attribute::Reset),
            Print(".plain."),
            SetAttribute(Attribute::Bold),
            Print("bold"),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
            SetForegroundColor(Color::AnsiValue(196)),
            Print("cube"),
            SetAttribute(Attribute::Reset),
            Print("\r\n"),
            SetAttribute(Attribute::Reverse),
            Print("inverse"),
            SetAttribute(Attribute::Reset),
            Print("\r\n")
        )?;
        out.write_all(b"\x1b[38;2;10;2")?;
        out.flush()?;
        std::thread::sleep(Duration::from_millis(150));
        out.write_all(b"00;90mtrue\x1b[0m\r\n")?;
        out.flush()?;
        say("ready");
        Ok(sleep_forever())
    }

    fn sleep_forever() -> i32 {
        loop {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    fn draw(out: &mut impl Write, selected: usize, typed: &str) -> std::io::Result<()> {
        queue!(
            out,
            MoveTo(0, 0),
            Clear(ClearType::All),
            Print("Select login method:")
        )?;
        for (i, label) in LABELS.iter().enumerate() {
            let marker = if i == selected { '>' } else { ' ' };
            queue!(
                out,
                MoveTo(0, 2 + i as u16),
                Print(format!("{marker} {}. {label}", i + 1))
            )?;
        }
        if !typed.is_empty() {
            queue!(out, MoveTo(0, 6), Print(format!("typed: {typed}")))?;
        }
        out.flush()
    }

    /// Prints each line read as `received <n>: <line>`; ends at `quit`.
    fn read_lines(out: &mut impl Write) -> std::io::Result<i32> {
        let mut n = 0;
        loop {
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line)? == 0 {
                return Ok(93);
            }
            let line = line.trim_end_matches(['\r', '\n']);
            if line == "quit" {
                return Ok(0);
            }
            n += 1;
            execute!(out, Print(format!("\r\nreceived {n}: {line}\r\n")))?;
        }
    }

    /// A menu that takes the arrows and Enter, never a digit (`moves`
    /// false: not the arrows either), then a link on the vendor's host
    /// after one that is not, and a prompt.
    fn signin(moves: bool) -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        terminal::enable_raw_mode()?;
        let mut selected = 0usize;
        loop {
            draw(&mut out, selected, "")?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Up if moves => selected = selected.saturating_sub(1),
                KeyCode::Down if moves => selected = (selected + 1).min(LABELS.len() - 1),
                KeyCode::Enter => break,
                _ => {}
            }
        }
        terminal::disable_raw_mode()?;
        execute!(
            out,
            MoveTo(0, 0),
            Clear(ClearType::All),
            Print(format!("chosen: {}\r\n", selected + 1)),
            Print("Help: https://elsewhere.example.org/help\r\n"),
            Print("Open https://login.example.org/oauth?state=abc\r\n"),
            Print("Paste the code: ")
        )?;
        read_lines(&mut out)
    }

    fn plain() -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        execute!(
            out,
            Print("1. Alpha\r\n"),
            Print("2. Beta\r\n"),
            Print("Choice: ")
        )?;
        read_lines(&mut out)
    }

    fn instant() -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        terminal::enable_raw_mode()?;
        execute!(out, Print("1. Alpha\r\n"), Print("2. Beta\r\n"))?;
        let chosen = loop {
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if let KeyCode::Char(c @ ('1' | '2')) = key.code {
                break c;
            }
        };
        terminal::disable_raw_mode()?;
        execute!(
            out,
            MoveTo(0, 0),
            Clear(ClearType::All),
            Print(format!("chosen: {chosen}\r\n")),
            Print("Paste the code: ")
        )?;
        read_lines(&mut out)
    }

    /// The exit code is the number chosen.
    fn menu() -> std::io::Result<i32> {
        let mut out = std::io::stdout();
        terminal::enable_raw_mode()?;
        let mut selected = 0usize;
        let mut typed = String::new();
        loop {
            draw(&mut out, selected, &typed)?;
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind != KeyEventKind::Press {
                continue;
            }
            match key.code {
                KeyCode::Up => selected = selected.saturating_sub(1),
                KeyCode::Down => selected = (selected + 1).min(LABELS.len() - 1),
                // Control with a letter arrives as a key of its own, not
                // as an interrupt: shown apart from the letter typed.
                KeyCode::Char(c) if key.modifiers.contains(event::KeyModifiers::CONTROL) => {
                    typed.push('^');
                    typed.push(c.to_ascii_uppercase());
                }
                KeyCode::Char(c) => match c.to_digit(10) {
                    Some(d) if (1..=LABELS.len() as u32).contains(&d) => selected = d as usize - 1,
                    _ => typed.push(c),
                },
                KeyCode::Backspace => {
                    typed.pop();
                }
                KeyCode::Esc => {
                    terminal::disable_raw_mode()?;
                    return Ok(0);
                }
                KeyCode::Enter => {
                    terminal::disable_raw_mode()?;
                    execute!(
                        out,
                        MoveTo(0, 8),
                        Print(format!("chosen: {}", selected + 1)),
                        Print("\r\n")
                    )?;
                    return Ok(selected as i32 + 1);
                }
                _ => {}
            }
        }
    }
}

fn fake(mode: &str) -> Spawn {
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    env.push((FAKE_ENV.into(), mode.into()));
    Spawn {
        program: std::env::current_exe().expect("the test binary's own path"),
        args: ["fake_program", "--exact", "--ignored", "--nocapture"]
            .map(OsString::from)
            .to_vec(),
        env,
        cwd: std::env::temp_dir(),
        stdin: None,
    }
}

async fn start(mode: &str, opts: PtyOptions) -> PtySession {
    PtySession::start(&fake(mode), opts, None, "fake")
        .await
        .expect("the fake program starts in a pseudo-terminal")
}

/// Waits for a screen that satisfies `ready`. The screen printed on failure
/// is the fake program's.
async fn until(session: &PtySession, ready: impl Fn(&PtySnapshot) -> bool) -> PtySnapshot {
    let deadline = Instant::now() + WAIT;
    let mut snapshot = session.snapshot();
    loop {
        if ready(&snapshot) {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "not reached; ended: {:?}; screen:\n{}",
            snapshot.ended,
            snapshot.lines.join("\n")
        );
        snapshot = session
            .changed(snapshot.revision, Duration::from_millis(500))
            .await;
    }
}

fn selected(snapshot: &PtySnapshot) -> Vec<u32> {
    snapshot
        .options
        .iter()
        .filter(|o| o.selected)
        .map(|o| o.number)
        .collect()
}

fn alive(pid: u32) -> bool {
    cs_engine::children::identity(pid).is_some()
}

async fn gone(pid: u32) {
    let deadline = Instant::now() + WAIT;
    while alive(pid) {
        assert!(Instant::now() < deadline, "process {pid} is still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The id the `tree` program prints for the child it started.
fn child_pid(snapshot: &PtySnapshot) -> Option<u32> {
    snapshot.lines.iter().find_map(|l| {
        l.trim()
            .strip_prefix("child ")?
            .strip_suffix(" end")?
            .parse()
            .ok()
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_menu_is_mirrored_and_keys_reach_the_program() {
    let session = start("menu", PtyOptions::default()).await;
    let first = until(&session, |s| s.options.len() == 3 && selected(s) == [1]).await;
    assert_eq!(
        first
            .options
            .iter()
            .map(|o| (o.number, o.label.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, LABELS[0]), (2, LABELS[1]), (3, LABELS[2])]
    );
    assert!(first.lines.iter().any(|l| l == "Select login method:"));
    assert_eq!(first.ended, None);

    // Nothing changes while nothing is pressed.
    let idle = session
        .changed(session.snapshot().revision, Duration::from_millis(300))
        .await;
    assert_eq!(selected(&idle), [1]);

    session.send_key(Key::Down).await.expect("Down is sent");
    until(&session, |s| selected(s) == [2]).await;
    session.send_key(Key::Down).await.expect("Down is sent");
    until(&session, |s| selected(s) == [3]).await;
    session.send_key(Key::Up).await.expect("Up is sent");
    until(&session, |s| selected(s) == [2]).await;
    session
        .send_key(Key::Char('1'))
        .await
        .expect("a digit is sent");
    until(&session, |s| selected(s) == [1]).await;

    session.send_text("code-xyz").await.expect("text is sent");
    until(&session, |s| s.lines.iter().any(|l| l == "typed: code-xyz")).await;
    session
        .send_key(Key::Backspace)
        .await
        .expect("Backspace is sent");
    until(&session, |s| s.lines.iter().any(|l| l == "typed: code-xy")).await;

    session.send_key(Key::Down).await.expect("Down is sent");
    until(&session, |s| selected(s) == [2]).await;
    session.send_key(Key::Enter).await.expect("Enter is sent");
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Exited(Some(2))));
    assert!(
        last.lines.iter().any(|l| l == "chosen: 2"),
        "the last output is on the final screen:\n{}",
        last.lines.join("\n")
    );
    assert_eq!(session.send_key(Key::Enter).await, Err(PtyError::Ended));
    assert_eq!(
        session
            .send_text(&"x".repeat(cs_agent::cli::pty::MAX_TEXT_BYTES + 1))
            .await,
        Err(PtyError::TooLong)
    );
    // The program's text is in neither Debug.
    let debug = format!("{last:?} {session:?}");
    assert!(
        !debug.contains("method") && !debug.contains("chosen"),
        "{debug}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stop_kills_the_program_and_what_it_started() {
    let data = tempfile::tempdir().expect("a temporary folder");
    let registry = Arc::new(cs_engine::children::ChildRegistry::in_data_dir(data.path()));
    let session = PtySession::start(
        &fake("tree"),
        PtyOptions::default(),
        Some(&registry),
        "fake",
    )
    .await
    .expect("the fake program starts in a pseudo-terminal");
    let pid = session.pid().expect("a process id");
    let shown = until(&session, |s| child_pid(s).is_some()).await;
    let child = child_pid(&shown).expect("the child's id");
    assert!(alive(pid) && alive(child));
    session.stop();
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Stopped));
    gone(pid).await;
    gone(child).await;
    assert_eq!(session.send_key(Key::Enter).await, Err(PtyError::Ended));
    // Stopping twice is nothing.
    session.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_session_kills_the_program_and_what_it_started() {
    let session = start("tree", PtyOptions::default()).await;
    let pid = session.pid().expect("a process id");
    let shown = until(&session, |s| child_pid(s).is_some()).await;
    let child = child_pid(&shown).expect("the child's id");
    assert!(alive(pid) && alive(child));
    drop(session);
    gone(pid).await;
    gone(child).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_normal_end_kills_what_the_program_left_unless_asked_to_keep_it() {
    let session = start("leave", PtyOptions::default()).await;
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Exited(Some(0))));
    gone(child_pid(&last).expect("the child's id")).await;

    // Windows only: on Unix the terminal's end hangs up (SIGHUP) what is
    // still attached to it, kept or not.
    #[cfg(windows)]
    {
        let opts = PtyOptions {
            keep_survivors: true,
            ..PtyOptions::default()
        };
        let session = start("leave", opts).await;
        let last = until(&session, |s| s.ended.is_some()).await;
        assert_eq!(last.ended, Some(PtyEnd::Exited(Some(0))));
        let child = child_pid(&last).expect("the child's id");
        drop(session);
        tokio::time::sleep(Duration::from_millis(500)).await;
        // It ends by itself a few seconds later.
        assert!(alive(child), "the survivor was let go");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_lifetime_kills_the_program() {
    let opts = PtyOptions {
        lifetime: Duration::from_secs(3),
        ..PtyOptions::default()
    };
    let session = start("sleep", opts).await;
    let pid = session.pid().expect("a process id");
    until(&session, |s| s.lines.iter().any(|l| l == "ready")).await;
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::TimedOut));
    gone(pid).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flooding_program_is_read_no_faster_than_the_cap_and_can_be_stopped() {
    let opts = PtyOptions {
        cols: 40,
        rows: 5,
        max_bytes_per_sec: 4096,
        ..PtyOptions::default()
    };
    let session = start("flood", opts).await;
    let pid = session.pid().expect("a process id");
    let started = Instant::now();
    until(&session, |s| s.lines.iter().any(|l| l.contains("xxxx"))).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let snapshot = session.snapshot();
    // One window of the cap per second begun, plus the read that passes it.
    let read = session.bytes_read();
    let allowed = (started.elapsed().as_secs() + 2) * 4096 + 4096;
    assert!(read <= allowed, "{read} bytes read, {allowed} allowed");
    assert_eq!(snapshot.ended, None);
    session.stop();
    let last = until(&session, |s| s.ended.is_some()).await;
    assert_eq!(last.ended, Some(PtyEnd::Stopped));
    gone(pid).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_program_that_does_not_exist_is_an_error() {
    let mut spawn = fake("menu");
    spawn.program = std::env::temp_dir().join("cs-pty-test-no-such-program");
    let error = PtySession::start(&spawn, PtyOptions::default(), None, "fake")
        .await
        .expect_err("nothing to start");
    assert!(matches!(error, PtyError::Start { .. }), "{error:?}");
}

// ------------------------------------------------- the mirrored sign-in

use cs_agent::cli::mirror::{Mirror, MirrorView};
use cs_agent::cli::signin::TerminalSpec;

const SPEC: TerminalSpec = TerminalSpec {
    code: None,
    args: &[],
    hosts: &["login.example.org"],
    opens_browser: false,
    setup: false,
};

async fn mirror(mode: &str, spec: TerminalSpec) -> Mirror {
    Mirror::start(&fake(mode), spec, None, None)
        .await
        .expect("the fake program starts in a pseudo-terminal")
}

async fn shows(mirror: &Mirror, ready: impl Fn(&MirrorView) -> bool) -> MirrorView {
    let deadline = Instant::now() + WAIT;
    let mut view = mirror.view();
    loop {
        if ready(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "not reached; screen:\n{}",
            view.lines.join("\n")
        );
        view = mirror
            .changed(view.revision, Duration::from_millis(500))
            .await;
    }
}

fn has(view: &MirrorView, line: &str) -> bool {
    view.lines.iter().any(|l| l == line)
}

fn marked(view: &MirrorView) -> Vec<u32> {
    view.options
        .iter()
        .filter(|o| o.selected)
        .map(|o| o.number)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminals_keys_text_and_paste_reach_the_program() {
    use cs_agent::cli::mirror::MirrorInput;
    let m = mirror("menu", SPEC).await;
    shows(&m, |v| marked(v) == [1]).await;
    // The arrows move the program's own selection.
    m.input(MirrorInput::Key(Key::Down)).await.expect("Down");
    shows(&m, |v| marked(v) == [2]).await;
    m.input(MirrorInput::Key(Key::Down)).await.expect("Down");
    shows(&m, |v| marked(v) == [3]).await;
    m.input(MirrorInput::Key(Key::Up)).await.expect("Up");
    shows(&m, |v| marked(v) == [2]).await;
    // Typed text arrives as typed, outside ASCII too.
    m.input(MirrorInput::Text("x\u{e9}".into()))
        .await
        .expect("text");
    shows(&m, |v| has(v, "typed: x\u{e9}")).await;
    m.input(MirrorInput::Key(Key::Backspace))
        .await
        .expect("Backspace");
    shows(&m, |v| has(v, "typed: x")).await;
    // A paste (the program did not ask for the markers): the same text.
    m.input(MirrorInput::Paste("y\u{e9}z".into()))
        .await
        .expect("paste");
    shows(&m, |v| has(v, "typed: xy\u{e9}z")).await;
    // Control+C is a key for the program: it is not ended by it.
    m.input(MirrorInput::Key(Key::Ctrl('c')))
        .await
        .expect("Ctrl+C");
    let view = shows(&m, |v| has(v, "typed: xy\u{e9}z^C")).await;
    assert!(view.running);
    // A new size is taken while it runs.
    m.resize(90, 24).expect("the size");
    // Enter confirms what the arrows selected.
    m.input(MirrorInput::Key(Key::Enter)).await.expect("Enter");
    shows(&m, |v| has(v, "chosen: 2") || !v.running).await;
}

/// Needs Node on the PATH: a menu written as Node terminal libraries write
/// one (raw stdin read as bytes, bracketed paste and keyboard-protocol
/// requests at start), in the real pseudo-terminal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Node"]
async fn a_raw_mode_menu_of_a_node_program_takes_the_keys() {
    use cs_agent::cli::mirror::MirrorInput;
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_raw_menu.mjs");
    let spawn = Spawn {
        program: "node".into(),
        args: vec![script.into_os_string()],
        env: std::env::vars_os().collect(),
        cwd: std::env::temp_dir(),
        stdin: None,
    };
    let m = Mirror::start(&spawn, SPEC, None, None)
        .await
        .expect("node starts in a pseudo-terminal");
    shows(&m, |v| has(v, "> 1. First method")).await;
    m.input(MirrorInput::Key(Key::Down)).await.expect("Down");
    shows(&m, |v| has(v, "> 2. Second method")).await;
    m.input(MirrorInput::Key(Key::Down)).await.expect("Down");
    shows(&m, |v| has(v, "> 3. Third method")).await;
    m.input(MirrorInput::Key(Key::Up)).await.expect("Up");
    shows(&m, |v| has(v, "> 2. Second method")).await;
    // A digit is typed text for the program, which selects with it.
    m.input(MirrorInput::Text("1".into())).await.expect("digit");
    shows(&m, |v| has(v, "> 1. First method")).await;
    m.input(MirrorInput::Text("3".into())).await.expect("digit");
    shows(&m, |v| has(v, "> 3. Third method")).await;
    m.input(MirrorInput::Text("x\u{e9}".into()))
        .await
        .expect("text");
    shows(&m, |v| has(v, "typed: x\u{e9}")).await;
    // The program asked for bracketed paste: the two lines arrive as one
    // paste, their line end as a carriage return.
    m.input(MirrorInput::Paste("a\u{e9}\nb".into()))
        .await
        .expect("paste");
    shows(&m, |v| has(v, "pasted: a\u{e9}|b")).await;
    m.input(MirrorInput::Key(Key::Ctrl('c')))
        .await
        .expect("Ctrl+C");
    shows(&m, |v| has(v, "typed: x\u{e9}^C")).await;
    m.input(MirrorInput::Key(Key::Enter)).await.expect("Enter");
    shows(&m, |v| has(v, "chosen: 3") || !v.running).await;
}

/// Needs Node on the PATH: a program that writes an address far longer
/// than the terminal is wide and then its prompt, in a real
/// pseudo-terminal of 80 by 12. The prompt's row and the cursor are on
/// the screen, the address is whole (wrapped at the 80 columns, never
/// cut), and the rows that left the top are in the history.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Node"]
async fn a_long_address_wraps_and_the_prompt_under_it_stays_on_the_screen() {
    use cs_agent::cli::mirror::MirrorInput;
    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_code_prompt.mjs");
    let spawn = Spawn {
        program: "node".into(),
        args: vec![script.into_os_string()],
        env: std::env::vars_os().collect(),
        cwd: std::env::temp_dir(),
        stdin: None,
    };
    let m = Mirror::start(&spawn, SPEC, Some((80, 12)), None)
        .await
        .expect("node starts in a pseudo-terminal");
    let view = shows(&m, |v| has(v, "Paste the code:")).await;
    assert!(view.lines.len() <= 12, "{} rows", view.lines.len());
    assert!(view.lines.iter().all(|l| l.chars().count() <= 80));
    let prompt = view
        .lines
        .iter()
        .position(|l| l.starts_with("Paste the code:"))
        .expect("the prompt's row");
    let (row, col) = view.cursor.expect("the cursor is shown");
    assert_eq!((usize::from(row), col), (prompt, 16));
    // The whole address, on the rows of the history and of the screen.
    let all: Vec<&String> = view.history.iter().chain(&view.lines).collect();
    let start = all
        .iter()
        .position(|l| l.starts_with("https://"))
        .expect("the address");
    let address: String = all[start..]
        .iter()
        .take_while(|l| !l.is_empty())
        .map(|l| l.as_str())
        .collect();
    assert_eq!(address.chars().count(), 46 + 360, "the address is whole");
    assert!(all[start].chars().count() == 80, "wrapped at the columns");
    // What left the top can be scrolled back to.
    assert_eq!(
        view.history.first().map(String::as_str),
        Some("banner 1"),
        "{} rows of history",
        view.history.len()
    );
    // A pasted code is written on the prompt's row.
    m.input(MirrorInput::Paste("4/0Abc-dEf_123".into()))
        .await
        .expect("paste");
    let view = shows(&m, |v| has(v, "Paste the code: 4/0Abc-dEf_123")).await;
    assert_eq!(view.cursor.map(|c| c.1), Some(30));
    m.input(MirrorInput::Key(Key::Enter)).await.expect("Enter");
    shows(&m, |v| has(v, "taken: 14") || !v.running).await;
}

/// Needs Node on the PATH: the clipboard watch of a sign-in step, on the
/// code prompt's stand-in in a real pseudo-terminal, with a clipboard the
/// test sets. A code of the declared shape copied once the address is
/// shown is written on the prompt's row, without Enter; a password-like
/// text is not; and the watch ends with the mirror.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Node"]
async fn a_copied_code_of_the_declared_shape_is_pasted_without_enter() {
    use cs_agent::cli::code_watch::{Clip, ClipboardSource, watch};
    use cs_agent::cli::signin::CodePattern;
    use std::sync::{Arc, Mutex};

    struct Fake(Mutex<(u64, Clip)>);
    impl Fake {
        fn copy(&self, text: &str) {
            let mut g = self.0.lock().unwrap();
            *g = (g.0 + 1, Clip::Text(text.into()));
        }
    }
    impl ClipboardSource for Fake {
        fn change(&self) -> Option<u64> {
            Some(self.0.lock().unwrap().0)
        }
        fn read(&self) -> Clip {
            self.0.lock().unwrap().1.clone()
        }
    }

    let script =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_code_prompt.mjs");
    let spawn = Spawn {
        program: "node".into(),
        args: vec![script.into_os_string()],
        env: std::env::vars_os().collect(),
        cwd: std::env::temp_dir(),
        stdin: None,
    };
    let spec = TerminalSpec {
        code: Some(CodePattern::GOOGLE),
        ..SPEC
    };
    let m = Arc::new(
        Mirror::start(&spawn, spec, Some((100, 30)), None)
            .await
            .expect("node starts in a pseudo-terminal"),
    );
    let holds = |text: &str| m.view().lines.iter().any(|l| l.contains(text));
    // What the clipboard holds when the step starts is a code too: it
    // must never be used.
    let clip = Arc::new(Fake(Mutex::new((
        1,
        Clip::Text("4/0BeforeTheStep-0123456789_abcdef".into()),
    ))));
    let period = std::time::Duration::from_millis(40);
    let task = tokio::spawn(watch(
        Arc::downgrade(&m),
        CodePattern::GOOGLE,
        clip.clone(),
        period,
    ));
    shows(&m, |v| has(v, "Paste the code:")).await;
    assert!(m.address_shown());
    tokio::time::sleep(period * 5).await;
    assert!(!holds("BeforeTheStep"));
    clip.copy("correct horse battery staple");
    tokio::time::sleep(period * 5).await;
    assert!(!holds("correct horse"));
    clip.copy("4/0AbCdEfGhIjKlMnOpQrStUvWxYz-0123456789");
    let view = shows(&m, |v| {
        has(
            v,
            "Paste the code: 4/0AbCdEfGhIjKlMnOpQrStUvWxYz-0123456789",
        )
    })
    .await;
    // No Enter: the program is still on its prompt, and the code is
    // written once.
    tokio::time::sleep(period * 5).await;
    assert!(view.running && !holds("taken:"));
    assert!(!holds("4/0AbCdEfGhIjKlMnOpQrStUvWxYz-01234567894/0"));
    // The mirror dropped (the step ended): the watch ends.
    m.stop();
    drop(m);
    tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .expect("the watch ends with the mirror")
        .expect("no panic");
}

/// Needs Node on the PATH: a program that pages its own output under 25
/// rows. In the mirror's pseudo-terminal (its own rows, whatever height
/// the step shows) it writes everything: the prompt is on the screen with
/// the cursor, a paste is written there, and Shift with an arrow reaches
/// it. Told a short terminal, the same program pages: what the step
/// could then never show.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs Node"]
async fn a_program_that_pages_a_short_terminal_writes_everything_in_the_mirror() {
    use cs_agent::cli::mirror::{MirrorInput, ROWS};
    use cs_agent::cli::pty::Arrow;
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_pager.mjs");
    let spawn = Spawn {
        program: "node".into(),
        args: vec![script.into_os_string()],
        env: std::env::vars_os().collect(),
        cwd: std::env::temp_dir(),
        stdin: None,
    };
    let paged = |v: &MirrorView| v.lines.iter().any(|l| l.contains("of 25 lines"));
    // The size the step tells: its columns, and the block's rows.
    const { assert!(ROWS >= 40) };
    let m = Mirror::start(&spawn, SPEC, Some((100, ROWS)), None)
        .await
        .expect("node starts in a pseudo-terminal");
    let view = shows(&m, |v| has(v, "Paste the code:")).await;
    assert!(!paged(&view), "the program wrote everything");
    assert!(has(&view, "line 24"));
    let (row, col) = view.cursor.expect("the cursor is shown");
    assert_eq!(view.lines[usize::from(row)], "Paste the code:");
    assert_eq!(col, 16);
    m.input(MirrorInput::Paste("4/0Abc-dEf_123".into()))
        .await
        .expect("paste");
    shows(&m, |v| has(v, "Paste the code: 4/0Abc-dEf_123")).await;
    m.input(MirrorInput::Key(Key::Modified {
        arrow: Arrow::Up,
        shift: true,
        alt: false,
        ctrl: false,
    }))
    .await
    .expect("Shift+Up");
    shows(&m, |v| has(v, "key: shift-up")).await;
    m.input(MirrorInput::Key(Key::Modified {
        arrow: Arrow::Down,
        shift: true,
        alt: false,
        ctrl: false,
    }))
    .await
    .expect("Shift+Down");
    shows(&m, |v| has(v, "key: shift-down")).await;
    m.stop();

    // The same program in sixteen rows pages its output.
    let short = Mirror::start(&spawn, SPEC, Some((100, 16)), None)
        .await
        .expect("node starts in a pseudo-terminal");
    let view = shows(&short, paged).await;
    assert!(!has(&view, "Paste the code:"));
    short.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_coloured_screen_is_mirrored_with_its_runs() {
    use cs_agent::cli::screen::{Color, Style, StyleRun};
    let m = mirror("colours", SPEC).await;
    let view = shows(&m, |v| has(v, "ready")).await;
    assert_eq!(view.styles.len(), view.lines.len());
    let runs = |line: &str| -> Vec<StyleRun> {
        let row = view
            .lines
            .iter()
            .position(|l| l == line)
            .unwrap_or_else(|| panic!("no row {line:?}"));
        view.styles[row].clone()
    };
    let run = |len: u16, style: Style| StyleRun { len, style };
    let fg = |fg: Color| Style {
        fg,
        ..Style::default()
    };
    assert_eq!(
        runs("red.plain.bold"),
        [
            run(3, fg(Color::Ansi(1))),
            run(7, Style::default()),
            run(
                4,
                Style {
                    bold: true,
                    ..Style::default()
                }
            ),
        ]
    );
    assert_eq!(runs("cube"), [run(4, fg(Color::Rgb(255, 0, 0)))]);
    assert_eq!(
        runs("inverse"),
        [run(
            7,
            Style {
                inverse: true,
                ..Style::default()
            }
        )]
    );
    // The sequence written in two pieces is one colour.
    assert_eq!(runs("true"), [run(4, fg(Color::Rgb(10, 200, 90)))]);
    assert!(runs("ready").is_empty());
    m.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mirror_that_cannot_start_is_an_error() {
    let mut spawn = fake("signin");
    spawn.program = std::env::temp_dir().join("cs-pty-test-no-such-program");
    let error = Mirror::start(&spawn, SPEC, None, None)
        .await
        .expect_err("nothing to start");
    assert!(matches!(error, PtyError::Start { .. }), "{error:?}");
}
