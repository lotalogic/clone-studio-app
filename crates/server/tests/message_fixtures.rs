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

//! The stage fixtures of the generated audio list and of the voice
//! message's steps, as the side panel beside a web page shows them
//! (`npm run stage:narrow` renders every fixture at 380 px): the list (its
//! multi-selection checkboxes), the confirm as a voice note, as a file only, after
//! a failed recording and for several clips, the unknown outcome, the file
//! browser and the dictated text. Written with `STAGE_FIXTURES_WRITE=1`,
//! compared otherwise.

use async_trait::async_trait;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::studio::ApiResult;
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::generated_audio::{self, GenItem, GeneratedHost};
use cs_server::workflows::voice_message::{Def, FakeMessages, Sent};
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

struct Gen;

#[async_trait]
impl GeneratedHost for Gen {
    async fn list(&self) -> Vec<GenItem> {
        let it = |id: &str, voice: &str, secs: f64, text: &str| GenItem {
            id: id.into(),
            voice_id: voice.to_lowercase(),
            voice_name: voice.into(),
            text: text.into(),
            secs,
            at_ms: 1_764_000_000_000,
            // The first one was timed: its line says how long it took.
            gen_secs: (id == "g-1").then_some(3.4),
        };
        vec![
            it(
                "g-1",
                "Alice",
                12.0,
                "Hello, I am on my way and should be there in ten minutes at the latest.",
            ), // lang: sample
            it(
                "g-2",
                "John",
                23.4,
                "Thanks for the call, see you tomorrow.",
            ), // lang: sample
            it("g-3", "John", 7.0, "Yes."), // lang: sample
        ]
    }
    async fn export(&self, _: &str) -> ApiResult<bool> {
        Ok(false)
    }
    async fn delete(&self, _: &str) -> ApiResult<()> {
        Ok(())
    }
}

struct Env {
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
}

fn env(msgs: FakeMessages, host: FakeHost) -> Env {
    let stage = Stage::new("fr");
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(host),
        vec![
            Arc::new(Def::new(Arc::new(msgs))),
            Arc::new(generated_audio::Def {
                host: Arc::new(Gen),
            }),
        ],
        Duration::from_secs(600),
    );
    Env { stage, wf }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
}

impl Env {
    async fn start(&self, name: &str, args: Value) {
        self.wf
            .start(name, args.as_object().unwrap(), Origin::Model)
            .await
            .unwrap();
        settle().await;
    }
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
        let _ = self.wf.status().await;
    }
    fn first_of(&self, kind: &str) -> Option<String> {
        self.stage.scene().and_then(|s| {
            s.walk()
                .into_iter()
                .find(|n| n.kind == kind)
                .map(|n| n.id.clone())
        })
    }
}

fn fixture(name: &str, e: &Env) {
    fixture_in(name, e, None);
}

/// `tmp`: a scratch folder whose path the browser's crumbs show; its
/// parts are written as one neutral crumb label each.
fn fixture_in(name: &str, e: &Env, tmp: Option<&Path>) {
    let v = serde_json::to_value(cs_server::stage::protocol::ServerMsg::Scene {
        rev: 1,
        root: e.stage.scene(),
        title: Some("t".into()),
    })
    .unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/voice_message")
        .join(name);
    let mut v = json!({"type": "scene", "rev": 1, "root": v["root"], "title": v["title"]});
    assert!(!v["root"].is_null(), "{name}: no scene");
    if let Some(tmp) = tmp {
        // "/" and each part of the scratch folder.
        let parts = tmp.ancestors().count();
        scrub(&mut v["root"], parts);
    }
    os_words(&mut v);
    if std::env::var_os("STAGE_FIXTURES_WRITE").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
    } else if path.exists() {
        let on_disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk, v, "{name}");
    }
}

/// The fixtures hold macOS's words (Finder, a /Users path): another
/// platform's are mapped back, so one set of files serves every system.
fn os_words(n: &mut Value) {
    match n {
        Value::String(s) => {
            if let Some(c) = cs_server::os_words::canonical(s) {
                *s = c;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(os_words),
        Value::Object(o) => o.values_mut().for_each(os_words),
        _ => {}
    }
}

/// Crumbs the scratch folder has in the fixtures.
const SCRATCH_CRUMBS: usize = 8;

fn scrub(n: &mut Value, parts: usize) {
    if n["id"] == "files"
        && let Some(props) = n.get_mut("props")
    {
        if let Some(Value::Array(c)) = props.get_mut("crumbs") {
            // The scratch folder's depth differs per system and machine:
            // its crumbs become `SCRATCH_CRUMBS` neutral ones, the depth
            // the fixtures were written at, and the ids are counted again.
            let prefix = c
                .first()
                .and_then(|x| x["id"].as_str())
                .and_then(|id| id.rsplit_once('-'))
                .map(|(p, _)| p.to_string())
                .unwrap_or_default();
            let rest = c.split_off(parts.min(c.len()));
            c.clear();
            c.extend((0..SCRATCH_CRUMBS).map(|_| json!({"label": "tmp"})));
            c.extend(rest);
            for (i, x) in c.iter_mut().enumerate() {
                x["id"] = json!(format!("{prefix}-{i}"));
            }
        }
        // Written now: a fixed date.
        if let Some(Value::Array(es)) = props.get_mut("entries") {
            for x in es {
                x["modified"] = json!(1_764_000_000);
            }
        }
    }
    if let Some(Value::Array(children)) = n.get_mut("children") {
        for c in children {
            scrub(c, parts);
        }
    }
}

#[tokio::test]
async fn the_generated_audio_list_and_its_multi_selection() {
    let e = env(FakeMessages::default(), FakeHost::default());
    e.start("generated_audio", json!({})).await;
    fixture("gen_list.json", &e);
    // The multi-selection is the page's own (checkboxes on a `select:
    // multi` list); the host keeps the lines chosen, not the scene.
    let list = e.first_of("list").expect("a list");
    e.click(&list, EventName::Select, json!(["g0", "g2"])).await;
    assert_eq!(e.wf.status().await.unwrap()["step"]["id"], "gen-list");
}

#[tokio::test]
async fn the_confirm_in_each_form() {
    let e = env(FakeMessages::default(), FakeHost::default());
    e.start(
        "send_voice_message",
        json!({"record_control": "r1", "chat": "h1", "text": "On my way, see you soon."}), // lang: sample
    )
    .await;
    fixture("vm_confirm_voice.json", &e);

    let e = env(
        FakeMessages {
            no_record: true,
            ..FakeMessages::default()
        },
        FakeHost::default(),
    );
    e.start("send_voice_message", json!({"text": "On my way."})) // lang: sample
        .await;
    fixture("vm_confirm_file_only.json", &e);

    let msgs = FakeMessages::default();
    *msgs.recording_fails.lock().unwrap() = 1;
    let e = env(msgs, FakeHost::default());
    e.start(
        "send_voice_message",
        json!({"record_control": "r1", "text": "On my way."}), // lang: sample
    )
    .await;
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    fixture("vm_confirm_after_failure.json", &e);

    let host = FakeHost::default();
    *host.chats.lock().unwrap() = Some(vec!["Alice Taylor".into()]);
    let msgs = FakeMessages {
        generated: vec![
            ("g-1".into(), 3.0, "One".into()),   // lang: sample
            ("g-2".into(), 4.0, "Two".into()),   // lang: sample
            ("g-3".into(), 5.0, "Three".into()), // lang: sample
        ],
        ..FakeMessages::default()
    };
    let e = env(msgs, host);
    e.start(
        "send_voice_message",
        json!({"audio": ["g-1", "g-2", "g-3"], "to": "Alice", "site": "whatsapp"}),
    )
    .await;
    fixture("vm_confirm_several.json", &e);
}

#[tokio::test]
async fn the_outcome_the_text_and_the_file_browser() {
    let msgs = FakeMessages::default();
    *msgs.send_result.lock().unwrap() = Ok(Sent {
        secs: 4.0,
        verified: false,
    });
    let e = env(msgs, FakeHost::default());
    e.start(
        "send_voice_message",
        json!({"record_control": "r1", "text": "On my way."}), // lang: sample
    )
    .await;
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    fixture("vm_unknown.json", &e);

    let e = env(FakeMessages::default(), FakeHost::default());
    e.start("send_voice_message", json!({"record_control": "r1"}))
        .await;
    fixture("vm_text.json", &e);

    // The browser on a fixed tree (its names only are shown).
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let music = root.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    for n in [
        "Voice note 1.ogg",
        "Interview with a long file name, part two.m4a",
        "notes.txt",
    ] {
        std::fs::write(music.join(n), b"x").unwrap();
    }
    let host = FakeHost::default();
    *host.browse_root.lock().unwrap() = Some(root.clone());
    *host.start.lock().unwrap() = Some(music.clone());
    let e = env(FakeMessages::default(), host);
    e.start(
        "send_voice_message",
        json!({"file": true, "to": "Alice", "site": "whatsapp"}),
    )
    .await;
    settle().await;
    let scene = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(scene.contains("Voice note 1.ogg"), "{scene}");
    let real = dir.path().canonicalize().unwrap();
    fixture_in("vm_file_browser.json", &e, Some(&real));
}
