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
//! The session's record of what the app did in web discussions (a voice
//! message sent, a watch started or stopped, an automatic reply, a message
//! deleted): a bounded journal in memory, read by `action_history` and
//! quoted, latest few, in the assistant's `<app_state>`.
//!
//! Each act gets a sequence id the model may name ("#42") and code resolves
//! ([`ActionHistory::get`]). A discussion is its pseudonym (`D1`,
//! [`crate::pseudonyms`]), the same for the session; its name stays in the
//! app's table, for code only ([`ActionHistory::discussion_title`]). Entries hold no message text, no
//! names, no paths: the site's id, the kind, times, a length or a count.

use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::pseudonyms::Pseudonyms;
use crate::state_snapshot::{StateChange, StateChangeKind};

/// Acts kept for the session; the oldest go first.
pub const MAX_ACTIONS: usize = 200;
/// Entries returned when `limit` is not given, and at most.
pub const DEFAULT_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 50;

#[derive(Debug, Default)]
pub struct ActionHistory {
    inner: Mutex<Inner>,
    /// The session's pseudonyms: a discussion's handle is its `D` one.
    names: Arc<Pseudonyms>,
}

#[derive(Debug, Default)]
struct Inner {
    next: u64,
    entries: VecDeque<StateChange>,
}

/// What `action_history` takes.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActionHistoryArgs {
    /// Most entries to return, newest first (default 20, at most 50).
    #[serde(default)]
    pub limit: Option<u32>,
    /// Only this kind: message_sent, auto_reply_sent, message_deleted,
    /// watch_started or watch_stopped.
    #[serde(default)]
    pub kind: Option<String>,
    /// Only the acts after this id.
    #[serde(default)]
    pub since_id: Option<u64>,
}

/// What `action_history` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ActionHistoryOut {
    /// Newest first.
    pub entries: Vec<StateChange>,
    /// How many acts matched, before the limit.
    pub matched: usize,
}

/// `kind` is not one of the acts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadKind;

/// An act named by the model: `#42`, `42`.
pub fn parse_ref(s: &str) -> Option<u64> {
    let s = s.trim();
    s.strip_prefix('#').unwrap_or(s).trim().parse().ok()
}

/// The first `#<digits>` of words said or written ("the voice message #42").
pub fn ref_in(said: &str) -> Option<u64> {
    let mut rest = said;
    while let Some(i) = rest.find('#') {
        rest = &rest[i + 1..];
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse() {
            return Some(n);
        }
    }
    None
}

impl ActionHistory {
    /// A history whose discussion handles are the pseudonyms of `names`.
    pub fn with_names(names: Arc<Pseudonyms>) -> Self {
        Self {
            inner: Mutex::default(),
            names,
        }
    }

    /// Records `change` (an act: [`StateChangeKind::is_action`]) and returns
    /// it as told to models: its id, its discussion's handle, no name.
    pub fn record(&self, mut change: StateChange) -> StateChange {
        if let Some(t) = change.discussion_title.take() {
            change.discussion = self.names.discussion(&t);
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.next += 1;
        change.seq = Some(g.next);
        while g.entries.len() >= MAX_ACTIONS {
            g.entries.pop_front();
        }
        g.entries.push_back(change.clone());
        change
    }

    /// The acts matching `a`, newest first, at most its limit; and how many
    /// matched.
    pub fn list(&self, a: &ActionHistoryArgs) -> Result<(Vec<StateChange>, usize), BadKind> {
        let kind = match a.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => Some(
                StateChangeKind::parse(k)
                    .filter(|k| k.is_action())
                    .ok_or(BadKind)?,
            ),
            None => None,
        };
        let limit = a
            .limit
            .map_or(DEFAULT_LIMIT, |n| n as usize)
            .clamp(1, MAX_LIMIT);
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let matching: Vec<&StateChange> = g
            .entries
            .iter()
            .rev()
            .filter(|e| kind.is_none_or(|k| e.event == k))
            .filter(|e| a.since_id.is_none_or(|s| e.seq.is_some_and(|q| q > s)))
            .collect();
        let matched = matching.len();
        Ok((matching.into_iter().take(limit).cloned().collect(), matched))
    }

    /// The act of that id, while the session keeps it.
    pub fn get(&self, seq: u64) -> Option<StateChange> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.entries.iter().find(|e| e.seq == Some(seq)).cloned()
    }

    /// The name behind a discussion handle (`D1`): for code only.
    pub fn discussion_title(&self, handle: &str) -> Option<String> {
        let handle = handle.trim();
        handle.strip_prefix('D')?;
        self.names.name_of(handle)
    }

    pub fn len(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(title: &str) -> StateChange {
        StateChange::message_sent("web.whatsapp.com", "voice_message", Some(4.2))
            .titled(Some(title))
    }

    #[test]
    fn ids_grow_and_a_discussion_keeps_its_handle() {
        let h = ActionHistory::default();
        let a = h.record(sent("Alice Taylor"));
        let b = h.record(StateChange::watch_started("web.whatsapp.com", false).titled(Some("Bob")));
        let c = h.record(sent("alice  taylor"));
        assert_eq!((a.seq, b.seq, c.seq), (Some(1), Some(2), Some(3)));
        assert_eq!(a.discussion.as_deref(), Some("D1"));
        assert_eq!(b.discussion.as_deref(), Some("D2"));
        assert_eq!(c.discussion.as_deref(), Some("D1"));
        assert_eq!(h.discussion_title("D2").as_deref(), Some("Bob"));
        assert_eq!(h.discussion_title("D3"), None);
        assert_eq!(h.discussion_title("D0"), None);
        assert_eq!(h.get(3).and_then(|e| e.secs), Some(4));
    }

    #[test]
    fn the_journal_is_bounded() {
        let h = ActionHistory::default();
        for _ in 0..MAX_ACTIONS + 25 {
            h.record(sent("Alice"));
        }
        assert_eq!(h.len(), MAX_ACTIONS);
        assert!(h.get(25).is_none(), "the oldest went first");
        assert!(h.get(26).is_some());
        let (all, matched) = h
            .list(&ActionHistoryArgs {
                limit: Some(500),
                ..Default::default()
            })
            .unwrap();
        assert_eq!((all.len(), matched), (MAX_LIMIT, MAX_ACTIONS));
        assert_eq!(all[0].seq, Some((MAX_ACTIONS + 25) as u64), "newest first");
    }

    #[test]
    fn filters_by_kind_and_since() {
        let h = ActionHistory::default();
        h.record(sent("Alice"));
        h.record(StateChange::watch_started("web.whatsapp.com", true));
        h.record(StateChange::auto_reply_sent("web.whatsapp.com"));
        h.record(StateChange::watch_stopped(
            "web.whatsapp.com",
            "user_stopped",
        ));
        h.record(sent("Bob"));
        let only = |kind: &str, since: Option<u64>| {
            h.list(&ActionHistoryArgs {
                kind: Some(kind.into()),
                since_id: since,
                limit: None,
            })
            .map(|(v, _)| v.iter().filter_map(|e| e.seq).collect::<Vec<_>>())
        };
        assert_eq!(only("message_sent", None), Ok(vec![5, 1]));
        assert_eq!(only("message_sent", Some(1)), Ok(vec![5]));
        assert_eq!(only("watch_stopped", None), Ok(vec![4]));
        assert_eq!(only("voice_changed", None), Err(BadKind), "not an act");
        assert_eq!(only("anything", None), Err(BadKind));
    }

    #[test]
    fn nothing_private_is_serialised() {
        let h = ActionHistory::default();
        let e = h.record(
            StateChange::message_deleted("web.whatsapp.com", "text", Some("10:42"), None)
                .titled(Some("Alice Taylor")),
        );
        let (list, _) = h.list(&ActionHistoryArgs::default()).unwrap();
        let json = serde_json::to_string(&(e, list)).unwrap();
        assert!(!json.contains("Alice"), "{json}");
        assert!(!json.contains("Taylor"), "{json}");
        assert!(json.contains("\"discussion\":\"D1\""), "{json}");
        assert!(json.contains("\"seq\":1"), "{json}");
    }

    #[test]
    fn refs_are_read_in_code() {
        assert_eq!(parse_ref("#42"), Some(42));
        assert_eq!(parse_ref(" 7 "), Some(7));
        assert_eq!(parse_ref("D1"), None);
        assert_eq!(ref_in("delete the voice message #42 please"), Some(42));
        assert_eq!(ref_in("# and #x then #9"), Some(9));
        assert_eq!(ref_in("no reference"), None);
    }
}
