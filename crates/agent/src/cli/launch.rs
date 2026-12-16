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

//! What actually runs for a program path. On Windows an npm, pnpm or yarn
//! install is a `.cmd` shim (`claude.cmd` calling `node <package>\cli.js
//! %*`). Rust runs a `.cmd` through `cmd.exe`, whose quoting rules differ
//! from every other program's and which refuses (since Rust 1.77) arguments
//! it cannot quote safely; our command lines hold JSON, TOML strings and
//! empty values. So the shim is read and its target is run directly: the
//! same interpreter and script it would run, with our arguments passed the
//! normal way. Only the plain shape these tools write is accepted (one line
//! `"<program>" <args> %*`, with `%dp0%` / `%~dp0` for the shim's folder and
//! npm's `%_prog%`); anything else in that line (another variable, a pipe,
//! a redirection) is refused rather than guessed. Elsewhere, and for an
//! `.exe`, the program runs as it is.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The program to start and the arguments that go before ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub prefix: Vec<OsString>,
    /// The folder of the interpreter a shim names (node's), for the child's
    /// PATH: the CLI may start `node` itself.
    pub interpreter_dir: Option<PathBuf>,
}

/// Why a shim cannot be run directly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    #[error("{0} could not be read: {1}")]
    Unreadable(String, String),
    #[error(
        "{0} is a batch file Clone Studio cannot run safely; install the program's native version (see its install page)"
    )]
    Unsupported(String),
    #[error("{0} runs {1}, which was not found")]
    Missing(String, String),
}

fn is_batch(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// Resolves `program` (see the module doc). `path_dirs`: where a bare name
/// in a shim (`node`) is looked for.
pub fn resolve(program: &Path, path_dirs: &[PathBuf]) -> Result<Launch, LaunchError> {
    if !cfg!(windows) || !is_batch(program) {
        return Ok(Launch {
            program: program.to_path_buf(),
            prefix: Vec::new(),
            interpreter_dir: None,
        });
    }
    resolve_batch(program, path_dirs, 0)
}

fn resolve_batch(program: &Path, path_dirs: &[PathBuf], depth: u8) -> Result<Launch, LaunchError> {
    let shown = program.display().to_string();
    let bytes = std::fs::read(program)
        .map_err(|e| LaunchError::Unreadable(shown.clone(), e.to_string()))?;
    if bytes.len() > 64 * 1024 {
        return Err(LaunchError::Unsupported(shown));
    }
    let text = String::from_utf8_lossy(&bytes);
    let dir = program.parent().unwrap_or(Path::new("."));
    let line = parse_shim(&text).ok_or_else(|| LaunchError::Unsupported(shown.clone()))?;
    let mut words = Vec::with_capacity(line.len());
    for w in &line {
        words.push(expand(w, dir).ok_or_else(|| LaunchError::Unsupported(shown.clone()))?);
    }
    let (first, rest) = words
        .split_first()
        .ok_or_else(|| LaunchError::Unsupported(shown.clone()))?;
    let target = match first {
        Word::Prog => {
            // npm's shim: `node.exe` beside it, else `node` from PATH.
            let local = dir.join("node.exe");
            if local.is_file() {
                local
            } else {
                super::platform::find_in("node", path_dirs)
                    .ok_or_else(|| LaunchError::Missing(shown.clone(), "node".into()))?
            }
        }
        Word::Text(t) => {
            let p = PathBuf::from(t);
            if p.is_absolute() {
                if !p.is_file() {
                    return Err(LaunchError::Missing(shown, t.clone()));
                }
                p
            } else if !t.contains(['\\', '/']) {
                let name = t.strip_suffix(".exe").unwrap_or(t);
                super::platform::find_in(name, path_dirs)
                    .ok_or_else(|| LaunchError::Missing(shown.clone(), t.clone()))?
            } else {
                return Err(LaunchError::Unsupported(shown));
            }
        }
    };
    let mut prefix: Vec<OsString> = Vec::new();
    for w in rest {
        match w {
            Word::Text(t) => prefix.push(t.into()),
            Word::Prog => return Err(LaunchError::Unsupported(shown)),
        }
    }
    if is_batch(&target) {
        // yarn's global shim calls another shim.
        if depth >= 3 {
            return Err(LaunchError::Unsupported(shown));
        }
        let mut inner = resolve_batch(&target, path_dirs, depth + 1)?;
        inner.prefix.extend(prefix);
        return Ok(inner);
    }
    let interpreter_dir = (!rest.is_empty())
        .then(|| target.parent().map(Path::to_path_buf))
        .flatten();
    Ok(Launch {
        program: target,
        prefix,
        interpreter_dir,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Word {
    /// npm's `%_prog%`.
    Prog,
    Text(String),
}

/// `%dp0%` and `%~dp0` (the shim's folder, with its trailing backslash)
/// replaced; `None` when anything else would be expanded by cmd.
fn expand(word: &str, dir: &Path) -> Option<Word> {
    if word.eq_ignore_ascii_case("%_prog%") {
        return Some(Word::Prog);
    }
    let mut d = dir.display().to_string();
    if !d.ends_with('\\') {
        d.push('\\');
    }
    let mut out = word.to_string();
    for v in ["%dp0%\\", "%~dp0\\", "%dp0%", "%~dp0"] {
        out = replace_ignore_case(&out, v, &d);
    }
    if out.contains(['%', '!', '^', '|', '<', '>', '&', '"']) {
        return None;
    }
    Some(Word::Text(out))
}

fn replace_ignore_case(s: &str, from: &str, to: &str) -> String {
    let low = s.to_ascii_lowercase();
    let from_low = from.to_ascii_lowercase();
    let mut out = String::new();
    let mut i = 0;
    while let Some(at) = low[i..].find(&from_low) {
        out.push_str(&s[i..i + at]);
        out.push_str(to);
        i += at + from.len();
    }
    out.push_str(&s[i..]);
    out
}

/// The words of the shim's command line, before `%*`: the last line
/// holding `%*`, its last `&`-separated command (outside quotes), split on
/// spaces with double quotes grouping. `None` for any other shape.
fn parse_shim(text: &str) -> Option<Vec<String>> {
    let line = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.contains("%*"))?;
    // The last command of the line, split on `&` outside quotes.
    let mut start = 0;
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '&' if !quoted => start = i + 1,
            _ => {}
        }
    }
    if quoted {
        return None;
    }
    let cmd = line[start..].trim().trim_start_matches('@').trim();
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut had = false;
    for c in cmd.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                had = true;
            }
            c if c.is_whitespace() && !in_q => {
                if had {
                    words.push(std::mem::take(&mut cur));
                    had = false;
                }
            }
            c => {
                cur.push(c);
                had = true;
            }
        }
    }
    if had {
        words.push(cur);
    }
    if words.pop()? != "%*" || words.is_empty() {
        return None;
    }
    // A redirection or a pipe outside quotes was split into words of its
    // own; any word still holding one is refused by `expand`.
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// npm's cmd-shim output (npm 10/11), as written for `codex`.
    const NPM_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";

    #[test]
    fn the_npm_shim_is_read() {
        assert_eq!(
            parse_shim(NPM_SHIM).unwrap(),
            [
                "%_prog%",
                "%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js"
            ]
        );
        let dir = Path::new(r"C:\Users\u\AppData\Roaming\npm");
        assert_eq!(
            expand("%dp0%\\node_modules\\x.js", dir),
            Some(Word::Text(
                r"C:\Users\u\AppData\Roaming\npm\node_modules\x.js".into()
            ))
        );
        assert_eq!(expand("%_prog%", dir), Some(Word::Prog));
    }

    #[test]
    fn other_shapes_are_refused() {
        for s in [
            "@echo off\r\nnode cli.js\r\n",
            "@\"%~dp0\\node.exe\" \"%~dp0\\x.js\" %* | more\r\n",
            "@\"%~dp0\\node.exe\" \"%~dp0\\x.js\r\n %*",
            "%*\r\n",
        ] {
            assert!(
                parse_shim(s).is_none()
                    || parse_shim(s)
                        .unwrap()
                        .iter()
                        .any(|w| expand(w, Path::new(r"C:\x")).is_none()),
                "{s:?}"
            );
        }
        // Another variable would be expanded by cmd: refused.
        assert_eq!(expand("%APPDATA%\\x.js", Path::new(r"C:\x")), None);
        assert_eq!(expand("a>b", Path::new(r"C:\x")), None);
    }

    #[test]
    fn a_pnpm_style_shim() {
        let s = "@SETLOCAL\r\n@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\" \"%~dp0\\..\\pkg\\cli.js\" %*\r\n) ELSE (\r\n  @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node \"%~dp0\\..\\pkg\\cli.js\" %*\r\n)\r\n";
        // The last line with `%*` is the fallback: `node` from PATH.
        assert_eq!(parse_shim(s).unwrap(), ["node", "%~dp0\\..\\pkg\\cli.js"]);
    }

    #[test]
    fn not_a_batch_file_runs_as_it_is() {
        let l = resolve(Path::new("/usr/local/bin/codex"), &[]).unwrap();
        assert_eq!(l.program, Path::new("/usr/local/bin/codex"));
        assert!(l.prefix.is_empty());
    }

    /// A real npm-shaped install on disk: node beside the shim, and from
    /// PATH when it is not.
    #[cfg(windows)]
    #[test]
    fn a_shim_resolves_to_node_and_its_script() {
        let d = tempfile::tempdir().unwrap();
        let npm = d.path().join("npm");
        std::fs::create_dir_all(npm.join(r"node_modules\@openai\codex\bin")).unwrap();
        std::fs::write(npm.join("codex.cmd"), NPM_SHIM).unwrap();
        let node_dir = d.path().join("node");
        std::fs::create_dir_all(&node_dir).unwrap();
        std::fs::write(node_dir.join("node.exe"), "").unwrap();
        let l = resolve(&npm.join("codex.cmd"), std::slice::from_ref(&node_dir)).unwrap();
        assert_eq!(l.program, node_dir.join("node.exe"));
        assert_eq!(
            l.prefix,
            [npm.join(r"node_modules\@openai\codex\bin\codex.js")
                .into_os_string()]
        );
        assert_eq!(l.interpreter_dir.as_deref(), Some(node_dir.as_path()));
        std::fs::write(npm.join("node.exe"), "").unwrap();
        assert_eq!(
            resolve(&npm.join("codex.cmd"), &[node_dir])
                .unwrap()
                .program,
            npm.join("node.exe")
        );
        std::fs::remove_file(npm.join("node.exe")).unwrap();
        assert!(matches!(
            resolve(&npm.join("codex.cmd"), &[]),
            Err(LaunchError::Missing(..))
        ));
        // A chained shim (yarn) and an absolute program with arguments.
        std::fs::write(
            d.path().join("outer.cmd"),
            format!("@\"{}\" %*\r\n", npm.join("codex.cmd").display()),
        )
        .unwrap();
        let py = d.path().join("py.exe");
        std::fs::write(&py, "").unwrap();
        std::fs::write(
            d.path().join("abs.cmd"),
            format!(
                "@\"{}\" -I \"C:\\a b\\x.py\" claude 9.9.9 %*\r\n",
                py.display()
            ),
        )
        .unwrap();
        let l = resolve(&d.path().join("abs.cmd"), &[]).unwrap();
        assert_eq!(l.program, py);
        assert_eq!(
            l.prefix,
            ["-I", r"C:\a b\x.py", "claude", "9.9.9"].map(OsString::from)
        );
        let node_dir = d.path().join("node");
        let l = resolve(&d.path().join("outer.cmd"), std::slice::from_ref(&node_dir)).unwrap();
        assert_eq!(l.program, node_dir.join("node.exe"));
    }
}
