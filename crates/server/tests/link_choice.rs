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

//! A video or audio link given to `clone_voice` with no excerpt: the user
//! chooses between isolating its voices (handed over to `isolate_voices`,
//! which comes back on cancel and carries the values gathered) and choosing
//! an excerpt (the link's range step). Said up front, on the step, by a
//! range, or clicked.

use cs_server::isolation::{FakeIsolation, IsolationHost};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::clone_voice::{LINK_ISOLATE, LINK_RANGE, link_use_said, said_range};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const LINK: &str = "https://media.example.org/watch?v=abc";

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    iso: Arc<FakeIsolation>,
    wf: Arc<Workflows>,
}

fn env(isolation: bool) -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let iso = Arc::new(FakeIsolation::new(FakeIsolation::sample(2)));
    if isolation {
        *host.isolation.lock().unwrap() = Some(iso.clone() as Arc<dyn IsolationHost>);
    }
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(cs_server::workflows::clone_voice::Def),
            Arc::new(cs_server::workflows::isolate_voices::Def),
        ],
        Duration::from_secs(600),
    );
    Env {
        stage,
        host,
        iso,
        wf,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
}

impl Env {
    /// Starts `clone_voice` with the name, language and model known
    /// unless given (the details and the model are then not asked).
    async fn start(&self, args: Value) -> Value {
        let mut args = args.as_object().unwrap().clone();
        for (k, v) in [
            ("name", "Carol"),
            ("language", "fr"),
            ("model", "omnivoice"),
        ] {
            args.entry(k).or_insert(v.into());
        }
        let v = self
            .wf
            .start("clone_voice", &args, Origin::Click)
            .await
            .unwrap()
            .view;
        settle().await;
        v
    }
    async fn click(&self, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: "answer".into(),
            name,
            value: Some(value),
        });
        settle().await;
    }
    async fn status(&self) -> Value {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf.status().await.unwrap_or(Value::Null)
    }
    async fn at(&self) -> (String, String) {
        let s = self.status().await;
        (
            s["workflow"].as_str().unwrap_or("").to_string(),
            s["step"]["id"].as_str().unwrap_or("").to_string(),
        )
    }
}

fn fixture(e: &Env, name: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/clone_voice")
        .join(name);
    let v = json!({"type": "scene", "rev": 1, "root": e.stage.scene(), "title": "t"});
    if std::env::var_os("STAGE_FIXTURES_WRITE").is_some() {
        std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
    } else if path.exists() {
        let on_disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk, v, "{name}");
    }
}

#[tokio::test]
async fn a_link_alone_asks_isolate_or_excerpt_and_isolate_hands_over_and_comes_back() {
    let e = env(true);
    let v = e.start(json!({"url": LINK, "name": "Bob"})).await;
    assert_eq!(v["step"]["id"], "video-way", "{v}");
    fixture(&e, "4b_video_way.json");
    // "Isole les voix": the link goes to isolate_voices.
    let out = e.wf.spoken("isole les voix").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    settle().await;
    let (wf, step) = e.at().await;
    assert_eq!(wf, "isolate_voices", "{step}");
    // Nothing missing to install: the fake isolates at once.
    assert!(
        e.iso
            .calls()
            .iter()
            .any(|c| c.starts_with(&format!("isolate {LINK}"))),
        "{:?}",
        e.iso.calls()
    );
    // The voice chosen hands back with what clone_voice had gathered.
    let out = e.wf.spoken("la deuxième").await.unwrap();
    assert_eq!(out.view["result"]["handover"]["voice"], 2);
    assert_eq!(out.view["result"]["handover"]["carry"]["name"], "Bob");
}

#[tokio::test]
async fn a_cancelled_isolation_comes_back_to_the_choice_and_excerpt_opens_the_range() {
    let e = env(true);
    *e.iso.missing.lock().unwrap() = vec![cs_server::isolation::NeededModel {
        id: "melband-roformer-vocals".into(),
        name: "Mel-Band RoFormer".into(),
        what: "for tests".into(),
        bytes: 1,
        licence: "MIT".into(),
        optional: false,
    }];
    e.start(json!({"url": LINK})).await;
    e.click(EventName::Select, json!(LINK_ISOLATE)).await;
    assert_eq!(e.at().await, ("isolate_voices".into(), "iso-offer".into()));
    e.wf.spoken("annule").await.unwrap();
    settle().await;
    // Back where the link was given, the choice asked again.
    assert_eq!(e.at().await, ("clone_voice".into(), "video-way".into()));
    e.click(EventName::Select, json!(LINK_RANGE)).await;
    let s = e.status().await;
    assert_eq!(s["step"]["id"], "video");
    assert!(s.to_string().contains(LINK), "{s}");
}

#[tokio::test]
async fn said_up_front_a_range_or_no_isolation_skip_the_question() {
    // Isolating said with the request: straight to the isolation.
    let e = env(true);
    e.start(json!({"url": LINK, "link_use": "isolate"})).await;
    assert_eq!(e.at().await.0, "isolate_voices");
    // A range given: the excerpt.
    let e = env(true);
    let v = e
        .start(json!({"url": LINK, "start": "1:05", "end": "1:15"}))
        .await;
    assert_eq!(v["step"]["id"], "video");
    let e = env(true);
    let v = e.start(json!({"url": LINK, "link_use": "range"})).await;
    assert_eq!(v["step"]["id"], "video");
    // No isolation on this host: the excerpt is the only way.
    let e = env(false);
    let v = e.start(json!({"url": LINK})).await;
    assert_eq!(v["step"]["id"], "video");
}

#[tokio::test]
async fn a_range_said_on_the_choice_fills_the_excerpt_and_a_link_typed_alone_asks() {
    let e = env(true);
    e.start(json!({"url": LINK})).await;
    e.wf.spoken("de 1:05 à 1:15").await.unwrap();
    settle().await;
    let s = e.status().await;
    assert_eq!(s["step"]["id"], "video");
    assert!(
        s.to_string().contains("1:05") && s.to_string().contains("1:15"),
        "{s}"
    );

    // The link typed alone on the link's form: the choice.
    let e = env(true);
    e.start(json!({"mode": "video"})).await;
    assert_eq!(e.at().await.1, "video");
    e.click(
        EventName::Submit,
        json!({"url": LINK, "start": "", "end": ""}),
    )
    .await;
    assert_eq!(e.at().await.1, "video-way");
    // With its times: imported, no question.
    let e = env(true);
    e.start(json!({"mode": "video"})).await;
    e.click(
        EventName::Submit,
        json!({"url": LINK, "start": "1:05", "end": "1:15"}),
    )
    .await;
    assert!(
        e.host
            .calls()
            .contains(&format!("import_video {LINK} 65 75")),
        "{:?}",
        e.host.calls()
    );
}

#[test]
#[allow(non_snake_case)]
fn what_to_do_with_a_link_is_read_in_code() {
    let (English, French) = (cs_lang::Lang::English, cs_lang::Lang::French);
    assert_eq!(
        link_use_said(French, "clone la voix de ce lien en isolant les voix"),
        Some(LINK_ISOLATE)
    );
    assert_eq!(
        link_use_said(French, "je choisis un extrait"),
        Some(LINK_RANGE)
    );
    assert_eq!(link_use_said(French, "de 1:05 à 1:15"), Some(LINK_RANGE));
    assert_eq!(
        link_use_said(English, "isolate the voices"),
        Some(LINK_ISOLATE)
    );
    assert_eq!(link_use_said(English, "clone Alice's voice"), None);
    assert_eq!(
        said_range("from 1:05 to 1:15."),
        Some(("1:05".into(), "1:15".into()))
    );
    assert_eq!(said_range("at 1:05"), None);
}
