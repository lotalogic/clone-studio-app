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

use std::sync::Mutex;

use serde_json::{Value, json};

use super::*;
use crate::page::PageReport;

/// A conversation as the page script reports it: screens of audio items
/// from the bottom (shown first) up; its messages drawn only after
/// `render_after` calls; scrolling up shows the next screen.
struct Chat {
    st: Mutex<ChatState>,
}

struct ChatState {
    screens: Vec<Vec<Value>>,
    /// Items with a media element whose length cannot be read, per screen.
    unknown: Vec<u32>,
    at: usize,
    calls: u32,
    render_after: u32,
    asked: Vec<String>,
}

impl Chat {
    fn new(screens: Vec<Vec<Value>>) -> Self {
        let unknown = vec![0; screens.len()];
        Self {
            st: Mutex::new(ChatState {
                screens,
                unknown,
                at: 0,
                calls: 0,
                render_after: 0,
                asked: Vec::new(),
            }),
        }
    }
    fn asked(&self, action: &str) -> usize {
        let s = self.st.lock().unwrap();
        s.asked.iter().filter(|a| *a == action).count()
    }
}

#[async_trait]
impl PageDriver for Chat {
    async fn run(&self, args: Value) -> ApiResult<PageReport> {
        let mut s = self.st.lock().unwrap();
        let action = args["action"].as_str().unwrap_or_default().to_string();
        s.asked.push(action.clone());
        s.calls += 1;
        let drawn = s.calls > s.render_after;
        let shown: Vec<Value> = if drawn {
            s.screens[s.at].clone()
        } else {
            Vec::new()
        };
        let pane = json!({"items": if drawn { 12 + s.at * 12 } else { 0 }, "nodes": if drawn { 100 + s.at * 100 } else { 3 },
            "top": 0, "height": 1000, "view": 400});
        let mut v = json!({"address": "https://chat.example/", "title": "Chats", "text": "",
            "elements": [], "status": "ok", "media": null, "next_offset": null, "pane": pane});
        match action.as_str() {
            "inspect" => {
                let unknown = if drawn { s.unknown[s.at] } else { 0 };
                v["media_seen"] = json!({"known": shown.len(), "unknown": unknown, "from": {"valuetext": shown.len()}});
                v["elements"] = Value::Array(shown);
                v["status"] = "inspected".into();
            }
            "scroll" => {
                if s.at + 1 < s.screens.len() {
                    s.at += 1;
                    v["status"] = "scrolled".into();
                } else {
                    v["status"] = "at_top".into();
                }
            }
            _ => v["status"] = action.into(),
        }
        Ok(serde_json::from_value(v).unwrap())
    }
    async fn pause(&self, _: Duration) {}
}

/// Saves whatever it is given (a file per id), or nothing.
struct Saver {
    works: bool,
    got: Mutex<Vec<String>>,
}

impl Saver {
    fn new(works: bool) -> Self {
        Self {
            works,
            got: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl NoteSaver for Saver {
    async fn save(&self, ids: Vec<String>) -> ApiResult<Vec<String>> {
        self.got.lock().unwrap().extend(ids.iter().cloned());
        Ok(if self.works {
            ids.iter().map(|i| format!("file-{i}")).collect()
        } else {
            Vec::new()
        })
    }
}

fn note(id: &str, secs: f64, at: &str) -> Value {
    json!({"id": id, "label": "Voice message", "role": "row", "duration_secs": secs,
        "duration_from": "valuetext", "side": "left", "time": at})
}

async fn run(chat: &Chat, saver: &Saver, further_up: bool) -> Collected {
    collect(
        chat,
        saver,
        3,
        further_up,
        None,
        &CancellationToken::new(),
        &|_| {},
    )
    .await
    .unwrap()
}

/// The conversation draws its messages a while after the row was opened:
/// the host waits and looks again, never says "none" on an empty pane.
#[tokio::test]
async fn messages_drawn_late_are_waited_for() {
    let chat = Chat::new(vec![vec![
        note("a", 12.0, "14:02"),
        note("b", 40.0, "14:10"),
        note("c", 23.0, "14:12"),
    ]]);
    chat.st.lock().unwrap().render_after = 9;
    let saver = Saver::new(true);
    let c = run(&chat, &saver, false).await;
    assert_eq!(c.outcome, NotesOutcome::Found);
    assert_eq!(c.paths.len(), 3);
    assert_eq!(chat.asked("scroll"), 0, "found where it was shown");
    assert!(chat.asked("inspect") >= 2, "looked again once drawn");
}

/// Voice notes only further up (a list that renders older messages as it
/// is scrolled): scrolled up screen by screen, saved while rendered.
#[tokio::test]
async fn notes_further_up_are_found_by_scrolling() {
    let chat = Chat::new(vec![
        vec![],
        vec![],
        vec![
            note("n1", 2.0, "09:01"),
            note("n2", 17.0, "09:05"),
            note("n3", 65.0, "09:09"),
        ],
    ]);
    let saver = Saver::new(true);
    let c = run(&chat, &saver, false).await;
    assert_eq!(c.outcome, NotesOutcome::Found);
    assert_eq!(
        *saver.got.lock().unwrap(),
        ["n2", "n3"],
        "never the 2 s one"
    );
    assert_eq!(c.paths, ["file-n2", "file-n3"]);
    assert!(chat.asked("scroll") >= 2);
    assert!(chat.asked("scroll") <= 2 + MORE_AFTER_FOUND as usize);
}

#[tokio::test]
async fn the_three_outcomes_are_told_apart() {
    // Nothing at all, back to the start.
    let c = run(&Chat::new(vec![vec![], vec![]]), &Saver::new(true), false).await;
    assert_eq!(
        c.outcome,
        NotesOutcome::NoneSeen {
            screens: 1,
            at_top: true
        }
    );
    // Only short ones.
    let chat = Chat::new(vec![
        vec![note("s1", 2.0, "10:00")],
        vec![note("s2", 1.0, "09:00")],
    ]);
    let c = run(&chat, &Saver::new(true), false).await;
    let NotesOutcome::TooShort { lengths, .. } = &c.outcome else {
        panic!("{:?}", c.outcome)
    };
    assert_eq!(lengths, &[2.0, 1.0]);
    // Lengths unreadable.
    let chat = Chat::new(vec![vec![]]);
    chat.st.lock().unwrap().unknown = vec![2];
    let c = run(&chat, &Saver::new(true), false).await;
    assert!(
        matches!(c.outcome, NotesOutcome::Unreadable { count: 2, .. }),
        "{:?}",
        c.outcome
    );
    // Found, not saved.
    let chat = Chat::new(vec![vec![note("x", 9.0, "11:00")]]);
    let c = run(&chat, &Saver::new(false), false).await;
    assert_eq!(c.outcome, NotesOutcome::NotSaved { found: 1 });
}

#[test]
fn each_outcome_has_its_own_line() {
    let outcomes = [
        NotesOutcome::NoneSeen {
            screens: 0,
            at_top: false,
        },
        NotesOutcome::NoneSeen {
            screens: 8,
            at_top: false,
        },
        NotesOutcome::NoneSeen {
            screens: 3,
            at_top: true,
        },
        NotesOutcome::TooShort {
            lengths: vec![2.0, 1.0],
            screens: 1,
            at_top: true,
        },
        NotesOutcome::Unreadable {
            count: 2,
            screens: 0,
            at_top: false,
        },
        NotesOutcome::NotSaved { found: 1 },
    ];
    for lang in [Lang::English, Lang::French] {
        let lines: Vec<String> = outcomes.iter().map(|o| o.line(lang)).collect();
        for (o, l) in outcomes.iter().zip(&lines) {
            assert!(!l.is_empty(), "{o:?}");
            assert!(!l.contains("{{"), "{l}");
        }
        let distinct: HashSet<&String> = lines.iter().collect();
        assert_eq!(distinct.len(), lines.len(), "{lines:?}");
        assert!(
            lines[3].contains("2 s") && lines[3].contains("1 s"),
            "{}",
            lines[3]
        );
        assert!(lines[1].contains('8'), "{}", lines[1]);
    }
    assert!(
        NotesOutcome::NoneSeen {
            screens: 8,
            at_top: false
        }
        .may_look_further()
    );
    assert!(
        !NotesOutcome::NoneSeen {
            screens: 3,
            at_top: true
        }
        .may_look_further()
    );
}

#[tokio::test]
async fn a_cancel_stops_the_search() {
    let stop = CancellationToken::new();
    stop.cancel();
    let chat = Chat::new(vec![vec![], vec![], vec![note("n", 9.0, "08:00")]]);
    let c = collect(&chat, &Saver::new(true), 3, false, None, &stop, &|_| {})
        .await
        .unwrap();
    assert_eq!(c.outcome, NotesOutcome::Cancelled);
    assert_eq!(chat.asked("scroll"), 0);
}

#[test]
fn the_users_own_notes_and_short_ones_are_explained() {
    let items: Vec<PageElement> = [
        json!({"id": "a", "label": "v", "role": "row", "duration_secs": 9.0, "side": "right"}),
        json!({"id": "b", "label": "v", "role": "row", "duration_secs": 8.0, "side": "left"}),
        json!({"id": "c", "label": "v", "role": "row", "duration_secs": 1.0, "side": "left"}),
    ]
    .into_iter()
    .map(|v| serde_json::from_value(v).unwrap())
    .collect();
    let k = explain(&items, 3);
    assert_eq!(k.picked, [1]);
    assert_eq!((k.too_short, k.own_side, k.beyond), (1, 1, 0));
}

#[test]
fn the_host_is_read_from_the_address() {
    assert_eq!(
        super::host_of_address("https://Web.Example.org:443/path?q=1#x"),
        "web.example.org"
    );
    assert_eq!(
        super::host_of_address("web.example.org/a"),
        "web.example.org"
    );
}
