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

//! A sign-in code copied in the browser, put on the mirrored program's
//! prompt without a paste by the user.
//!
//! The rule is narrow on purpose, so that a password copied from a
//! password manager can never reach a program:
//!
//! - the clipboard's *change counter* is looked at, never its content,
//!   until the sign-in step is **armed** (its program runs and has shown
//!   its sign-in address); what the clipboard held before that is never
//!   read;
//! - a change is read once, and only its text; content the system marks
//!   as sensitive is reported by the source as [`Clip::Concealed`] and
//!   never read;
//! - the text is used only when it has the shape the vendor's sign-in
//!   declares ([`CodePattern`]); a vendor without a declared shape gets
//!   no automatic paste at all;
//! - it goes to the program as a paste, without Enter, once per change.
//!
//! Nothing here is logged or kept: the `Debug` of these types prints no
//! content.

use std::sync::{Arc, Weak};
use std::time::Duration;

use super::mirror::{Mirror, MirrorInput};
use super::signin::CodePattern;

/// What the clipboard holds, as far as this module may know.
#[derive(Clone, PartialEq, Eq)]
pub enum Clip {
    /// Plain text, at most [`MAX_CLIP_CHARS`] characters (a source gives
    /// [`Clip::Other`] for a longer one: it is no code).
    Text(String),
    /// The system or the program that copied marks it as not to be
    /// monitored: its content was not read.
    Concealed,
    /// No text, a longer text, or not readable now.
    Other,
}

impl std::fmt::Debug for Clip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Text(_) => "Text(..)",
            Self::Concealed => "Concealed",
            Self::Other => "Other",
        })
    }
}

/// The longest text a source needs to return: past it, nothing is a code.
pub const MAX_CLIP_CHARS: usize = 512;

/// The system clipboard, as the host reads it.
pub trait ClipboardSource: Send + Sync {
    /// A number that changes each time the clipboard's content does,
    /// read without touching the content. `None`: this platform has none,
    /// and nothing is ever read.
    fn change(&self) -> Option<u64>;
    /// The content now. Called only for a change seen while armed.
    fn read(&self) -> Clip;
}

/// One sign-in step's watch of the clipboard.
#[derive(Debug)]
pub struct CodeWatch {
    pattern: CodePattern,
    /// The change counter last seen: the content it stands for was either
    /// there before the step was armed (never read) or handled already.
    seen: Option<u64>,
}

impl CodeWatch {
    pub fn new(pattern: CodePattern) -> Self {
        Self {
            pattern,
            seen: None,
        }
    }

    /// Looks at the clipboard once. `armed`: the step's program runs and
    /// has shown its sign-in address. Returns the code to paste, when the
    /// clipboard changed since the last look, while armed, to a text of
    /// the declared shape.
    pub fn poll(&mut self, source: &dyn ClipboardSource, armed: bool) -> Option<String> {
        let now = source.change()?;
        let changed = self.seen.is_some_and(|seen| seen != now);
        // Whatever follows, this content is not looked at again; and the
        // first look only takes the counter (the content present then is
        // never used).
        self.seen = Some(now);
        if !armed || !changed {
            return None;
        }
        match source.read() {
            Clip::Text(text) => {
                // What a selection in a page adds around a code.
                let code = text.trim_matches([' ', '\t', '\r', '\n']);
                self.pattern.matches(code).then(|| code.to_string())
            }
            Clip::Concealed | Clip::Other => None,
        }
    }
}

/// How often the change counter is looked at.
pub const PERIOD: Duration = Duration::from_millis(400);

/// Watches the clipboard for `mirror`'s step until the mirror is dropped
/// or its program ends, and pastes a code of the declared shape into it.
/// Holds no reference to the mirror between two looks, so that stopping
/// the sign-in (which drops it) ends the watch. `period`: [`PERIOD`].
pub async fn watch(
    mirror: Weak<Mirror>,
    pattern: CodePattern,
    source: Arc<dyn ClipboardSource>,
    period: Duration,
) {
    let mut state = CodeWatch::new(pattern);
    loop {
        let Some(m) = mirror.upgrade() else {
            return;
        };
        if !m.running() {
            return;
        }
        let armed = m.address_shown();
        // The system call may block on another program holding the
        // clipboard: not on the runtime's core threads.
        let (src, taken) = (source.clone(), state);
        let Ok((back, code)) = tokio::task::spawn_blocking(move || {
            let mut state = taken;
            let code = state.poll(src.as_ref(), armed);
            (state, code)
        })
        .await
        else {
            return;
        };
        state = back;
        if let Some(code) = code {
            // The kind of event only: never the code.
            let sent = m.input(MirrorInput::Paste(code)).await.is_ok();
            log::debug!(
                "sign-in terminal: a copied code of the declared shape was {}",
                if sent { "pasted" } else { "not written" }
            );
        }
        drop(m);
        tokio::time::sleep(period).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A clipboard whose content the test sets; it counts the reads.
    struct Fake {
        now: Mutex<(u64, Clip)>,
        reads: AtomicUsize,
        counter: bool,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                now: Mutex::new((1, Clip::Text("there before the step".into()))),
                reads: AtomicUsize::new(0),
                counter: true,
            }
        }
        fn copy(&self, clip: Clip) {
            let mut g = self.now.lock().unwrap();
            *g = (g.0 + 1, clip);
        }
        fn text(&self, t: &str) {
            self.copy(Clip::Text(t.into()));
        }
        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    impl ClipboardSource for Fake {
        fn change(&self) -> Option<u64> {
            self.counter.then(|| self.now.lock().unwrap().0)
        }
        fn read(&self) -> Clip {
            self.reads.fetch_add(1, Ordering::SeqCst);
            self.now.lock().unwrap().1.clone()
        }
    }

    const GOOGLE: CodePattern = CodePattern::GOOGLE;
    const CODE: &str = "4/0AbCdEfGhIjKlMnOpQrStUvWxYz-0123456789_abcdef";

    #[test]
    fn a_matching_code_is_pasted_once_per_change() {
        let (fake, mut w) = (Fake::new(), CodeWatch::new(GOOGLE));
        // The content present when the step starts is never read.
        assert_eq!(w.poll(&fake, true), None);
        assert_eq!(fake.reads(), 0);
        fake.text(CODE);
        assert_eq!(w.poll(&fake, true).as_deref(), Some(CODE));
        // The same content, looked at again: nothing.
        assert_eq!(w.poll(&fake, true), None);
        assert_eq!(w.poll(&fake, true), None);
        assert_eq!(fake.reads(), 1);
        // Copied again (a new change): pasted again, once.
        fake.text(&format!("  {CODE}\r\n"));
        assert_eq!(w.poll(&fake, true).as_deref(), Some(CODE));
        assert_eq!(w.poll(&fake, true), None);
    }

    #[test]
    fn what_is_not_a_code_of_the_declared_shape_is_ignored() {
        let (fake, mut w) = (Fake::new(), CodeWatch::new(GOOGLE));
        assert_eq!(w.poll(&fake, true), None);
        for other in [
            // Password-like strings, with and without the prefix's
            // characters.
            "correct horse battery staple",
            "Tr0ub4dor&3xampleXYZ!!",
            "4/short",
            "4/has spaces inside the text of it 0123456789",
            "4/has+plus/and=equals0123456789abcdef",
            // An address, even one that holds a code.
            "https://accounts.google.com/o/oauth2/auth?code=4/0AbCdEfGhIjKlMnOpQrStUvWxYz",
            // Several lines.
            "4/0AbCdEfGhIjKlMnOpQrStUvWxYz\n4/0AbCdEfGhIjKlMnOpQrStUvWxYz",
            "x4/0AbCdEfGhIjKlMnOpQrStUvWxYz0123",
            "",
        ] {
            fake.text(other);
            assert_eq!(w.poll(&fake, true), None, "{other:?}");
        }
        let long = format!("4/{}", "a".repeat(255));
        fake.text(&long);
        assert_eq!(w.poll(&fake, true), None, "longer than a code can be");
        fake.copy(Clip::Other);
        assert_eq!(w.poll(&fake, true), None);
    }

    #[test]
    fn nothing_is_read_while_the_step_is_not_armed() {
        let (fake, mut w) = (Fake::new(), CodeWatch::new(GOOGLE));
        // Copied before the program showed its address: never read, and
        // not used once it is armed either.
        assert_eq!(w.poll(&fake, false), None);
        fake.text(CODE);
        assert_eq!(w.poll(&fake, false), None);
        assert_eq!(w.poll(&fake, true), None);
        assert_eq!(fake.reads(), 0);
        // A platform without a change counter: nothing, ever.
        let blind = Fake {
            counter: false,
            ..Fake::new()
        };
        blind.text(CODE);
        assert_eq!(w.poll(&blind, true), None);
        blind.text(CODE);
        assert_eq!(w.poll(&blind, true), None);
        assert_eq!(blind.reads(), 0);
    }

    #[test]
    fn concealed_content_is_ignored_and_debug_prints_no_content() {
        let (fake, mut w) = (Fake::new(), CodeWatch::new(GOOGLE));
        assert_eq!(w.poll(&fake, true), None);
        fake.copy(Clip::Concealed);
        assert_eq!(w.poll(&fake, true), None);
        let text = format!("{:?} {w:?}", Clip::Text("secret".into()));
        assert!(!text.contains("secret"), "{text}");
    }
}
