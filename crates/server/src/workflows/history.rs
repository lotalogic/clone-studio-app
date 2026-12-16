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

//! The session's navigation history: the places the stage was at, to go
//! back and forward, and the recent actions with their outcome. In memory
//! only, for the app session; bounded.
//!
//! A *place* is a workflow and the arguments that show it again as it was
//! (the parameters mechanism: its start arguments and the values gathered
//! since; the picker's selection). An entry is pushed when an action moves
//! the stage elsewhere (a hand-over: the chosen files → the editor → the
//! voice message), never for a patch. Going back never undoes an effect: a
//! place is shown again by starting its workflow from those arguments, and
//! `user_only` values (consent, a ticked box) are refused from any argument
//! by the resolver, so nothing comes back ticked.

use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::time::Instant;

/// Places kept for going back.
pub const MAX_PLACES: usize = 50;
/// Actions kept for the list.
pub const MAX_ACTIONS: usize = 50;

/// A place the stage can be shown at again.
#[derive(Debug, Clone)]
pub struct Place {
    pub workflow: String,
    pub args: Map<String, Value>,
    /// The action it belongs to (a suspended workflow keeps its own: its
    /// outcome is still that action's).
    pub action: Option<u64>,
}

/// The same place: the same workflow and arguments (whose action it is
/// does not count).
impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        self.workflow == other.workflow && self.args == other.args
    }
}

impl Place {
    pub fn new(workflow: impl Into<String>, args: Map<String, Value>) -> Self {
        Self {
            workflow: workflow.into(),
            args,
            action: None,
        }
    }
}

/// How an action ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Still on screen.
    Open,
    Done,
    Cancelled,
    Failed,
}

impl Outcome {
    pub fn key(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

/// One action of the session, for the list.
#[derive(Debug, Clone)]
pub struct Action {
    pub n: u64,
    /// The workflow (the action's key, all the model gets).
    pub workflow: String,
    /// Its title as shown (the first step's title).
    pub title: String,
    /// A generic description ("1 fichier audio"), never a name.
    pub summary: Option<String>,
    pub at: Instant,
    pub outcome: Outcome,
    /// Where it can be shown again (`None`: it did something that is not
    /// a place to return to, or its place cannot be shown again).
    pub place: Option<Place>,
}

#[derive(Debug, Default)]
pub struct History {
    back: VecDeque<Place>,
    forward: Vec<Place>,
    actions: VecDeque<Action>,
    next: u64,
}

impl History {
    /// An action moved the stage to a new place: `left` is the place left.
    /// A new action clears what forward would have shown.
    pub fn push(&mut self, left: Place) {
        self.forward.clear();
        if self.back.back() == Some(&left) {
            return;
        }
        if self.back.len() == MAX_PLACES {
            self.back.pop_front();
        }
        self.back.push_back(left);
    }

    /// A new action that leaves no place behind (started from nothing):
    /// forward is cleared all the same.
    pub fn new_action(&mut self) {
        self.forward.clear();
    }

    /// Back: the place to show, `current` (when it can be resumed) kept for
    /// forward. `None`: nothing before.
    pub fn back(&mut self, current: Option<Place>) -> Option<Place> {
        let p = self.back.pop_back()?;
        if let Some(c) = current {
            self.forward.push(c);
        }
        Some(p)
    }

    /// Forward: the place to show, `current` kept for back.
    pub fn forward(&mut self, current: Option<Place>) -> Option<Place> {
        let p = self.forward.pop()?;
        if let Some(c) = current
            && self.back.back() != Some(&c)
        {
            if self.back.len() == MAX_PLACES {
                self.back.pop_front();
            }
            self.back.push_back(c);
        }
        Some(p)
    }

    /// The place a finished hand-over returns to, taken off the stack (it
    /// is shown again: no longer "before"). Only when it is `workflow`.
    pub fn take_return(&mut self, workflow: &str) -> Option<Place> {
        if self.back.back().is_some_and(|p| p.workflow == workflow) {
            self.back.pop_back()
        } else {
            None
        }
    }

    /// The place back would show, without taking it.
    pub fn peek_back(&self) -> Option<&Place> {
        self.back.back()
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// The most recent place of `workflow` before the current one, taken
    /// with every place after it ("reviens à la sélection"); the places
    /// passed go to forward, nearest first.
    pub fn back_to(&mut self, workflow: &str, current: Option<Place>) -> Option<Place> {
        let i = self.back.iter().rposition(|p| p.workflow == workflow)?;
        let mut passed: Vec<Place> = self.back.drain(i..).collect();
        let target = passed.remove(0);
        if let Some(c) = current {
            self.forward.push(c);
        }
        while let Some(p) = passed.pop() {
            self.forward.push(p);
        }
        Some(target)
    }

    /// An action begins: its number, for [`History::end`].
    pub fn begin(
        &mut self,
        workflow: &str,
        title: String,
        summary: Option<String>,
        place: Option<Place>,
    ) -> u64 {
        self.next += 1;
        if self.actions.len() == MAX_ACTIONS {
            self.actions.pop_front();
        }
        self.actions.push_back(Action {
            n: self.next,
            workflow: workflow.into(),
            title,
            summary,
            at: Instant::now(),
            outcome: Outcome::Open,
            place,
        });
        self.next
    }

    /// Action `n` ended so.
    pub fn end(&mut self, n: u64, outcome: Outcome) {
        if let Some(a) = self.actions.iter_mut().find(|a| a.n == n) {
            a.outcome = outcome;
        }
    }

    /// The recent actions, newest first.
    pub fn actions(&self) -> Vec<Action> {
        self.actions.iter().rev().cloned().collect()
    }

    /// Action `n`, if still kept.
    pub fn action(&self, n: u64) -> Option<&Action> {
        self.actions.iter().find(|a| a.n == n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn place(w: &str, n: u64) -> Place {
        let mut m = Map::new();
        m.insert("n".into(), json!(n));
        Place::new(w, m)
    }

    #[test]
    fn back_and_forward_and_a_new_action_clears_forward() {
        let mut h = History::default();
        assert!(!h.can_back() && !h.can_forward());
        // The files → the editor → the voice message.
        h.push(place("open_files", 1));
        h.push(place("audio_workbench", 2));
        let current = place("send_voice_message", 3);
        assert_eq!(
            h.back(Some(current.clone())),
            Some(place("audio_workbench", 2))
        );
        assert!(h.can_forward());
        assert_eq!(
            h.back(Some(place("audio_workbench", 2))),
            Some(place("open_files", 1))
        );
        assert_eq!(h.back(None), None, "nothing before the files");
        // Forward: the editor, then the message as it was suspended.
        assert_eq!(
            h.forward(Some(place("open_files", 1))),
            Some(place("audio_workbench", 2))
        );
        assert_eq!(h.forward(Some(place("audio_workbench", 2))), Some(current));
        assert!(!h.can_forward());
        // Back again, then a new action: forward is gone.
        h.back(Some(place("send_voice_message", 3)));
        assert!(h.can_forward());
        h.push(place("audio_workbench", 2));
        assert!(!h.can_forward());
        h.back(None);
        h.new_action();
        assert!(!h.can_forward());
    }

    #[test]
    fn bounded_and_no_duplicate_on_top() {
        let mut h = History::default();
        for n in 0..(MAX_PLACES as u64 + 10) {
            h.push(place("open_files", n));
            h.push(place("open_files", n));
        }
        let mut count = 0;
        while h.back(None).is_some() {
            count += 1;
        }
        assert_eq!(count, MAX_PLACES);
        for n in 0..(MAX_ACTIONS as u64 + 5) {
            h.begin("open_files", "t".into(), None, None);
            let _ = n;
        }
        assert_eq!(h.actions().len(), MAX_ACTIONS);
    }

    #[test]
    fn the_return_of_a_hand_over_and_back_to_a_kind_of_place() {
        let mut h = History::default();
        h.push(place("open_files", 1));
        assert_eq!(h.take_return("generated_audio"), None);
        assert_eq!(h.take_return("open_files"), Some(place("open_files", 1)));
        assert!(!h.can_back());
        h.push(place("open_files", 1));
        h.push(place("audio_workbench", 2));
        h.push(place("clone_voice", 3));
        // "Reviens à la sélection": past the editor and the clone.
        assert_eq!(
            h.back_to("open_files", Some(place("send_voice_message", 4))),
            Some(place("open_files", 1))
        );
        assert!(!h.can_back());
        assert_eq!(h.forward(None), Some(place("audio_workbench", 2)));
        assert_eq!(h.forward(None), Some(place("clone_voice", 3)));
        assert_eq!(h.forward(None), Some(place("send_voice_message", 4)));
    }

    #[test]
    fn actions_keep_their_outcome() {
        let mut h = History::default();
        let a = h.begin("open_files", "Fichiers".into(), Some("1".into()), None);
        let b = h.begin("clone_voice", "Cloner".into(), None, None);
        h.end(a, Outcome::Done);
        h.end(b, Outcome::Cancelled);
        let all = h.actions();
        assert_eq!(all[0].workflow, "clone_voice");
        assert_eq!(all[0].outcome, Outcome::Cancelled);
        assert_eq!(all[1].outcome.key(), "done");
    }
}
