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

//! Paste to the assistant (`docs/stage.md`, "Paste"): the upload route and
//! its checks, the scene a paste gets, the held secret, the image a brain
//! cannot see, the brain's analysis, and a paste while a workflow step
//! waits for a link.

use cs_server::TokenCell;
use cs_server::stage::paste::{
    BrainFacts, PASTE_ROOT, PasteAction, PasteState, PasteStore, PasteView, Pasted, TextKind,
};
use cs_server::stage::protocol::{ClientMsg, EventName, Node};
use cs_server::stage::{Framing, PasteHost, Stage, StaticFiles};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TOKEN: &str = "paste-test-token-0123456789abcdef";

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    b
}

#[derive(Default)]
struct FakePaste {
    leaves: bool,
    sees: bool,
    analysed: Mutex<Vec<PasteView>>,
    acted: Mutex<Vec<(String, Option<TextKind>)>>,
    said: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl PasteHost for FakePaste {
    async fn brain(&self) -> BrainFacts {
        BrainFacts {
            name: "Claude (API)".into(),
            leaves_machine: self.leaves,
            sees_images: self.sees,
        }
    }
    async fn analyse(&self, view: PasteView) {
        self.analysed.lock().unwrap().push(view);
    }
    async fn act(&self, _p: Arc<Pasted>, kind: Option<TextKind>, a: PasteAction) {
        self.acted.lock().unwrap().push((a.id, kind));
    }
    async fn say(&self, text: &str) {
        self.said.lock().unwrap().push(text.into());
    }
}

struct Env {
    stage: Arc<Stage>,
    store: Arc<PasteStore>,
    host: Arc<FakePaste>,
    _dir: tempfile::TempDir,
}

fn env(leaves: bool, sees: bool) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let stage = Stage::new("fr");
    let store = PasteStore::new(dir.path().join("pasted"));
    stage.set_paste_store(store.clone());
    let host = Arc::new(FakePaste {
        leaves,
        sees,
        ..Default::default()
    });
    stage.set_paste_host(host.clone());
    Env {
        stage,
        store,
        host,
        _dir: dir,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

fn press(stage: &Arc<Stage>, id: &str, name: EventName, value: Value) {
    stage.on_client(ClientMsg::Event {
        rev: stage.rev(),
        id: id.into(),
        name,
        value: Some(value),
    });
}

#[tokio::test]
async fn the_upload_route_checks_token_origin_host_type_and_bytes() {
    let e = env(false, false);
    let s = cs_server::stage::start(
        e.stage.clone(),
        0,
        TokenCell::new(TOKEN),
        StaticFiles::Placeholder,
        Framing::none(),
    )
    .await
    .unwrap();
    let port = s.addr().port();
    let url = format!("http://127.0.0.1:{port}/stage/paste");
    let ours = format!("http://127.0.0.1:{port}");
    let c = reqwest::Client::new();
    let post = |origin: Option<&str>, token: Option<&str>, kind: &str, body: Vec<u8>| {
        let mut r = c.post(&url).header("content-type", kind).body(body);
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        if let Some(t) = token {
            r = r.header("authorization", format!("Bearer {t}"));
        }
        r
    };
    let status = |r: reqwest::Response| r.status().as_u16();
    // No token, a wrong one, no Origin, another site: refused.
    assert_eq!(
        status(
            post(Some(&ours), None, "text/plain", b"x".to_vec())
                .send()
                .await
                .unwrap()
        ),
        401
    );
    assert_eq!(
        status(
            post(Some(&ours), Some("nope"), "text/plain", b"x".to_vec())
                .send()
                .await
                .unwrap()
        ),
        401
    );
    assert_eq!(
        status(
            post(None, Some(TOKEN), "text/plain", b"x".to_vec())
                .send()
                .await
                .unwrap()
        ),
        403
    );
    assert_eq!(
        status(
            post(
                Some("https://evil.example"),
                Some(TOKEN),
                "text/plain",
                b"x".to_vec()
            )
            .send()
            .await
            .unwrap()
        ),
        403
    );
    let r = post(Some(&ours), Some(TOKEN), "text/plain", b"x".to_vec())
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(status(r), 403, "DNS rebinding");
    // Types and bytes.
    assert_eq!(
        status(
            post(
                Some(&ours),
                Some(TOKEN),
                "application/pdf",
                b"%PDF".to_vec()
            )
            .send()
            .await
            .unwrap()
        ),
        415
    );
    assert_eq!(
        status(
            post(Some(&ours), Some(TOKEN), "image/jpeg", png(2, 2))
                .send()
                .await
                .unwrap()
        ),
        400
    );
    let mut big = png(2, 2);
    big.resize(cs_server::stage::paste::MAX_IMAGE_BYTES + 10, 0);
    let r = post(Some(&ours), Some(TOKEN), "image/png", big)
        .send()
        .await
        .unwrap();
    assert!([413, 400].contains(&status(r)));
    // A good image: stored, served back with the token only.
    let r = post(Some(&ours), Some(TOKEN), "image/png", png(40, 30))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let id = r.json::<Value>().await.unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(e.store.get(&id).is_some());
    let img = format!("http://127.0.0.1:{port}/stage/paste/{id}");
    assert_eq!(c.get(&img).send().await.unwrap().status(), 401);
    let r = c
        .get(&img)
        .header("authorization", format!("Bearer {TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(r.bytes().await.unwrap().to_vec(), png(40, 30));
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/paste/pnothere"))
        .header("authorization", format!("Bearer {TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    s.stop().await;
}

#[tokio::test]
async fn a_text_paste_is_shown_then_given_to_the_brain() {
    let e = env(true, true);
    let p = e
        .store
        .store("text/plain", b"https://lemonde.fr/article")
        .unwrap();
    e.stage.on_client(ClientMsg::Paste { id: p.id.clone() });
    settle().await;
    let scene = e.stage.scene().unwrap();
    assert_eq!(scene.id, PASTE_ROOT);
    assert!(scene.walk().iter().all(|n| n.trusted));
    assert_eq!(e.host.analysed.lock().unwrap().len(), 1);
    assert!(scene.find("paste-sent").is_some(), "the brain is named");
    // The brain's analysis: shown, its suggestions as more options.
    e.stage
        .paste_analysis(
            "Un article du Monde.",
            &["Le résumer en trois points".into()],
        )
        .unwrap();
    let scene = e.stage.scene().unwrap();
    assert_eq!(
        scene.find("paste-analysis").unwrap().props["text"],
        "Un article du Monde."
    );
    let options = scene.find("paste-actions").unwrap().props["options"].clone();
    assert!(options.as_array().unwrap().iter().any(|o| o["id"] == "m1"));
    // A click on an action goes to the host with what code saw.
    press(&e.stage, "paste-actions", EventName::Select, json!("open"));
    settle().await;
    let acted = e.host.acted.lock().unwrap().clone();
    assert_eq!(
        acted,
        vec![(
            "open".to_string(),
            Some(TextKind::Url("https://lemonde.fr/article".into()))
        )]
    );
    // An option that is not on the scene is refused before it reaches the host.
    press(
        &e.stage,
        "paste-actions",
        EventName::Select,
        json!("delete-everything"),
    );
    settle().await;
    assert_eq!(e.host.acted.lock().unwrap().len(), 1);
    // Close: the scene goes, the analysis tool has nothing to write on.
    press(&e.stage, "paste-close", EventName::Press, Value::Null);
    settle().await;
    assert!(e.stage.scene().is_none());
    assert!(e.stage.paste_analysis("x", &[]).is_err());
}

#[tokio::test]
async fn a_secret_is_held_until_the_user_sends_it() {
    let e = env(true, true);
    let p = e
        .store
        .store(
            "text/plain",
            b"sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
        )
        .unwrap();
    e.stage.on_paste(&p.id);
    settle().await;
    assert_eq!(e.stage.paste_view().unwrap().state, PasteState::SecretHeld);
    assert!(
        e.host.analysed.lock().unwrap().is_empty(),
        "not sent by itself"
    );
    assert_eq!(e.host.said.lock().unwrap().len(), 1);
    let shown = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(!shown.contains("AbCdEfGh"), "masked on screen");
    // The model cannot write on it either.
    assert!(e.stage.paste_analysis("a key", &[]).is_err());
    press(&e.stage, "paste-actions", EventName::Select, json!("send"));
    settle().await;
    assert_eq!(e.host.analysed.lock().unwrap().len(), 1);

    // Not sent: stays on screen only.
    let p = e
        .store
        .store("text/plain", b"password = hunter2hunter2")
        .unwrap();
    e.stage.on_paste(&p.id);
    settle().await;
    press(
        &e.stage,
        "paste-actions",
        EventName::Select,
        json!("dont-send"),
    );
    settle().await;
    assert_eq!(e.stage.paste_view().unwrap().state, PasteState::NotSent);
    assert_eq!(e.host.analysed.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_image_a_brain_cannot_see_is_shown_with_the_way_out() {
    let e = env(false, false);
    let p = e.store.store("image/png", &png(10, 10)).unwrap();
    e.stage.on_paste(&p.id);
    settle().await;
    let view = e.stage.paste_view().unwrap();
    assert_eq!(view.state, PasteState::CannotSee);
    assert!(e.host.analysed.lock().unwrap().is_empty());
    assert_eq!(e.host.said.lock().unwrap().len(), 1);
    let scene = e.stage.scene().unwrap();
    assert_eq!(
        scene.find("paste-image").unwrap().props["paste"],
        p.id.as_str()
    );
    press(
        &e.stage,
        "paste-actions",
        EventName::Select,
        json!("switch-brain"),
    );
    settle().await;
    assert_eq!(e.host.acted.lock().unwrap()[0].0, "switch-brain");
    // A model scene may show the pasted image that is on screen.
    let ok = e.stage.show(
        &json!({"id": "i", "type": "image", "props": {"paste": p.id, "alt": "x"}}),
        None,
        cs_server::stage::scene::Allow::Blocks,
    );
    assert!(ok.is_ok(), "{ok:?}");
}

#[tokio::test]
async fn a_model_cannot_name_an_image_it_was_not_given() {
    let e = env(false, true);
    let r = e.stage.show(
        &json!({"id": "i", "type": "image", "props": {"paste": "pdeadbeef", "alt": "x"}}),
        None,
        cs_server::stage::scene::Allow::Blocks,
    );
    assert!(r.is_err());
    let r = e.stage.show(
        &json!({"id": "i", "type": "image", "props": {"paste": "https://evil.example/x.png", "alt": "x"}}),
        None,
        cs_server::stage::scene::Allow::Blocks,
    );
    assert!(r.is_err());
}

#[tokio::test]
async fn a_link_pasted_while_a_step_waits_fills_its_field() {
    let e = env(true, true);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    assert!(e.stage.begin_workflow(tx));
    let step = Node::trusted("wf-step", "stack").child(
        Node::trusted("video-form", "form")
            .prop(
                "fields",
                json!([
                    {"id": "url", "kind": "text", "label": "Lien YouTube"},
                    {"id": "start", "kind": "text", "label": "Début"}
                ]),
            )
            .prop("submitLabel", "Continuer"),
    );
    e.stage.show_host(step, Some("Nouvelle voix".into()));
    let p = e
        .store
        .store("text/plain", b"https://www.youtube.com/watch?v=abc")
        .unwrap();
    e.stage.on_paste(&p.id);
    settle().await;
    let form = e.stage.scene().unwrap().find("video-form").unwrap().clone();
    assert_eq!(
        form.props["fields"][0]["value"],
        "https://www.youtube.com/watch?v=abc"
    );
    assert!(
        e.host.analysed.lock().unwrap().is_empty(),
        "not a new paste"
    );
    // Something else: the step stays, nothing is sent.
    let p = e.store.store("text/plain", b"Bonjour").unwrap();
    e.stage.on_paste(&p.id);
    settle().await;
    assert_eq!(e.stage.scene().unwrap().id, "wf-step");
    assert!(e.host.analysed.lock().unwrap().is_empty());
}
