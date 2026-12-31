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

//! Whose message it is, on a page that draws every message on the same
//! side. The page script reads a side (`left`, `right`: the user's) from
//! where a message sits in its row; a page without sides gives none, and
//! a site whose descriptor declares an [`OwnMarker`] is then read by
//! hovering: the user's own messages reveal a control only their author
//! gets (to edit it). A message so recognised teaches the user's author
//! name, after which the messages shown under a name are told by it, with
//! no hover. [`OwnReader::assign`] writes what it knows as sides, so every
//! reader of sides (the discussion watch, deleting a sent message) works
//! unchanged; a message it cannot tell keeps no side, and is then taken
//! for neither the user's nor another's.
//!
//! Hovering presses nothing; the hovers are bounded per call and each
//! message is hovered once (its answer kept by its key).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;

use crate::messaging_sites::{OwnMarker, SideMarks, label_key};
use crate::page::ChatMessage;
use crate::page_steps::PageDriver;

/// After a hover: time for the page to draw the controls it reveals.
const HOVER_SETTLE: Duration = Duration::from_millis(400);

/// Whether any message of the page has a side of its own.
pub fn has_sides(messages: &[ChatMessage]) -> bool {
    messages
        .iter()
        .any(|m| matches!(m.side.as_deref(), Some("left" | "right")))
}

#[derive(Default)]
struct Known {
    /// The user's author names, as [`label_key`]'s, learnt from messages
    /// that revealed the marker.
    authors: HashSet<String>,
    /// Other people's author names, learnt from messages whose hover
    /// revealed controls but not the marker, on a kind it is shown on.
    others: HashSet<String>,
    /// Per message key: whether hovering it revealed the marker. Only
    /// hovers that revealed something are kept (a hover the page did not
    /// draw tells nothing).
    hovered: HashMap<String, bool>,
}

impl Known {
    /// Whether a message shown under `author` is the user's, as the names
    /// learnt tell: the user's name, another name once the user's is
    /// known, or a name learnt as another's; `None`: not told.
    fn tells(&self, author: Option<&str>) -> Option<bool> {
        let a = label_key(author?);
        if a.is_empty() {
            return None;
        }
        if self.authors.contains(&a) {
            Some(true)
        } else if !self.authors.is_empty() || self.others.contains(&a) {
            Some(false)
        } else {
            None
        }
    }
}

/// What is known of whose messages are whose in one discussion, for one
/// site; kept across reads (a watch's polls, a deletion's two reads).
pub struct OwnReader {
    marker: Option<OwnMarker>,
    marks: Option<SideMarks>,
    known: Mutex<Known>,
}

impl OwnReader {
    pub fn new(marker: Option<OwnMarker>) -> Self {
        Self {
            marker,
            marks: None,
            known: Mutex::new(Known::default()),
        }
    }

    /// The icons that tell whose a message is, on this site.
    pub fn with_marks(mut self, marks: Option<SideMarks>) -> Self {
        self.marks = marks;
        self
    }

    /// Sides from the icons the messages carry, before any hover: a
    /// delivery status is the user's; a bubble's tail starts a run of one
    /// person's messages, and the run's next messages (no tail) are that
    /// person's when the page gave them no side. A status or a tail wins
    /// over the page's geometry; a run only fills a side left empty, and
    /// only on a message (a clock time or a voice message: banners show
    /// neither), and a banner between two messages ends it. Returns the
    /// sides written.
    /// The side one message's own icons tell, without the run of the
    /// messages around it (a media item read alone): a delivery status or
    /// an outgoing tail is the user's, an incoming tail the other person's.
    pub fn side_of_marks(&self, marks: &[String]) -> Option<&'static str> {
        let sides = self.marks.as_ref()?;
        let has = |names: &[String]| marks.iter().any(|k| names.contains(k));
        if has(&sides.mine) || has(&sides.run_mine) {
            Some("right")
        } else if has(&sides.run_other) {
            Some("left")
        } else {
            None
        }
    }

    pub fn apply_marks(&self, messages: &mut [ChatMessage]) -> usize {
        let Some(sides) = self.marks.as_ref() else {
            return 0;
        };
        let has = |m: &ChatMessage, names: &[String]| m.marks.iter().any(|k| names.contains(k));
        let mut run: Option<&'static str> = None;
        let mut made = 0;
        for m in messages.iter_mut() {
            let told = if has(m, &sides.mine) || has(m, &sides.run_mine) {
                Some("right")
            } else if has(m, &sides.run_other) {
                Some("left")
            } else {
                None
            };
            let message = m.time.is_some() || m.kind == "audio";
            let side = match told {
                Some(s) => {
                    if has(m, &sides.run_mine) || has(m, &sides.run_other) {
                        run = Some(s);
                    }
                    Some(s)
                }
                None if !message => {
                    run = None;
                    None
                }
                None if m.side.is_none() => run,
                None => None,
            };
            if let Some(s) = side
                && m.side.as_deref() != Some(s)
            {
                m.side = Some(s.to_string());
                made += 1;
            }
        }
        made
    }

    /// For the site whose page is at `host` (its descriptor's marker).
    pub fn for_host(host: &str) -> Self {
        let site = crate::messaging_sites::by_host(host);
        Self::new(site.as_ref().and_then(|s| s.own().cloned()))
            .with_marks(site.as_ref().and_then(|s| s.sides().cloned()))
    }

    /// Whether this site's messages can be told without sides.
    pub fn declared(&self) -> bool {
        self.marker.is_some()
    }

    fn known(&self) -> std::sync::MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hovers `m` and reads what it revealed: `Some(true)` the marker,
    /// `Some(false)` other controls only, `None` nothing drawn or the
    /// hover refused (tells nothing).
    async fn hover(&self, d: &dyn PageDriver, marker: &OwnMarker, id: &str) -> Option<bool> {
        let h = d.run(json!({"action": "hover", "target": id})).await.ok()?;
        if !matches!(
            h.status.as_str(),
            "hover_events_dispatched" | "hover_dispatched" | "hover_requested"
        ) {
            return None;
        }
        d.pause(HOVER_SETTLE).await;
        let shown = d.run(json!({"action": "revealed"})).await.ok()?;
        if shown.elements.is_empty() {
            return None;
        }
        let keys: Vec<String> = shown.elements.iter().map(|e| label_key(&e.label)).collect();
        Some(keys.iter().any(|k| marker.revealed.contains(k)))
    }

    /// Gives `left` or `right` to the messages of a page that has no sides,
    /// as far as they can be told: a message that revealed the marker, or
    /// shown under the user's author name, is the user's (`right`); one
    /// shown under another name once the user's is known, or whose hover
    /// revealed other controls on a kind the marker is shown on, is
    /// another's (`left`); any other keeps no side. Hovers, from the last
    /// message back, at most `hovers` messages `want` accepts that are not
    /// told yet and whose answer can tell. A page with sides, or a site
    /// without a marker, is left as it is. Returns the hovers made.
    pub async fn assign(
        &self,
        d: &dyn PageDriver,
        messages: &mut [ChatMessage],
        hovers: usize,
        want: &(dyn Fn(&ChatMessage) -> bool + Send + Sync),
    ) -> usize {
        self.apply_marks(messages);
        let Some(marker) = self.marker.as_ref() else {
            return 0;
        };
        if has_sides(messages) {
            return 0;
        }
        let mut made = 0;
        for i in (0..messages.len()).rev() {
            if made >= hovers {
                break;
            }
            let m = &messages[i];
            let Some(id) = m.id.clone().filter(|id| !id.is_empty()) else {
                continue;
            };
            let told = {
                let k = self.known();
                k.hovered.contains_key(&m.key) || k.tells(m.author.as_deref()).is_some()
            };
            if m.key.is_empty() || told || !marker.shown_on(&m.kind) || !want(m) {
                continue;
            }
            made += 1;
            let Some(mine) = self.hover(d, marker, &id).await else {
                continue;
            };
            let mut k = self.known();
            k.hovered.insert(m.key.clone(), mine);
            if let Some(a) = m.author.as_deref().map(label_key).filter(|a| !a.is_empty()) {
                if mine {
                    k.others.remove(&a);
                    k.authors.insert(a);
                } else if !k.authors.contains(&a) {
                    k.others.insert(a);
                }
            }
        }
        let k = self.known();
        for m in messages.iter_mut() {
            let side = match (k.hovered.get(&m.key).copied(), k.tells(m.author.as_deref())) {
                (Some(true), _) => Some("right"),
                (_, Some(mine)) => Some(if mine { "right" } else { "left" }),
                (Some(false), _) if marker.shown_on(&m.kind) => Some("left"),
                _ => None,
            };
            m.side = side.map(String::from);
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{PageElement, PageReport};
    use crate::studio::ApiResult;
    use async_trait::async_trait;

    /// A page whose messages `mine` reveal the edit control when hovered,
    /// the others a reply control; `blank` reveal nothing.
    struct Page {
        mine: Vec<&'static str>,
        blank: Vec<&'static str>,
        hovered: Mutex<Vec<String>>,
        last: Mutex<String>,
    }

    impl Page {
        fn new(mine: &[&'static str]) -> Self {
            Self {
                mine: mine.to_vec(),
                blank: Vec::new(),
                hovered: Mutex::new(Vec::new()),
                last: Mutex::new(String::new()),
            }
        }
        fn hovered(&self) -> Vec<String> {
            self.hovered.lock().unwrap().clone()
        }
    }

    fn el(label: &str) -> PageElement {
        serde_json::from_value(
            json!({"id": format!("c-{label}"), "label": label, "role": "button"}),
        )
        .unwrap()
    }

    #[async_trait]
    impl PageDriver for Page {
        async fn run(&self, args: serde_json::Value) -> ApiResult<PageReport> {
            let mut r = PageReport::default();
            match args["action"].as_str() {
                Some("hover") => {
                    let id = args["target"].as_str().unwrap_or_default().to_string();
                    self.hovered.lock().unwrap().push(id.clone());
                    *self.last.lock().unwrap() = id;
                    r.status = "hover_events_dispatched".into();
                }
                Some("revealed") => {
                    let id = self.last.lock().unwrap().clone();
                    if !self.blank.contains(&id.as_str()) {
                        let mine = self.mine.contains(&id.as_str());
                        r.elements =
                            vec![el("Add Reaction"), el(if mine { "Edit" } else { "Reply" })];
                    }
                    r.status = "revealed".into();
                }
                _ => {}
            }
            Ok(r)
        }
        async fn pause(&self, _d: Duration) {}
    }

    fn marker(kinds: &[&str]) -> OwnMarker {
        OwnMarker {
            revealed: vec!["modifier".into(), "edit".into()],
            kinds: kinds.iter().map(|k| k.to_string()).collect(),
        }
    }

    fn m(key: &str, kind: &str, author: Option<&str>) -> ChatMessage {
        ChatMessage {
            key: key.into(),
            kind: kind.into(),
            text: if kind == "text" {
                "Hi".into()
            } else {
                String::new()
            },
            id: Some(format!("r-{key}")),
            author: author.map(String::from),
            ..ChatMessage::default()
        }
    }

    fn sides(ms: &[ChatMessage]) -> Vec<Option<&str>> {
        ms.iter().map(|m| m.side.as_deref()).collect()
    }

    const ALL: &(dyn Fn(&ChatMessage) -> bool + Send + Sync) = &|_| true;

    #[tokio::test]
    async fn the_users_name_is_learnt_once_then_no_hover() {
        let page = Page::new(&["r-b"]);
        let own = OwnReader::new(Some(marker(&["text"])));
        // Alice's run, then John's (a text and a voice note under it).
        let mut ms = vec![
            m("a", "text", Some("Alice")),
            m("b", "text", Some("John")),
            m("c", "audio", Some("John")),
            m("d", "text", Some("Alice")),
        ];
        let made = own.assign(&page, &mut ms, 10, ALL).await;
        // d (Alice: not the marker), then b (the marker: John is the
        // user); the voice note is never hovered (no marker on audio).
        assert_eq!(page.hovered(), ["r-d", "r-b"]);
        assert_eq!(made, 2);
        assert_eq!(
            sides(&ms),
            [Some("left"), Some("right"), Some("right"), Some("left")]
        );
        // The next read: told by the names, no hover.
        let mut next = ms.clone();
        next.push(m("e", "audio", Some("Alice")));
        next.push(m("f", "audio", Some("John")));
        for x in &mut next {
            x.side = None;
        }
        assert_eq!(own.assign(&page, &mut next, 10, ALL).await, 0);
        assert_eq!(sides(&next)[4..], [Some("left"), Some("right")]);
    }

    #[tokio::test]
    async fn hovers_are_bounded_and_what_cannot_be_told_has_no_side() {
        let page = Page::new(&[]);
        let own = OwnReader::new(Some(marker(&["text"])));
        let mut ms: Vec<ChatMessage> = (0..8).map(|i| m(&format!("k{i}"), "text", None)).collect();
        ms.push(m("v", "audio", None));
        assert_eq!(own.assign(&page, &mut ms, 3, ALL).await, 3);
        assert_eq!(page.hovered(), ["r-k7", "r-k6", "r-k5"]);
        // Hovered texts without the marker: another's; the rest unknown.
        let s = sides(&ms);
        assert_eq!(s[5..8], [Some("left"); 3]);
        assert!(s[..5].iter().all(Option::is_none));
        assert_eq!(s[8], None, "a voice note tells nothing by its hover");
        // Each message hovered once: the next read (no sides of its own
        // again) goes further back.
        let fresh = |ms: &mut Vec<ChatMessage>| ms.iter_mut().for_each(|m| m.side = None);
        fresh(&mut ms);
        own.assign(&page, &mut ms, 2, ALL).await;
        assert_eq!(page.hovered()[3..], ["r-k4", "r-k3"]);
        // Only the ones wanted.
        fresh(&mut ms);
        own.assign(&page, &mut ms, 5, &|m: &ChatMessage| m.key == "k0")
            .await;
        assert_eq!(page.hovered().last().map(String::as_str), Some("r-k0"));
        assert_eq!(page.hovered().len(), 6);
    }

    #[tokio::test]
    async fn a_voice_note_under_anothers_name_is_theirs_before_the_users_is_known() {
        let page = Page::new(&[]);
        let own = OwnReader::new(Some(marker(&["text"])));
        let mut ms = vec![
            m("a", "text", Some("Alice")),
            m("b", "audio", Some("Alice")),
            m("c", "audio", Some("John")),
        ];
        own.assign(&page, &mut ms, 5, ALL).await;
        assert_eq!(page.hovered(), ["r-a"]);
        // Alice's voice note is hers; John's cannot be told yet.
        assert_eq!(sides(&ms), [Some("left"), Some("left"), None]);
    }

    #[tokio::test]
    async fn a_hover_that_draws_nothing_tells_nothing() {
        let mut page = Page::new(&[]);
        page.blank = vec!["r-a"];
        let own = OwnReader::new(Some(marker(&[])));
        let mut ms = vec![m("a", "text", None)];
        own.assign(&page, &mut ms, 5, ALL).await;
        assert_eq!(sides(&ms), [None]);
        // Not kept: hovered again next time.
        own.assign(&page, &mut ms, 5, ALL).await;
        assert_eq!(page.hovered().len(), 2);
    }

    #[tokio::test]
    async fn sides_win_and_a_site_without_marker_is_untouched() {
        let page = Page::new(&["r-a"]);
        let own = OwnReader::new(Some(marker(&[])));
        let mut ms = vec![m("a", "text", None), m("b", "text", None)];
        ms[1].side = Some("left".into());
        assert_eq!(own.assign(&page, &mut ms, 5, ALL).await, 0);
        assert_eq!(sides(&ms), [None, Some("left")]);
        let none = OwnReader::new(None);
        let mut ms = vec![m("a", "text", None)];
        assert_eq!(none.assign(&page, &mut ms, 5, ALL).await, 0);
        assert!(page.hovered().is_empty());
        assert!(!none.declared());
    }
}

#[cfg(test)]
mod marks_tests {
    use super::*;

    fn marks() -> SideMarks {
        SideMarks {
            mine: vec!["status-read".into()],
            run_mine: vec!["tail-out".into()],
            run_other: vec!["tail-in".into()],
        }
    }

    #[test]
    fn one_note_is_sided_by_its_own_icons() {
        let r = OwnReader::new(None).with_marks(Some(marks()));
        let v = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(r.side_of_marks(&v(&["play", "status-read"])), Some("right"));
        assert_eq!(r.side_of_marks(&v(&["tail-out"])), Some("right"));
        assert_eq!(r.side_of_marks(&v(&["tail-in", "play"])), Some("left"));
        assert_eq!(r.side_of_marks(&v(&["play"])), None);
        assert_eq!(OwnReader::new(None).side_of_marks(&v(&["tail-out"])), None);
    }

    fn m(key: &str, kind: &str, side: Option<&str>, marks: &[&str], time: bool) -> ChatMessage {
        ChatMessage {
            key: key.into(),
            kind: kind.into(),
            side: side.map(String::from),
            text: if kind == "text" {
                "x".into()
            } else {
                String::new()
            },
            time: time.then(|| "14:12".into()),
            marks: marks.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    fn sides(ms: &[ChatMessage]) -> Vec<Option<&str>> {
        ms.iter().map(|m| m.side.as_deref()).collect()
    }

    #[test]
    fn a_status_or_a_tail_tells_the_side_and_a_run_carries_it() {
        let own = OwnReader::new(None).with_marks(Some(marks()));
        let mut ms = vec![
            m("a", "text", Some("left"), &["tail-in"], true),
            // A wide bubble the geometry missed: Alice's, from her run.
            m("b", "text", None, &[], true),
            m("c", "audio", None, &[], true),
            // Mine, its status read whatever the geometry said.
            m(
                "d",
                "text",
                Some("left"),
                &["tail-out", "status-read"],
                true,
            ),
            m("e", "text", None, &["status-read"], true),
            // A date banner: no time, no side, and it ends the run.
            m("f", "text", None, &[], false),
            m("g", "text", None, &[], true),
            m("h", "text", None, &["tail-in"], true),
        ];
        own.apply_marks(&mut ms);
        assert_eq!(
            sides(&ms),
            [
                Some("left"),
                Some("left"),
                Some("left"),
                Some("right"),
                Some("right"),
                None,
                None,
                Some("left"),
            ]
        );
    }

    #[test]
    fn a_run_never_overrides_the_geometry_and_no_marks_change_nothing() {
        let own = OwnReader::new(None).with_marks(Some(marks()));
        let mut ms = vec![
            m("a", "text", None, &["tail-in"], true),
            m("b", "text", Some("right"), &[], true),
        ];
        own.apply_marks(&mut ms);
        assert_eq!(sides(&ms), [Some("left"), Some("right")]);
        let none = OwnReader::new(None);
        let mut ms = vec![m("a", "text", None, &["tail-in"], true)];
        assert_eq!(none.apply_marks(&mut ms), 0);
        assert_eq!(sides(&ms), [None]);
    }
}
