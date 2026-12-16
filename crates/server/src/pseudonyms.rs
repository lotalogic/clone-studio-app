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
//! Names the app knows, kept from models: a per-session table that gives
//! each person a pseudonym (`P1`) and each web discussion one (`D1`).
//!
//! Outbound (what a model reads: the user's words, `<app_state>`, tool
//! results, the action history), every known name is replaced by its
//! pseudonym: whole words, compared folded (case and diacritics ignored),
//! the longest name first. Inbound (what a model writes: text shown or
//! said, tool arguments), pseudonyms are replaced by the names, in code,
//! before anything is shown, said or run. The table never leaves the app.
//!
//! Only the names the app was given are known (voices, discussions,
//! contacts of a file, the owner's first name): a name it never saw, in a
//! message or a page, is not detected.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;

/// What may reach a model, by the user's choice (`assistant.privacy`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PrivacyLevel {
    /// Only acts and pseudonyms reach any model.
    #[default]
    Strict,
    /// Real names may reach the local model (the app's own `llama-server`);
    /// any other brain is treated as [`Self::Strict`].
    LocalModel,
}

impl PrivacyLevel {
    pub const ALL: [PrivacyLevel; 2] = [Self::Strict, Self::LocalModel];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::LocalModel => "local-model",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.as_str() == s)
    }

    /// Whether names are replaced for a brain; `local_brain`: the app's own
    /// local model answers (never a hosted provider, a CLI or a custom
    /// endpoint).
    pub fn pseudonymise(self, local_brain: bool) -> bool {
        !(self == Self::LocalModel && local_brain)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    Person,
    Discussion,
}

impl NameKind {
    fn prefix(self) -> char {
        match self {
            Self::Person => 'P',
            Self::Discussion => 'D',
        }
    }
}

#[derive(Debug, Clone)]
struct Entry {
    kind: NameKind,
    token: String,
    name: String,
    /// The name's folded words.
    words: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Pseudonyms {
    entries: Mutex<Vec<Entry>>,
}

fn words(s: &str) -> Vec<String> {
    cs_lang::tokens(s).into_iter().map(|t| t.folded).collect()
}

/// `s` is a pseudonym's shape (`P12`, `D3`): never registered as a name.
fn is_token(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('P' | 'D')) && s.len() > 1 && c.all(|d| d.is_ascii_digit())
}

impl Pseudonyms {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The pseudonym of `name` of that kind, given on first sight and kept
    /// for the session. `None` for a name with no letter, or one letter.
    pub fn register(&self, kind: NameKind, name: &str) -> Option<String> {
        let name = name.trim();
        let w = words(name);
        if w.is_empty() || w.concat().chars().count() < 2 || is_token(name) {
            return None;
        }
        let mut g = self.lock();
        if let Some(e) = g.iter().find(|e| e.kind == kind && e.words == w) {
            return Some(e.token.clone());
        }
        let n = g.iter().filter(|e| e.kind == kind).count() + 1;
        let token = format!("{}{n}", kind.prefix());
        g.push(Entry {
            kind,
            token: token.clone(),
            name: name.to_string(),
            words: w,
        });
        Some(token)
    }

    pub fn person(&self, name: &str) -> Option<String> {
        self.register(NameKind::Person, name)
    }

    pub fn discussion(&self, title: &str) -> Option<String> {
        self.register(NameKind::Discussion, title)
    }

    /// The name behind a pseudonym: for code only.
    pub fn name_of(&self, token: &str) -> Option<String> {
        let token = token.trim();
        self.lock()
            .iter()
            .find(|e| e.token == token)
            .map(|e| e.name.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    /// `text` with every known name replaced by its pseudonym.
    pub fn outbound(&self, text: &str) -> String {
        let mut entries = self.lock().clone();
        if entries.is_empty() || text.is_empty() {
            return text.to_string();
        }
        // The longest name first ("Alice Taylor" before "Alice"); a person
        // before a discussion of the same name.
        entries.sort_by(|a, b| {
            b.words
                .len()
                .cmp(&a.words.len())
                .then_with(|| b.words.concat().len().cmp(&a.words.concat().len()))
                .then_with(|| {
                    (a.kind == NameKind::Discussion).cmp(&(b.kind == NameKind::Discussion))
                })
        });
        let toks = cs_lang::tokens(text);
        let mut taken = vec![false; toks.len()];
        let mut spans: Vec<(usize, usize, &str)> = Vec::new();
        for e in &entries {
            let k = e.words.len();
            if k > toks.len() {
                continue;
            }
            let mut i = 0;
            while i + k <= toks.len() {
                let fits = (0..k).all(|j| !taken[i + j] && toks[i + j].folded == e.words[j]);
                if fits {
                    taken[i..i + k].iter_mut().for_each(|t| *t = true);
                    spans.push((toks[i].start, toks[i + k - 1].end, &e.token));
                    i += k;
                } else {
                    i += 1;
                }
            }
        }
        if spans.is_empty() {
            return text.to_string();
        }
        spans.sort_by_key(|s| s.0);
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (start, end, token) in spans {
            out.push_str(&text[at..start]);
            out.push_str(token);
            at = end;
        }
        out.push_str(&text[at..]);
        out
    }

    /// `text` with every pseudonym (a whole word) replaced by its name.
    pub fn inbound(&self, text: &str) -> String {
        let g = self.lock();
        if g.is_empty() {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let starts = matches!(b[i], b'P' | b'D')
                && (i == 0
                    || !text[..i]
                        .chars()
                        .next_back()
                        .is_some_and(char::is_alphanumeric));
            if starts {
                let mut j = i + 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
                let ends =
                    j > i + 1 && !text[j..].chars().next().is_some_and(char::is_alphanumeric);
                if ends && let Some(e) = g.iter().find(|e| e.token == text[i..j]) {
                    out.push_str(&text[at..i]);
                    out.push_str(&e.name);
                    at = j;
                    i = j;
                    continue;
                }
            }
            i += 1;
        }
        out.push_str(&text[at..]);
        out
    }

    /// Every string of `v`, [`Self::outbound`].
    pub fn outbound_value(&self, v: &Value) -> Value {
        map_strings(v, &|s| self.outbound(s))
    }

    /// Every string of `v`, [`Self::inbound`].
    pub fn inbound_value(&self, v: &Value) -> Value {
        map_strings(v, &|s| self.inbound(s))
    }

    /// Arguments written by a model as JSON text, names restored; text that
    /// is not JSON is mapped as text.
    pub fn inbound_json_text(&self, s: &str) -> String {
        match serde_json::from_str::<Value>(s) {
            Ok(v) => {
                serde_json::to_string(&self.inbound_value(&v)).unwrap_or_else(|_| s.to_string())
            }
            Err(_) => self.inbound(s),
        }
    }

    /// How many characters at the end of streamed `text` could still be the
    /// start of a pseudonym (`P`, `D1`): held back until the next piece.
    pub fn pending_tail(text: &str) -> usize {
        let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
        let head = text.len() - digits;
        if head == 0 {
            return 0;
        }
        let before = &text[..head];
        let Some(c) = before.chars().next_back() else {
            return 0;
        };
        if !matches!(c, 'P' | 'D') {
            return 0;
        }
        let lead = &before[..before.len() - 1];
        if lead.chars().next_back().is_some_and(char::is_alphanumeric) {
            return 0;
        }
        digits + 1
    }
}

/// A tool's arguments from a model, names restored.
pub fn inbound_args(
    names: &Pseudonyms,
    args: &serde_json::Map<String, Value>,
) -> serde_json::Map<String, Value> {
    match names.inbound_value(&Value::Object(args.clone())) {
        Value::Object(o) => o,
        _ => args.clone(),
    }
}

/// A tool's result for a model, known names replaced.
pub fn outbound_output(names: &Pseudonyms, mut out: crate::ToolOutput) -> crate::ToolOutput {
    out.summary = names.outbound(&out.summary);
    out.structured = out.structured.map(|v| names.outbound_value(&v));
    out
}

fn map_strings(v: &Value, f: &dyn Fn(&str) -> String) -> Value {
    match v {
        Value::String(s) => Value::String(f(s)),
        Value::Array(a) => Value::Array(a.iter().map(|x| map_strings(x, f)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), map_strings(x, f)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn table() -> Pseudonyms {
        let p = Pseudonyms::default();
        assert_eq!(p.person("Alice").as_deref(), Some("P1"));
        assert_eq!(p.person("Alice Taylor").as_deref(), Some("P2"));
        assert_eq!(p.person("Zoë").as_deref(), Some("P3"));
        assert_eq!(p.discussion("Bob Miller").as_deref(), Some("D1"));
        p
    }

    #[test]
    fn names_go_out_as_pseudonyms_and_come_back() {
        let p = table();
        let said =
            "Send ALICE TAYLOR a note, then tell alice and zoe; Bob Miller waits. Alicia stays.";
        let out = p.outbound(said);
        assert_eq!(
            out,
            "Send P2 a note, then tell P1 and P3; D1 waits. Alicia stays."
        );
        for name in ["Alice", "ALICE", "Taylor", "Zo", "Bob", "Miller"] {
            assert!(!out.contains(name), "{name}: {out}");
        }
        let back = p.inbound(&out);
        assert_eq!(
            back,
            "Send Alice Taylor a note, then tell Alice and Zoë; Bob Miller waits. Alicia stays."
        );
    }

    #[test]
    fn only_whole_pseudonyms_are_read_back() {
        let p = table();
        assert_eq!(
            p.inbound("P1, P2's, (D1) P12 XP1 P1x P"),
            "Alice, Alice Taylor's, (Bob Miller) P12 XP1 P1x P"
        );
        assert_eq!(p.inbound("P9"), "P9", "an unknown pseudonym stays");
    }

    #[test]
    fn a_name_is_registered_once_per_kind() {
        let p = table();
        assert_eq!(p.person("  alice ").as_deref(), Some("P1"));
        assert_eq!(p.discussion("Alice").as_deref(), Some("D2"));
        assert_eq!(p.person("P1"), None, "a pseudonym is not a name");
        assert_eq!(p.person("A"), None);
        assert_eq!(p.person("  "), None);
        assert_eq!(p.name_of("D2").as_deref(), Some("Alice"));
        // A person wins over a discussion of the same name going out.
        assert_eq!(p.outbound("alice"), "P1");
    }

    #[test]
    fn json_strings_are_mapped_both_ways() {
        let p = table();
        let v = json!({"to": "Alice Taylor", "list": ["zoë", 3], "n": 1});
        let out = p.outbound_value(&v);
        assert_eq!(out, json!({"to": "P2", "list": ["P3", 3], "n": 1}));
        assert_eq!(p.inbound_value(&out)["to"], "Alice Taylor");
        assert_eq!(
            p.inbound_json_text(r#"{"person":"D1"}"#),
            r#"{"person":"Bob Miller"}"#
        );
        assert_eq!(p.inbound_json_text("P1 not json"), "Alice not json");
    }

    #[test]
    fn a_streamed_pseudonym_is_held_until_whole() {
        assert_eq!(Pseudonyms::pending_tail("Hello P"), 1);
        assert_eq!(Pseudonyms::pending_tail("Hello D12"), 3);
        assert_eq!(Pseudonyms::pending_tail("Hello XP1"), 0);
        assert_eq!(Pseudonyms::pending_tail("Hello 12"), 0);
        assert_eq!(Pseudonyms::pending_tail("Hello"), 0);
        assert_eq!(Pseudonyms::pending_tail("P"), 1);
    }

    #[test]
    fn the_local_level_applies_to_the_local_brain_only() {
        assert!(PrivacyLevel::Strict.pseudonymise(true));
        assert!(PrivacyLevel::Strict.pseudonymise(false));
        assert!(!PrivacyLevel::LocalModel.pseudonymise(true));
        assert!(PrivacyLevel::LocalModel.pseudonymise(false));
        assert_eq!(PrivacyLevel::default(), PrivacyLevel::Strict);
        assert_eq!(
            PrivacyLevel::parse("local-model"),
            Some(PrivacyLevel::LocalModel)
        );
        assert_eq!(PrivacyLevel::parse("off"), None);
    }
}
