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

//! A vendor CLI's own sign-in, run by the app on the user's click: the
//! program runs hidden with piped stdio, the app reads what it prints,
//! opens the sign-in link it shows (only an `https` link whose host is on
//! the vendor's list below), shows the one-time code it prints, and writes
//! to its stdin the code the vendor's page gave the user. The app never
//! types a credential and never reads the vendor's credential files.
//!
//! What the program prints is data: a link outside the list is not opened,
//! and an output the table does not recognise leads to the manual way (the
//! command to type in a terminal). Nothing read from the program or typed
//! for it is logged: it may hold a one-time code or an account name.
//!
//! The commands, hosts and prompts below were read on the installed
//! programs with piped stdio and an empty configuration folder
//! (2026-12-04: Claude Code 2.1.336, Codex 0.174.0, Antigravity CLI
//! 1.5.24); see `docs/decisions/assistant-and-brains.md`.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::install::Vendor;
use super::process::{self, Spawn};
use cs_engine::children::ChildRegistry;
use cs_lang::{Lang, tr};

/// How one vendor's program signs in without a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignInSpec {
    /// The program's own sign-in command (its arguments).
    pub args: &'static [&'static str],
    /// The hosts its sign-in link may have. Anything else is not opened.
    pub hosts: &'static [&'static str],
    /// What the program prints when it waits on stdin for the code its
    /// page gave the user (the program's own words, matched without case:
    /// a protocol marker, not a text of ours).
    pub code_prompts: &'static [&'static str],
    /// It prints a one-time code the user types on the page.
    pub device_code: bool,
    /// It opens the browser itself: the app does not open the link again.
    pub opens_browser: bool,
}

/// How a sign-in method is carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The app runs the program's command and reads it ([`SignIn`]): the
    /// command was seen to work with piped stdio.
    Here(SignInSpec),
    /// The user runs the program with these arguments in a terminal: no
    /// command of it was verified to work without one.
    Terminal(&'static [&'static str]),
    /// Not a sign-in to the program: a key the user enters in the app's
    /// own settings (never on the stage).
    Settings,
}

/// One sign-in method a vendor's program offers, named as its own screen
/// or help names it.
#[derive(Clone, Copy)]
pub struct Method {
    pub id: &'static str,
    pub label: fn(Lang) -> String,
    pub way: Way,
}

/// The vendor's sign-in methods, in the order its program shows them.
/// Empty: a program the app knows no sign-in of.
pub fn methods(vendor: Vendor) -> Vec<Method> {
    match vendor {
        // `claude auth login --help`: `--claudeai` (the default),
        // `--console`, `--sso`. Only the default was run.
        Vendor::Claude => vec![
            Method {
                id: "subscription",
                label: |l| tr!(l, choose_brain::METHOD_CLAUDE_SUBSCRIPTION),
                way: Way::Here(SignInSpec {
                    args: &["auth", "login"],
                    hosts: &["claude.ai"],
                    code_prompts: &["paste code here"],
                    device_code: false,
                    opens_browser: true,
                }),
            },
            Method {
                id: "console",
                label: |l| tr!(l, choose_brain::METHOD_CLAUDE_CONSOLE),
                way: Way::Terminal(&["auth", "login", "--console"]),
            },
            Method {
                id: "sso",
                label: |l| tr!(l, choose_brain::METHOD_CLAUDE_SSO),
                way: Way::Terminal(&["auth", "login", "--sso"]),
            },
        ],
        // Its first screen's three choices. The first (`codex login`)
        // answers on a local port from the browser and was not run: the
        // terminal. The second is `--device-auth`, run. The third is an
        // API key or another provider: the app's own provider settings.
        Vendor::Codex => vec![
            Method {
                id: "chatgpt",
                label: |l| tr!(l, choose_brain::METHOD_CODEX_CHATGPT),
                way: Way::Terminal(&["login"]),
            },
            Method {
                id: "device",
                label: |l| tr!(l, choose_brain::METHOD_CODEX_DEVICE),
                way: Way::Here(SignInSpec {
                    args: &["login", "--device-auth"],
                    hosts: &["auth.openai.com"],
                    code_prompts: &[],
                    device_code: true,
                    opens_browser: false,
                }),
            },
            Method {
                id: "other",
                label: |l| tr!(l, choose_brain::METHOD_CODEX_OTHER),
                way: Way::Settings,
            },
        ],
        // Its first screen's two choices. `acp --login` is the Google
        // sign-in; the Cloud project has no command in the help: the
        // program's own screen, in a terminal.
        Vendor::Agy => vec![
            Method {
                id: "google",
                label: |l| tr!(l, choose_brain::METHOD_AGY_GOOGLE),
                way: Way::Here(SignInSpec {
                    args: &["acp", "--login"],
                    hosts: &["accounts.google.com"],
                    code_prompts: &["paste the authorization code"],
                    device_code: false,
                    opens_browser: false,
                }),
            },
            Method {
                id: "cloud",
                label: |l| tr!(l, choose_brain::METHOD_AGY_CLOUD),
                way: Way::Terminal(&[]),
            },
        ],
        _ => Vec::new(),
    }
}

/// The vendor's own sign-in screen, run in a pseudo-terminal and mirrored
/// on the stage ([`super::mirror`]): which invocation of the program shows
/// it, and which links on that screen the app may open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSpec {
    /// The arguments that show the program's sign-in screen (none: the
    /// bare program).
    pub args: &'static [&'static str],
    /// The hosts a sign-in link on that screen may have.
    pub hosts: &'static [&'static str],
    /// The program opens the browser itself: the app offers the link's
    /// button and never opens the page on its own (it would open twice).
    pub opens_browser: bool,
    /// The shape of the code the vendor's page gives the user to paste
    /// on that screen, when it is established. With one, a text of that
    /// shape copied while the screen shows its sign-in address is pasted
    /// for the user ([`super::code_watch`]); without one, never.
    pub code: Option<CodePattern>,
    /// The screen is the program's own setup (which provider it talks to,
    /// signed in or with its key), not the sign-in to one account: the
    /// step says "set up" and asks the user to close the window when done.
    pub setup: bool,
}

/// The shape of a sign-in code: a fixed prefix, then characters of the
/// URL-safe alphabet (letters, digits, `-`, `_`), the whole within length
/// bounds. Language-neutral: no word of the page or of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodePattern {
    pub prefix: &'static str,
    /// The fewest characters after the prefix.
    pub min_rest: usize,
    /// The longest code, prefix included, in bytes.
    pub max_len: usize,
}

impl CodePattern {
    /// A Google OAuth authorization code. Google's documentation gives
    /// the size ("Authorization codes: 256 bytes" at most,
    /// <https://developers.google.com/identity/protocols/oauth2>, "Token
    /// size") and one example, `4/P7q7W91a-oMsCeLvIaQm6bTrgtp7`
    /// (<https://developers.google.com/identity/protocols/oauth2/native-app>,
    /// the token request of step 5): the `4/` prefix, then letters, digits
    /// and a hyphen. The alphabet taken is the URL-safe one (the example's
    /// characters and `_`); the lower bound of 20 characters after the
    /// prefix is ours, under the example's 28, so that a short text that
    /// happens to start with `4/` is not a code.
    pub const GOOGLE: Self = Self {
        prefix: "4/",
        min_rest: 20,
        max_len: 256,
    };

    /// Whether `text` is, whole, a code of this shape.
    pub fn matches(&self, text: &str) -> bool {
        text.len() <= self.max_len
            && text.strip_prefix(self.prefix).is_some_and(|rest| {
                rest.len() >= self.min_rest
                    && rest
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
    }
}

/// The sign-in screen of `vendor`'s program. `None`: a program the app
/// knows no sign-in of.
///
/// None of these screens was run in the app's pseudo-terminal (see the
/// decision entry): the invocations are the ones the user saw in a
/// terminal (Codex, Antigravity CLI) and the one the help names (Claude
/// Code). Whether the bare programs open the browser themselves was not
/// measured either, so the table says they do: a page is then never opened
/// twice, and the step's button opens it when the program did not.
pub fn terminal(vendor: Vendor) -> Option<TerminalSpec> {
    match vendor {
        // `claude auth login` (its help; the piped run above opened the
        // browser itself).
        // No code shape: the one its page gives was not established from
        // a document or from this repository.
        Vendor::Claude => Some(TerminalSpec {
            args: &["auth", "login"],
            hosts: &["claude.ai"],
            opens_browser: true,
            code: None,
            setup: false,
        }),
        // The bare program, signed out: "Sign in with ChatGPT", "Sign in
        // with Device Code", "Sign in another way".
        // No code shape: its browser sign-in answers on a local port, and
        // the device code is typed on the vendor's page, not here.
        Vendor::Codex => Some(TerminalSpec {
            args: &[],
            hosts: &["auth.openai.com"],
            opens_browser: true,
            code: None,
            setup: false,
        }),
        // The bare program, signed out: "Google OAuth", "Use a Google
        // Cloud project".
        // Its Google sign-in asks for the authorization code of the page
        // (`code_prompts` of the method above).
        Vendor::Agy => Some(TerminalSpec {
            args: &[],
            hosts: &["accounts.google.com"],
            opens_browser: true,
            code: Some(CodePattern::GOOGLE),
            setup: false,
        }),
        // `opencode auth login` (its `--help`, 2.5.1: "connect an
        // integration", an optional target, `--method`, `--answer`), with
        // `--standalone` so that no background service outlives the
        // window (see `StatusCheck::OPENCODE`): with no target, its own
        // list of providers, then each provider's way
        // (a browser sign-in, a device code, a key typed on the screen).
        // The hosts are the two whose sign-in pages its providers named
        // in its documentation (OpenCode Zen, GitHub Copilot's device
        // page); a link elsewhere is shown, never opened. Not run in the
        // app's pseudo-terminal (see the decision entry).
        Vendor::Opencode => Some(TerminalSpec {
            args: &["auth", "login", "--standalone"],
            hosts: &["opencode.ai", "github.com"],
            opens_browser: true,
            code: None,
            setup: true,
        }),
        _ => None,
    }
}

/// How the app asks a program that is not one of its brains whether it is
/// signed in: a command that answers without a prompt and without opening
/// anything. (A brain's state is read by `discover`.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusCheck {
    pub args: &'static [&'static str],
    pub reading: Reading,
}

/// How a [`StatusCheck`]'s output is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// Exit 0: signed in. A failure that prints this (the program's own
    /// words, matched without case): signed out. Any other failure says
    /// nothing about the sign-in.
    SignedOutSays(&'static str),
    /// Exit 0 and a JSON array on the standard output: signed in when it
    /// holds an entry. Only the count is read: the entries (which name
    /// accounts) are never kept nor logged.
    JsonList,
}

/// What a [`StatusCheck`] said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedIn {
    Yes,
    No,
    /// The command failed for another reason (no network, a new version's
    /// other words): nothing is concluded.
    Unknown,
}

impl StatusCheck {
    /// `agy usage --json`, 1.5.24: a JSON quota and exit 0 when signed in;
    /// exit 1 and this sentence when signed out. Discovery reads the
    /// brain's state with it too.
    pub const AGY: Self = Self {
        args: &["usage", "--json"],
        reading: Reading::SignedOutSays("please sign in"),
    };

    /// `opencode auth list --format json`, 2.5.1 (its `--help`: "list
    /// integrations and credentials"): exit 0 and `[]` with nothing
    /// connected. `--standalone` ("run with a private server instead of
    /// the background service"): the bare command starts opencode's
    /// background service, which would outlive the check; with it the
    /// check left no process on Windows (counted before and after).
    pub const OPENCODE: Self = Self {
        args: &["auth", "list", "--standalone", "--format", "json"],
        reading: Reading::JsonList,
    };

    /// `None`: a program whose state discovery reads with a command of its
    /// own, or one with no such command.
    pub fn of(vendor: Vendor) -> Option<Self> {
        match vendor {
            Vendor::Agy => Some(Self::AGY),
            Vendor::Opencode => Some(Self::OPENCODE),
            _ => None,
        }
    }

    pub fn read(&self, exit: Option<i32>, stdout: &str, stderr: &str) -> SignedIn {
        match self.reading {
            Reading::SignedOutSays(words) => {
                let says_out = |s: &str| s.to_ascii_lowercase().contains(words);
                match exit {
                    Some(0) => SignedIn::Yes,
                    Some(_) if says_out(stderr) || says_out(stdout) => SignedIn::No,
                    _ => SignedIn::Unknown,
                }
            }
            Reading::JsonList => match (
                exit,
                serde_json::from_str::<serde_json::Value>(stdout.trim()),
            ) {
                (Some(0), Ok(serde_json::Value::Array(entries))) if entries.is_empty() => {
                    SignedIn::No
                }
                (Some(0), Ok(serde_json::Value::Array(_))) => SignedIn::Yes,
                _ => SignedIn::Unknown,
            },
        }
    }
}

/// The method `id` of `vendor`.
pub fn method(vendor: Vendor, id: &str) -> Option<Method> {
    methods(vendor).into_iter().find(|m| m.id == id)
}

/// The most output kept of a sign-in: a link, a code and a prompt are a few
/// hundred bytes; a program that writes more than this is not one the
/// table describes.
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// The longest code the user may send to the program.
const MAX_CODE_CHARS: usize = 4096;

/// `text` without terminal escape sequences (colours, cursor moves, window
/// titles) and control characters; a carriage return ends a line.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => match it.next() {
                // CSI: parameters, then one final byte.
                Some('[') => {
                    for c in it.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(c) = it.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            it.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' | '\n' => out.push('\n'),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Every `http(s)` address in `text`, as written.
fn urls(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || "\"'<>`".contains(c))
            .unwrap_or(tail.len());
        let word = tail[..end].trim_end_matches(['.', ',', ';', ':', ')', ']']);
        if word.starts_with("https://") || word.starts_with("http://") {
            out.push(word);
        }
        rest = &tail[end.max(4)..];
    }
    out
}

/// `link` when the app may open it: `https`, no user or port, and a host
/// that is exactly one of `hosts` (a sub-domain or a longer name that
/// merely contains one is refused).
pub fn allowed_link(link: &str, hosts: &[&str]) -> Option<url::Url> {
    let u = url::Url::parse(link).ok()?;
    let host = u.host_str()?;
    (u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.port().is_none()
        && hosts.contains(&host))
    .then_some(u)
}

/// A one-time code as the device flows print it, alone on its line:
/// groups of capitals and digits joined by dashes.
fn device_code(text: &str) -> Option<String> {
    text.lines().map(str::trim).find_map(|l| {
        let groups: Vec<&str> = l.split('-').collect();
        let ok = (2..=4).contains(&groups.len())
            && groups.iter().all(|g| {
                (3..=8).contains(&g.len())
                    && g.chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            });
        ok.then(|| l.to_string())
    })
}

/// What a sign-in shows now. Its `Debug` hides the link's query and the
/// code: neither may reach a log.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SignInView {
    /// The process is still running.
    pub running: bool,
    /// It ended by itself with a zero exit code.
    pub succeeded: bool,
    /// The sign-in link, allowed by the vendor's list.
    pub link: Option<String>,
    /// The program showed a link, none of which is on the list.
    pub refused_link: bool,
    /// The one-time code to type on the vendor's page.
    pub code: Option<String>,
    /// The program waits on stdin for the code its page gives.
    pub wants_code: bool,
}

impl std::fmt::Debug for SignInView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInView")
            .field("running", &self.running)
            .field("succeeded", &self.succeeded)
            .field("link", &self.link.is_some())
            .field("refused_link", &self.refused_link)
            .field("code", &self.code.is_some())
            .field("wants_code", &self.wants_code)
            .finish()
    }
}

/// What the program printed so far, read by the vendor's table.
#[derive(Default)]
pub struct Screen {
    raw: Vec<u8>,
}

impl Screen {
    /// Adds output; past the bound the rest is dropped.
    pub fn feed(&mut self, bytes: &[u8]) {
        let room = MAX_OUTPUT_BYTES.saturating_sub(self.raw.len());
        self.raw.extend_from_slice(&bytes[..bytes.len().min(room)]);
    }

    pub fn view(&self, spec: &SignInSpec) -> SignInView {
        let text = strip_ansi(&String::from_utf8_lossy(&self.raw));
        let all = urls(&text);
        let link = all
            .iter()
            .find_map(|u| allowed_link(u, spec.hosts))
            .map(String::from);
        let lower = text.to_ascii_lowercase();
        SignInView {
            running: false,
            succeeded: false,
            refused_link: link.is_none() && !all.is_empty(),
            // A code is only read once the link it goes with is known.
            code: link
                .as_ref()
                .filter(|_| spec.device_code)
                .and_then(|_| device_code(&text)),
            wants_code: link.is_some() && spec.code_prompts.iter().any(|p| lower.contains(p)),
            link,
        }
    }
}

/// Why a code was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignInError {
    #[error("the sign-in is not running")]
    NotRunning,
    #[error("the sign-in does not wait for a code")]
    NoCodeExpected,
    #[error("not a code")]
    InvalidCode,
}

struct Shared {
    screen: Screen,
    /// `Some(success)` once the process ended.
    ended: Option<bool>,
}

/// One running sign-in. Dropped or cancelled, the process and everything
/// it started are killed, which closes its stdin.
pub struct SignIn {
    spec: SignInSpec,
    shared: Arc<Mutex<Shared>>,
    input: mpsc::UnboundedSender<String>,
    cancel: CancellationToken,
}

impl SignIn {
    /// Starts `spawn` (the vendor's program with `spec.args`, its whole
    /// environment given). Must be called on a Tokio runtime.
    pub fn start(
        spawn: Spawn,
        spec: SignInSpec,
        registry: Option<Arc<ChildRegistry>>,
        timeout: Duration,
    ) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            screen: Screen::default(),
            ended: None,
        }));
        let (input, rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let (state, stop) = (shared.clone(), cancel.clone());
        tokio::spawn(async move {
            let on_output = |bytes: &[u8]| {
                lock(&state).screen.feed(bytes);
            };
            let result = process::interact(
                &spawn,
                registry.as_ref(),
                "cli-sign-in",
                on_output,
                rx,
                &stop,
                timeout,
            )
            .await;
            // The exit code only: the output may hold a code or an account.
            match &result {
                Ok(code) => log::info!("cli sign-in: the program ended (exit {code:?})"),
                Err(e) => log::info!("cli sign-in: stopped ({})", kind_of(e)),
            }
            lock(&state).ended = Some(matches!(result, Ok(Some(0))));
        });
        Self {
            spec,
            shared,
            input,
            cancel,
        }
    }

    pub fn spec(&self) -> &SignInSpec {
        &self.spec
    }

    pub fn view(&self) -> SignInView {
        let g = lock(&self.shared);
        let mut v = g.screen.view(&self.spec);
        v.running = g.ended.is_none();
        v.succeeded = g.ended == Some(true);
        v
    }

    /// Writes the code the vendor's page gave the user to the program's
    /// stdin, followed by a newline. Only while the program runs and shows
    /// its prompt; the code is one line, never logged nor kept.
    pub fn send_code(&self, code: &str) -> Result<(), SignInError> {
        let code = code.trim();
        if code.is_empty()
            || code.chars().count() > MAX_CODE_CHARS
            || code.chars().any(char::is_control)
        {
            return Err(SignInError::InvalidCode);
        }
        let v = self.view();
        if !v.running {
            return Err(SignInError::NotRunning);
        }
        if !v.wants_code {
            return Err(SignInError::NoCodeExpected);
        }
        self.input
            .send(code.to_string())
            .map_err(|_| SignInError::NotRunning)
    }

    /// Stops it: the process group is killed.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// The state survives a panic of the reader: it holds plain data.
fn lock(m: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An error's kind, without its message (which may quote the output).
fn kind_of(e: &crate::provider::ProviderError) -> &'static str {
    use crate::provider::ProviderError as E;
    match e {
        E::Cancelled => "cancelled",
        E::Timeout(_) => "timeout",
        E::CliNotFound { .. } => "program not found",
        _ => "error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: SignInSpec = SignInSpec {
        args: &["login"],
        hosts: &["login.example.org"],
        code_prompts: &["paste code here"],
        device_code: true,
        opens_browser: false,
    };

    fn view(spec: &SignInSpec, output: &str) -> SignInView {
        let mut s = Screen::default();
        s.feed(output.as_bytes());
        s.view(spec)
    }

    #[test]
    fn only_an_https_link_on_the_vendors_list_is_taken() {
        let ok = |l: &str| allowed_link(l, TEST.hosts).is_some();
        assert!(ok("https://login.example.org/oauth?state=abc"));
        assert!(!ok("http://login.example.org/oauth"), "not https");
        assert!(!ok("https://example.org/oauth"), "another host");
        assert!(!ok("https://login.example.org.evil.example/oauth"));
        assert!(!ok("https://evil-login.example.org/oauth"));
        assert!(!ok("https://sub.login.example.org/oauth"), "a sub-domain");
        assert!(!ok("https://login.example.org@evil.example/oauth"));
        assert!(!ok("https://user:pw@login.example.org/oauth"));
        assert!(!ok("https://login.example.org:8443/oauth"), "a port");
        assert!(!ok("file:///etc/passwd"));
        assert!(!ok("javascript:alert(1)"));
        // The host is compared as the URL parser reads it.
        assert!(ok("https://LOGIN.EXAMPLE.ORG/oauth"));
    }

    #[test]
    fn a_link_in_coloured_output_is_found_and_other_links_are_refused() {
        let v = view(
            &TEST,
            "\u{1b}[90mWelcome\u{1b}[0m\r\n1. Open this link\r\n   \
             \u{1b}[94mhttps://login.example.org/device\u{1b}[0m\r\n\r\n2. Enter this code\r\n   \
             \u{1b}[94mAB12-CD345\u{1b}[0m\r\n",
        );
        assert_eq!(v.link.as_deref(), Some("https://login.example.org/device"));
        assert_eq!(v.code.as_deref(), Some("AB12-CD345"));
        assert!(!v.wants_code && !v.refused_link);

        // A link elsewhere: nothing to open, and no code read with it.
        let v = view(
            &TEST,
            "Visit https://evil.example/login now\nAB12-CD345\nPaste code here > ",
        );
        assert_eq!(v.link, None);
        assert!(v.refused_link);
        assert_eq!(v.code, None);
        assert!(!v.wants_code, "no prompt honoured without a known link");

        // The first allowed link wins over one that is not.
        let v = view(
            &TEST,
            "See http://login.example.org/x and https://login.example.org/y.",
        );
        assert_eq!(v.link.as_deref(), Some("https://login.example.org/y"));

        // Nothing recognised.
        let v = view(&TEST, "Select login method:\n> 1. One\n  2. Two\n");
        assert_eq!(v, SignInView::default());
    }

    #[test]
    fn the_prompt_for_a_code_is_seen_without_a_newline() {
        let v = view(
            &TEST,
            "Opening browser\nIf it did not open, visit:\nhttps://login.example.org/a?x=1\nPaste code here if prompted > ",
        );
        assert!(v.wants_code);
        assert_eq!(v.link.as_deref(), Some("https://login.example.org/a?x=1"));
        assert_eq!(v.code, None, "a word of the text is not a code");
    }

    /// What each program printed when started signed out (queries cut,
    /// the one-time code replaced): the table reads them.
    #[test]
    fn the_recorded_outputs_of_the_three_programs_are_read() {
        let here = |vendor, id| match method(vendor, id).unwrap().way {
            Way::Here(spec) => spec,
            other => panic!("{id}: {other:?}"),
        };
        let claude = here(Vendor::Claude, "subscription");
        let v = view(
            &claude,
            "Opening browser to sign in\u{2026}\nIf the browser didn't open, visit:\n\
             https://claude.ai/oauth/authorize?code=true&state=x\nPaste code here if prompted > ",
        );
        assert!(v.link.is_some() && v.wants_code && v.code.is_none());
        assert!(claude.opens_browser);

        let codex = here(Vendor::Codex, "device");
        let v = view(
            &codex,
            "\nWelcome to Codex [v\u{1b}[90m0.174.0\u{1b}[0m]\n\u{1b}[90mOpenAI's command-line coding agent\u{1b}[0m\n\n\
             Follow these steps to sign in with ChatGPT using device code authorization:\n\n\
             1. Open this link in your browser and sign in to your account\n   \
             \u{1b}[94mhttps://auth.openai.com/codex/device\u{1b}[0m\n\n\
             2. Enter this one-time code \u{1b}[90m(expires in 15 minutes)\u{1b}[0m\n   \
             \u{1b}[94mABCD-12345\u{1b}[0m\n\n",
        );
        assert_eq!(
            v.link.as_deref(),
            Some("https://auth.openai.com/codex/device")
        );
        assert_eq!(v.code.as_deref(), Some("ABCD-12345"));
        assert!(!v.wants_code);

        let agy = here(Vendor::Agy, "google");
        let v = view(
            &agy,
            "Open this link in a browser to log in with Google:\n\n  \
             https://accounts.google.com/o/oauth2/auth?access_type=offline&state=x\n\n\
             Then paste the authorization code, or the full URL of the page you land on, and press Enter:\n",
        );
        assert!(v.link.is_some() && v.wants_code && v.code.is_none());
        assert!(methods(Vendor::Grok).is_empty());
        assert!(methods(Vendor::Copilot).is_empty());
    }

    /// The methods are the vendors' own, in their order; one that was not
    /// seen to run without a terminal is never run by the app, and an API
    /// key is never asked for here.
    #[test]
    fn each_vendor_lists_its_methods_in_its_order() {
        let ids = |v| methods(v).iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(ids(Vendor::Codex), ["chatgpt", "device", "other"]);
        assert_eq!(ids(Vendor::Agy), ["google", "cloud"]);
        assert_eq!(ids(Vendor::Claude), ["subscription", "console", "sso"]);
        assert_eq!(
            method(Vendor::Codex, "chatgpt").unwrap().way,
            Way::Terminal(&["login"])
        );
        assert_eq!(method(Vendor::Codex, "other").unwrap().way, Way::Settings);
        for v in [Vendor::Claude, Vendor::Codex, Vendor::Agy] {
            for m in methods(v) {
                assert!(!(m.label)(Lang::English).is_empty());
                if let Way::Here(spec) = m.way {
                    assert!(!spec.hosts.is_empty() && !spec.args.is_empty());
                }
            }
        }
    }

    /// The mirrored screens: an invocation and link hosts per vendor with
    /// sign-in methods, the same hosts as the methods the app runs.
    #[test]
    fn each_vendor_with_methods_declares_its_sign_in_screen() {
        for v in [Vendor::Claude, Vendor::Codex, Vendor::Agy] {
            let t = terminal(v).unwrap();
            assert!(!t.hosts.is_empty());
            for m in methods(v) {
                if let Way::Here(spec) = m.way {
                    assert_eq!(spec.hosts, t.hosts);
                }
            }
        }
        assert_eq!(terminal(Vendor::Codex).unwrap().args, [] as [&str; 0]);
        assert_eq!(terminal(Vendor::Agy).unwrap().args, [] as [&str; 0]);
        assert_eq!(terminal(Vendor::Claude).unwrap().args, ["auth", "login"]);
        assert_eq!(terminal(Vendor::Grok), None);
        assert_eq!(terminal(Vendor::Copilot), None);
    }

    /// The answers recorded from the program, signed in and signed out;
    /// any other failure concludes nothing.
    #[test]
    fn the_status_command_says_signed_in_out_or_nothing() {
        let c = StatusCheck::of(Vendor::Agy).unwrap();
        assert_eq!(c.args, ["usage", "--json"]);
        assert_eq!(
            c.read(Some(0), r#"{"status":"SUCCESS","response":"..."}"#, ""),
            SignedIn::Yes
        );
        assert_eq!(
            c.read(
                Some(1),
                "",
                "Error: Please sign in to view account usage. Launch the CLI without arguments to sign in.\n"
            ),
            SignedIn::No
        );
        assert_eq!(
            c.read(Some(1), "", "Error: network unreachable\n"),
            SignedIn::Unknown
        );
        assert_eq!(c.read(Some(2), "", "unknown subcommand"), SignedIn::Unknown);
        assert_eq!(c.read(None, "", ""), SignedIn::Unknown);
        // The brains' state is read by discovery, not here.
        assert_eq!(StatusCheck::of(Vendor::Claude), None);
        assert_eq!(StatusCheck::of(Vendor::Codex), None);
        assert_eq!(StatusCheck::of(Vendor::Grok), None);
        assert_eq!(StatusCheck::of(Vendor::Copilot), None);
    }

    #[test]
    fn opencode_is_set_up_when_its_list_holds_an_entry() {
        let c = StatusCheck::of(Vendor::Opencode).unwrap();
        assert_eq!(c.read(Some(0), "[]\n", ""), SignedIn::No);
        assert_eq!(c.read(Some(0), r#"[{"id":"opencode"}]"#, ""), SignedIn::Yes);
        // Not a list, a failure, no exit: nothing concluded.
        assert_eq!(
            c.read(Some(0), "No authenticated integrations", ""),
            SignedIn::Unknown
        );
        assert_eq!(c.read(Some(1), "[]", ""), SignedIn::Unknown);
        assert_eq!(c.read(None, "", ""), SignedIn::Unknown);
        // Its terminal is its setup, ended by the user.
        assert!(terminal(Vendor::Opencode).is_some_and(|t| t.setup));
        assert!(terminal(Vendor::Codex).is_some_and(|t| !t.setup));
    }

    #[test]
    fn the_view_s_debug_form_shows_no_link_and_no_code() {
        let v = view(
            &TEST,
            "https://login.example.org/a?state=SECRETSTATE\nAB12-CD345\n",
        );
        let shown = format!("{v:?}");
        assert!(!shown.contains("SECRETSTATE") && !shown.contains("AB12"));
    }

    #[test]
    fn output_past_the_bound_is_dropped() {
        let mut s = Screen::default();
        s.feed(&vec![b'x'; MAX_OUTPUT_BYTES + 10]);
        s.feed(b"\nhttps://login.example.org/late\n");
        assert_eq!(s.view(&TEST).link, None);
    }

    /// A scripted stand-in for a vendor's sign-in: prints a link and a
    /// prompt without a newline, then appends every line it reads from
    /// stdin to `out`, each followed by `|`, and ends at the word `done`.
    fn fake(dir: &std::path::Path, out: &std::path::Path) -> Option<Spawn> {
        // Forward slashes: the path sits in a script's string.
        let out = out.display().to_string().replace('\\', "/");
        #[cfg(windows)]
        let program = {
            let py = super::super::test_python()?;
            super::super::fake_program(
                &py,
                dir,
                "vendor",
                &format!(
                    "import sys\n\
                     sys.stdout.write('Visit:\\nhttps://login.example.org/a?x=1\\nPaste code here > ')\n\
                     sys.stdout.flush()\n\
                     for line in sys.stdin:\n\
                     \x20   open(r'{out}', 'a').write(line.rstrip('\\r\\n') + '|')\n\
                     \x20   if line.strip() == 'done':\n\
                     \x20       sys.exit(0)\n\
                     import time\ntime.sleep(60)\n"
                ),
            )
        };
        #[cfg(unix)]
        let program = {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.join("vendor");
            std::fs::write(
                &p,
                format!(
                    "#!/bin/sh\nprintf 'Visit:\\nhttps://login.example.org/a?x=1\\nPaste code here > '\n\
                     while read line; do\n  printf '%s|' \"$line\" >> '{out}'\n  \
                     if [ \"$line\" = done ]; then exit 0; fi\ndone\nsleep 60\n"
                ),
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        let env = std::env::vars_os().collect();
        Some(Spawn {
            program,
            args: vec!["login".into()],
            env,
            cwd: dir.to_path_buf(),
            stdin: None,
        })
    }

    async fn until(what: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..300 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("timed out waiting for {what}");
    }

    #[tokio::test]
    async fn a_code_reaches_stdin_once_with_a_newline_and_cancel_kills_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("received.txt");
        let Some(spawn) = fake(dir.path(), &out) else {
            eprintln!("skipped: no python.exe found");
            return;
        };
        let s = SignIn::start(spawn.clone(), TEST, None, Duration::from_secs(60));
        // Before the prompt shows, a code is refused.
        until("the prompt", || s.view().wants_code).await;
        let v = s.view();
        assert!(v.running);
        assert_eq!(v.link.as_deref(), Some("https://login.example.org/a?x=1"));
        assert_eq!(s.send_code("  "), Err(SignInError::InvalidCode));
        assert_eq!(s.send_code("a\nb"), Err(SignInError::InvalidCode));
        assert_eq!(s.send_code("-x\u{1b}[A"), Err(SignInError::InvalidCode));
        s.send_code("  4/0Ab-cd_EF  ").unwrap();
        until("the code", || out.exists()).await;
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "4/0Ab-cd_EF|");
        s.send_code("done").unwrap();
        until("the end", || !s.view().running).await;
        assert!(s.view().succeeded);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "4/0Ab-cd_EF|done|");
        assert_eq!(s.send_code("late"), Err(SignInError::NotRunning));

        // Cancelled while it waits: the program ends, unsuccessful.
        let s = SignIn::start(spawn, TEST, None, Duration::from_secs(60));
        until("the prompt", || s.view().wants_code).await;
        s.cancel();
        until("the kill", || !s.view().running).await;
        assert!(!s.view().succeeded);
        assert_eq!(s.send_code("late"), Err(SignInError::NotRunning));
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "4/0Ab-cd_EF|done|");
    }
}
