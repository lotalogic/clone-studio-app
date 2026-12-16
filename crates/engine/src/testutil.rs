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

//! A minimal HTTP/1.1 file server for download tests: static routes, Range
//! support and injectable faults. Runs on plain threads so it works with any
//! test runtime.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The interpreter the Python fakes run under: `python3` is a Microsoft
/// Store stub on Windows, where the installers put `python` on the PATH.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// Whether process `pid` still runs: `kill -0` on Unix (a zombie counts,
/// as the tests expect), on Windows a process that has not exited.
pub fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        return crate::children::identity(pid).is_some();
    }
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success())
}

/// Kills `pid` from outside, as a crash would: SIGTERM on Unix, the whole
/// tree on Windows (a fake's Python runs under a batch file there).
pub fn kill(pid: u32) {
    let status = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .status()
    } else {
        std::process::Command::new("kill")
            .arg(pid.to_string())
            .status()
    };
    status.unwrap();
}

/// A program that runs the Python fake `script` with no arguments of its
/// own, for configs that take a program only (the ZONOS server and
/// encoder): the script itself on Unix (its shebang), a batch file running
/// it under [`PYTHON`] on Windows, which cannot run a `.py`. There Python is
/// the batch file's child: a config that tracks its children (a job per
/// child) kills both.
pub fn fake_program(script: &std::path::Path) -> std::path::PathBuf {
    if !cfg!(windows) {
        return script.to_path_buf();
    }
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = std::env::temp_dir().join(format!("cs-engine-fakes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stem = script.file_stem().unwrap().to_string_lossy().into_owned();
    let cmd = dir.join(format!("{stem}.cmd"));
    if !cmd.exists() {
        std::fs::write(
            &cmd,
            format!("@\"{PYTHON}\" \"{}\" %*\r\n", script.display()),
        )
        .unwrap();
    }
    cmd
}

#[derive(Debug, Clone, Copy)]
pub enum Fault {
    /// Send the headers for the full body, then close after this many bytes
    /// (first request only).
    DropAfter(usize),
    /// Answer 200 with the whole body even when a Range is asked.
    IgnoreRange,
    /// Trickle the body out.
    Slow,
}

#[derive(Default)]
struct State {
    routes: HashMap<String, Vec<u8>>,
    faults: HashMap<String, Fault>,
    ranges: HashMap<String, Vec<Option<String>>>,
    hits: usize,
    /// The Authorization header received, per path, in order.
    auth: HashMap<String, Vec<Option<String>>>,
    /// Paths answered with a 302 to another path of this server.
    redirects: HashMap<String, String>,
    /// Paths that need `Authorization: Bearer <token>` (401 without it,
    /// 403 with another token).
    tokens: HashMap<String, String>,
}

pub struct FileServer {
    addr: std::net::SocketAddr,
    state: Arc<Mutex<State>>,
}

impl FileServer {
    pub fn start(routes: Vec<(String, Vec<u8>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State {
            routes: routes.into_iter().collect(),
            ..Default::default()
        }));
        let st = state.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { break };
                let st = st.clone();
                std::thread::spawn(move || {
                    let _ = handle(conn, &st);
                });
            }
        });
        Self { addr, state }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn set_fault(&self, path: &str, fault: Fault) {
        self.state
            .lock()
            .unwrap()
            .faults
            .insert(path.to_string(), fault);
    }

    /// Range headers received for `path`, in order.
    pub fn ranges(&self, path: &str) -> Vec<Option<String>> {
        self.state
            .lock()
            .unwrap()
            .ranges
            .get(path)
            .cloned()
            .unwrap_or_default()
    }

    pub fn hits(&self) -> usize {
        self.state.lock().unwrap().hits
    }

    /// Authorization headers received for `path`, in order.
    pub fn auth(&self, path: &str) -> Vec<Option<String>> {
        self.state
            .lock()
            .unwrap()
            .auth
            .get(path)
            .cloned()
            .unwrap_or_default()
    }

    /// `from` answers 302 to `to` (a path or a full URL).
    pub fn redirect(&self, from: &str, to: &str) {
        self.state
            .lock()
            .unwrap()
            .redirects
            .insert(from.to_string(), to.to_string());
    }

    /// `path` needs `Bearer <token>`.
    pub fn require_token(&self, path: &str, token: &str) {
        self.state
            .lock()
            .unwrap()
            .tokens
            .insert(path.to_string(), token.to_string());
    }
}

fn handle(mut conn: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    let mut reader = BufReader::new(conn.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let mut range = None;
    let mut auth = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.eq_ignore_ascii_case("range") {
                range = Some(v.trim().to_string());
            } else if k.eq_ignore_ascii_case("authorization") {
                auth = Some(v.trim().to_string());
            }
        }
    }
    let (body, fault) = {
        let mut st = state.lock().unwrap();
        st.hits += 1;
        st.ranges
            .entry(path.clone())
            .or_default()
            .push(range.clone());
        st.auth.entry(path.clone()).or_default().push(auth.clone());
        if let Some(want) = st.tokens.get(&path) {
            let status = match &auth {
                None => Some("401 Unauthorized"),
                Some(a) if a != &format!("Bearer {want}") => Some("403 Forbidden"),
                _ => None,
            };
            if let Some(status) = status {
                drop(st);
                write!(
                    conn,
                    "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )?;
                return Ok(());
            }
        }
        if let Some(to) = st.redirects.get(&path).cloned() {
            drop(st);
            write!(
                conn,
                "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
            return Ok(());
        }
        let fault = st.faults.get(&path).copied();
        if let Some(Fault::DropAfter(_)) = fault {
            st.faults.remove(&path);
        }
        (st.routes.get(&path).cloned(), fault)
    };
    let Some(body) = body else {
        conn.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    };
    let start = match (&range, fault) {
        (_, Some(Fault::IgnoreRange)) | (None, _) => None,
        (Some(r), _) => r
            .strip_prefix("bytes=")
            .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok()),
    };
    let (status, slice, extra) = match start {
        Some(s) if s >= body.len() => {
            conn.write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
            return Ok(());
        }
        Some(s) => (
            "206 Partial Content",
            &body[s..],
            format!(
                "Content-Range: bytes {}-{}/{}\r\n",
                s,
                body.len() - 1,
                body.len()
            ),
        ),
        None => ("200 OK", &body[..], String::new()),
    };
    write!(
        conn,
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        slice.len()
    )?;
    match fault {
        Some(Fault::DropAfter(n)) => {
            conn.write_all(&slice[..n.min(slice.len())])?;
            conn.flush()?;
            conn.shutdown(std::net::Shutdown::Both)?;
        }
        Some(Fault::Slow) => {
            for chunk in slice.chunks(16 * 1024) {
                conn.write_all(chunk)?;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        _ => conn.write_all(slice)?,
    }
    Ok(())
}
