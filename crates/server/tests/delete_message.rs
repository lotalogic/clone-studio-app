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

//! `delete_sent_message` with a fake page and a fake host: the user's own
//! last message of the kind asked is found and stated on a trusted card;
//! only a ticked click deletes it (never the model, a spoken "yes" or an
//! unticked click); the deletion is told to the next turn's app state
//! without the discussion's name; a site without delete gestures, no page,
//! or no message of the user's is refused, said; the request is routed to
//! it, never to the generated audio.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cs_server::page::{ChatMessage, PageElement, PageReport};
use cs_server::page_steps::PageDriver;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::studio::ApiResult;
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows, delete_message, generated_audio};
use cs_server::{StateChange, StateChangeKind};
use serde_json::{Value, json};

/// A page answering each action with the next report scripted for it (the
/// last one kept), recording the gestures.
#[derive(Default)]
struct Page {
    script: Mutex<HashMap<String, VecDeque<PageReport>>>,
    calls: Mutex<Vec<String>>,
}

impl Page {
    fn on(&self, action: &str, r: PageReport) {
        self.script
            .lock()
            .unwrap()
            .entry(action.into())
            .or_default()
            .push_back(r);
    }
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn clicks(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.starts_with("click"))
            .collect()
    }
}

#[async_trait]
impl PageDriver for Page {
    async fn run(&self, args: Value) -> ApiResult<PageReport> {
        let action = args["action"].as_str().unwrap_or_default().to_string();
        let target = args["target"].as_str().unwrap_or_default();
        self.calls
            .lock()
            .unwrap()
            .push(format!("{action} {target}").trim().to_string());
        let mut s = self.script.lock().unwrap();
        let q = s.entry(action.clone()).or_default();
        let mut r = if q.len() > 1 {
            q.pop_front().unwrap()
        } else {
            q.front().cloned().unwrap_or_default()
        };
        if r.status.is_empty() {
            r.status = match action.as_str() {
                "click" => "click_dispatched".into(),
                "hover" => "hover_events_dispatched".into(),
                _ => "ok".into(),
            };
        }
        Ok(r)
    }
    async fn pause(&self, _d: Duration) {}
}

fn msg(key: &str, kind: &str, side: &str, id: &str) -> ChatMessage {
    ChatMessage {
        key: key.into(),
        kind: kind.into(),
        side: Some(side.into()),
        text: if kind == "text" {
            format!("text {key}")
        } else {
            String::new()
        },
        time: Some("14:10".into()),
        id: Some(id.into()),
        duration_secs: (kind == "audio").then_some(7.0),
        author: None,
        marks: Vec::new(),
    }
}

fn el(id: &str, label: &str) -> PageElement {
    serde_json::from_value(json!({"id": id, "label": label, "role": "button"})).unwrap()
}

fn messages(title: &str, list: Vec<ChatMessage>) -> PageReport {
    PageReport {
        open_title: Some(title.into()),
        messages: list,
        ..PageReport::default()
    }
}

fn revealed(els: Vec<PageElement>) -> PageReport {
    PageReport {
        elements: els,
        ..PageReport::default()
    }
}

/// A WhatsApp discussion with Alice: the user's voice note, then Alice's
/// text; the page's menus as the shipped descriptor names them.
fn whatsapp_page() -> Page {
    let p = Page::default();
    let before = vec![
        msg("a1", "audio", "right", "row1"),
        msg("t1", "text", "left", "row2"),
    ];
    // Read for the card, read again before the gestures, read after.
    p.on("messages", messages("Alice Taylor", before.clone()));
    p.on("messages", messages("Alice Taylor", before));
    p.on(
        "messages",
        messages(
            "Alice Taylor",
            vec![
                msg("gone", "text", "right", "row1"),
                msg("t1", "text", "left", "row2"),
            ],
        ),
    );
    p.on("revealed", revealed(vec![el("menu", "Context menu")]));
    p.on(
        "revealed",
        revealed(vec![el("reply", "Reply"), el("del", "Delete")]),
    );
    p.on(
        "revealed",
        revealed(vec![
            el("me", "Delete for me"),
            el("all", "Delete for everyone"),
            el("no", "Cancel"),
        ]),
    );
    p
}

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    page: Arc<Page>,
    wf: Arc<Workflows>,
}

fn env(page: Page, site: Option<&str>) -> Env {
    let stage = Stage::new("en");
    let host = Arc::new(FakeHost::default());
    *host.shown_site.lock().unwrap() = site.map(String::from);
    let page = Arc::new(page);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(delete_message::Def { page: page.clone() }),
            Arc::new(generated_audio::Def {
                host: Arc::new(NoGenerated),
            }),
        ],
        Duration::from_secs(600),
    );
    Env {
        stage,
        host,
        page,
        wf,
    }
}

struct NoGenerated;

#[async_trait]
impl generated_audio::GeneratedHost for NoGenerated {
    async fn list(&self) -> Vec<generated_audio::GenItem> {
        Vec::new()
    }
    async fn export(&self, _id: &str) -> ApiResult<bool> {
        Ok(false)
    }
    async fn delete(&self, _id: &str) -> ApiResult<()> {
        Ok(())
    }
}

async fn settle() {
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

impl Env {
    async fn start(&self, kind: &str) -> ApiResult<Value> {
        self.start_with(json!({"kind": kind})).await
    }
    async fn start_with(&self, a: Value) -> ApiResult<Value> {
        let r = self
            .wf
            .start(delete_message::NAME, a.as_object().unwrap(), Origin::Click)
            .await
            .map(|o| o.view);
        settle().await;
        r
    }
    async fn step(&self) -> Option<String> {
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
    }
}

#[tokio::test]
async fn only_a_ticked_click_deletes_the_last_own_voice_message() {
    let e = env(whatsapp_page(), Some("web.whatsapp.com"));
    e.start("voice_message").await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("dm-confirm"));
    // The card states the discussion, the kind, its length and its time.
    let scene = e.scene();
    for want in [
        "Alice Taylor",
        "WhatsApp",
        "Your voice message, 7 s",
        "14:10",
    ] {
        assert!(scene.contains(want), "{want}: {scene}");
    }

    // A model, a spoken yes, an unticked click: nothing pressed.
    let id = e.wf.status().await.unwrap()["workflow_id"]
        .as_str()
        .unwrap()
        .to_string();
    for answer in [json!("confirm"), json!(true), json!({"confirm": true})] {
        let _ =
            e.wf.answer_from_model(Some(&id), Some("dm-confirm"), Some(&answer), None, None)
                .await;
    }
    for said in ["yes", "delete it", "confirm"] {
        let _ = e.wf.spoken(said).await;
    }
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert!(e.page.clicks().is_empty(), "{:?}", e.page.calls());
    assert_eq!(e.step().await.as_deref(), Some("dm-confirm"));

    // Ticked, then confirmed: the gestures, for everyone, never for me.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.page.clicks(), ["click menu", "click del", "click all"]);
    assert!(e.wf.status().await.is_none(), "over");
    let said = e.host.said.lock().unwrap().clone();
    assert!(
        said.iter()
            .any(|s| s == "The message is deleted for everyone."),
        "{said:?}"
    );
    // Told to the next turn: the site's id, the kind, the time shown, the
    // length; never the discussion's name.
    let changes = e.host.changes.lock().unwrap().clone();
    assert_eq!(changes.len(), 1, "{changes:?}");
    let c = &changes[0];
    assert_eq!(c.event, StateChangeKind::MessageDeleted);
    assert_eq!(c.id.as_deref(), Some("whatsapp"));
    assert_eq!(c.detail.as_deref(), Some("voice_message"));
    assert_eq!(c.shown_at.as_deref(), Some("14:10"));
    assert_eq!(c.secs, Some(7));
    let json = serde_json::to_string(c).unwrap();
    assert!(!json.contains("Alice"), "{json}");
}

#[tokio::test]
async fn keep_it_deletes_nothing() {
    let e = env(whatsapp_page(), Some("web.whatsapp.com"));
    e.start("voice_message").await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("dm-confirm"));
    e.wf.cancel(None).await.unwrap();
    settle().await;
    assert!(e.page.clicks().is_empty());
    assert!(e.wf.status().await.is_none());
    assert!(e.host.changes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn no_message_of_the_users_is_refused_said() {
    let p = Page::default();
    p.on(
        "messages",
        messages(
            "Alice Taylor",
            vec![
                msg("a2", "audio", "left", "row1"),
                msg("t1", "text", "right", "row2"),
            ],
        ),
    );
    let e = env(p, Some("web.whatsapp.com"));
    // A voice note asked: only a text of the user's.
    e.start("voice_message").await.unwrap();
    assert!(e.wf.status().await.is_none());
    let said = e.host.said.lock().unwrap().clone();
    assert!(
        said.iter().any(|s| s.contains("no voice message of yours")),
        "{said:?}"
    );
    assert!(e.page.clicks().is_empty());
}

#[tokio::test]
async fn a_site_without_gestures_or_no_page_is_refused_by_name() {
    // A user's descriptor of a site without delete gestures (none ships).
    let site = cs_server::messaging_sites::parse(
        "id = \"example\"
name = \"Example Chat\"
hosts = [\"chat.example.org\"]
open = \"https://chat.example.org/\"
said = [\"example chat\"]
[send]
audio = [\"document\"]
other = [\"document\"]
",
    )
    .unwrap();
    cs_server::messaging_sites::set_user(vec![site]);
    let e = env(Page::default(), Some("chat.example.org"));
    let err = e.start("any").await.unwrap_err();
    assert!(err.message.contains("Example Chat"), "{}", err.message);
    assert!(e.page.calls().is_empty());

    let e = env(Page::default(), None);
    let err = e.start("any").await.unwrap_err();
    assert!(
        err.message.contains("No discussion is open"),
        "{}",
        err.message
    );
    assert!(e.page.calls().is_empty());
}

#[tokio::test]
async fn deleting_a_sent_message_is_never_the_generated_audio() {
    let e = env(Page::default(), Some("web.whatsapp.com"));
    let fr = "supprime le dernier vocal";
    // The workflow list is in English here; the routing reads the words of
    // the request in the assistant's language.
    let wf_fr = Workflows::with(
        Stage::new("fr"),
        e.host.clone(),
        vec![
            Arc::new(delete_message::Def {
                page: e.page.clone(),
            }),
            Arc::new(generated_audio::Def {
                host: Arc::new(NoGenerated),
            }),
        ],
        Duration::from_secs(600),
    );
    for (wf, said) in [(&e.wf, "delete the last voice message"), (&wf_fr, fr)] {
        assert!(!wf.serves_request("generated_audio", said), "{said}");
        assert!(wf.serves_request(delete_message::NAME, said), "{said}");
    }
    // The app's own audio stays the generated audio's.
    assert!(e.wf.serves_request("generated_audio", "play the last audio"));
    assert!(
        !e.wf
            .serves_request(delete_message::NAME, "play the last audio")
    );
}

#[tokio::test]
async fn an_act_named_by_its_id_is_checked_in_code() {
    use cs_server::workflows::WorkflowHost;
    let sent = |secs: f64, title: &str| {
        StateChange::message_sent("web.whatsapp.com", "voice_message", Some(secs))
            .titled(Some(title))
    };
    let e = env(whatsapp_page(), Some("web.whatsapp.com"));
    e.host.record_change(sent(7.2, "Alice Taylor")); // #1
    e.host.record_change(sent(7.0, "Bob Miller")); // #2
    e.host.record_change(
        StateChange::watch_started("web.whatsapp.com", false).titled(Some("Alice Taylor")),
    ); // #3
    e.host.record_change(sent(31.0, "alice taylor")); // #4
    // What the history returned holds ids and handles, never the names.
    let told = serde_json::to_string(&*e.host.changes.lock().unwrap()).unwrap();
    assert!(!told.contains("Alice") && !told.contains("Bob"), "{told}");
    assert!(told.contains("\"discussion\":\"D2\""), "{told}");

    let err = e.start_with(json!({"act": "#99"})).await.unwrap_err();
    assert!(err.message.contains("no act #99"), "{}", err.message);
    let err = e.start_with(json!({"act": 3})).await.unwrap_err();
    assert!(
        err.message.contains("#3 is not a message"),
        "{}",
        err.message
    );

    // Sent in another discussion: refused, said, nothing pressed.
    e.start_with(json!({"act": "#2"})).await.unwrap();
    assert!(e.wf.status().await.is_none());
    // Of another length: no longer the last voice note of the user's.
    e.start_with(json!({"act": "#4"})).await.unwrap();
    assert!(e.wf.status().await.is_none());
    let said = e.host.said.lock().unwrap().clone();
    assert!(
        said.iter().any(|s| s.contains("another discussion")),
        "{said:?}"
    );
    assert!(
        said.iter().any(|s| s.contains("no longer your last")),
        "{said:?}"
    );
    assert!(e.page.clicks().is_empty());

    // The one sent here, of that length: the card, as for "the last one"
    // (a fresh page: each read above took one of the page's reports).
    let e = env(whatsapp_page(), Some("web.whatsapp.com"));
    e.host.record_change(sent(7.2, "Alice Taylor"));
    e.start_with(json!({"act": "#1", "kind": "any"}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("dm-confirm"));
    assert!(
        e.scene().contains("Your voice message, 7 s"),
        "{}",
        e.scene()
    );
}

/// A Discord discussion, drawn without sides: each run of messages under
/// its author's name. Hovering a row of the user's text reveals the edit
/// control; hovering any other row a reply control; every row the menu
/// control, whose menu and confirmation are labelled as the shipped
/// descriptor names them. Deleting removes the user's voice note.
#[derive(Default)]
struct SidelessPage {
    mine_texts: Vec<&'static str>,
    messages: Mutex<Vec<ChatMessage>>,
    /// What the last hover or press opened.
    open: Mutex<String>,
    calls: Mutex<Vec<String>>,
}

impl SidelessPage {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
    fn clicks(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.starts_with("click"))
            .collect()
    }
}

#[async_trait]
impl PageDriver for SidelessPage {
    async fn run(&self, args: Value) -> ApiResult<PageReport> {
        let action = args["action"].as_str().unwrap_or_default().to_string();
        let target = args["target"].as_str().unwrap_or_default().to_string();
        self.calls
            .lock()
            .unwrap()
            .push(format!("{action} {target}").trim().to_string());
        let mut r = PageReport::default();
        match action.as_str() {
            "messages" => {
                r = messages("Alice Taylor", self.messages.lock().unwrap().clone());
            }
            "hover" => {
                *self.open.lock().unwrap() = format!("row {target}");
                r.status = "hover_events_dispatched".into();
            }
            "revealed" => {
                let open = self.open.lock().unwrap().clone();
                r.elements = match open.as_str() {
                    "menu" => vec![el("reply", "Reply"), el("delmsg", "Delete Message")],
                    "confirm" => vec![el("no", "Cancel"), el("yes", "Delete")],
                    row => {
                        let row = row.trim_start_matches("row ");
                        let second = if self.mine_texts.contains(&row) {
                            el("edit", "Edit")
                        } else {
                            el("answer", "Reply")
                        };
                        vec![el("react", "Add Reaction"), second, el("more", "More")]
                    }
                };
                r.status = "revealed".into();
            }
            "click" => {
                let mut open = self.open.lock().unwrap();
                match target.as_str() {
                    "more" => *open = "menu".into(),
                    "delmsg" => *open = "confirm".into(),
                    "yes" => self.messages.lock().unwrap().retain(|m| m.kind != "audio"),
                    _ => {}
                }
                r.status = "click_dispatched".into();
            }
            _ => {}
        }
        Ok(r)
    }
    async fn pause(&self, _d: Duration) {}
}

fn by(key: &str, kind: &str, author: &str, row: &str) -> ChatMessage {
    let mut m = msg(key, kind, "left", row);
    m.side = None;
    m.author = Some(author.into());
    m
}

#[tokio::test]
async fn on_a_page_without_sides_the_users_voice_note_is_found_by_hovering_then_deleted() {
    // John (the user) wrote, Alice answered, John sent a voice note under
    // a new run of his, Alice wrote last.
    let p = SidelessPage {
        mine_texts: vec!["row1"],
        ..SidelessPage::default()
    };
    *p.messages.lock().unwrap() = vec![
        by("t1", "text", "John", "row1"),
        by("t2", "text", "Alice", "row2"),
        by("a1", "audio", "John", "row3"),
        by("t3", "text", "Alice", "row4"),
    ];
    let e = env_sideless(p);
    e.start("voice_message").await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("dm-confirm"));
    // Two hovers told the runs apart: Alice's last text (a reply control:
    // another's), then the user's text, whose edit control taught his
    // name. The voice note is not hovered to tell (it shows no edit).
    let calls = e.page.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("hover"))
            .collect::<Vec<_>>(),
        ["hover row4", "hover row1"]
    );
    assert!(
        e.page.clicks().is_empty(),
        "nothing pressed before the click"
    );
    assert!(
        e.scene().contains("Your voice message, 7 s"),
        "{}",
        e.scene()
    );

    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.page.clicks(), ["click more", "click delmsg", "click yes"]);
    let hovers: Vec<String> = e
        .page
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("hover"))
        .collect();
    assert_eq!(
        hovers,
        ["hover row4", "hover row1", "hover row3"],
        "the names learnt are kept: only the target hovered to delete it"
    );
    let said = e.host.said.lock().unwrap().clone();
    assert!(
        said.iter()
            .any(|s| s == "The message is deleted for everyone."),
        "{said:?}"
    );
}

#[tokio::test]
async fn on_a_page_without_sides_nothing_is_deleted_when_the_users_own_cannot_be_told() {
    // Only voice notes and others' texts: the user's name is never learnt.
    let p = SidelessPage::default();
    *p.messages.lock().unwrap() = vec![
        by("a1", "audio", "John", "row1"),
        by("t1", "text", "Alice", "row2"),
    ];
    let e = env_sideless(p);
    e.start("voice_message").await.unwrap();
    assert!(e.wf.status().await.is_none());
    let said = e.host.said.lock().unwrap().clone();
    assert!(
        said.iter().any(|s| s.contains("cannot tell your messages")),
        "{said:?}"
    );
    assert!(e.page.clicks().is_empty());
}

struct SidelessEnv {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    page: Arc<SidelessPage>,
    wf: Arc<Workflows>,
}

fn env_sideless(page: SidelessPage) -> SidelessEnv {
    let stage = Stage::new("en");
    let host = Arc::new(FakeHost::default());
    *host.shown_site.lock().unwrap() = Some("discord.com".into());
    let page = Arc::new(page);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(delete_message::Def { page: page.clone() })],
        Duration::from_secs(600),
    );
    SidelessEnv {
        stage,
        host,
        page,
        wf,
    }
}

impl SidelessEnv {
    async fn start(&self, kind: &str) -> ApiResult<Value> {
        let r = self
            .wf
            .start(
                delete_message::NAME,
                json!({"kind": kind}).as_object().unwrap(),
                Origin::Click,
            )
            .await
            .map(|o| o.view);
        settle().await;
        r
    }
    async fn step(&self) -> Option<String> {
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
    }
}
