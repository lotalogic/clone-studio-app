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

//! Taking up again what was under way when the app closed: a resumable
//! workflow leaves its point with the host while it runs (never a
//! consent), forgets it when it ends, and `resume_work` starts it again
//! with those values.

use cs_server::isolation::{FakeIsolation, IsolationHost, NeededModel};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

fn env() -> (Arc<Stage>, Arc<FakeHost>, Arc<Workflows>) {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let iso = FakeIsolation::new(FakeIsolation::sample(2));
    // A model to install first: the workflow waits on its offer.
    *iso.missing.lock().unwrap() = vec![NeededModel {
        id: "campplus-voxceleb".into(),
        name: "campplus-voxceleb".into(),
        what: "for tests".into(),
        bytes: 1000,
        licence: "MIT".into(),
        optional: false,
    }];
    *host.isolation.lock().unwrap() = Some(Arc::new(iso) as Arc<dyn IsolationHost>);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(cs_server::workflows::clone_voice::Def),
            Arc::new(cs_server::workflows::isolate_voices::Def),
        ],
        Duration::from_secs(600),
    );
    (stage, host, wf)
}

async fn event(stage: &Arc<Stage>, name: EventName, value: &str) {
    stage.on_client(ClientMsg::Event {
        rev: stage.rev(),
        id: "answer".into(),
        name,
        value: Some(Value::String(value.into())),
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
}

async fn step(wf: &Workflows) -> Option<String> {
    wf.status()
        .await
        .and_then(|s| s["step"]["id"].as_str().map(String::from))
}

#[tokio::test]
async fn an_interrupted_isolation_is_kept_then_taken_up_again() {
    let (_stage, host, wf) = env();
    let url = "https://youtu.be/LtzgAqzXAM8?t=10";
    wf.start(
        "isolate_voices",
        json!({"url": url}).as_object().unwrap(),
        Origin::Click,
    )
    .await
    .unwrap();
    assert_eq!(step(&wf).await.as_deref(), Some("iso-offer"));
    let point = host
        .resume
        .lock()
        .unwrap()
        .clone()
        .expect("kept while it runs");
    assert_eq!(point.workflow, "isolate_voices");
    assert_eq!(point.args["url"], url);
    assert!(point.args.get("voices").is_none(), "not a parameter");

    // The app closes here; at the next launch, a new engine offers it.
    let (stage, host, wf) = env();
    let args = json!({"workflow": point.workflow, "args": point.args});
    wf.start("resume_work", args.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    assert_eq!(step(&wf).await.as_deref(), Some("resume"));
    assert!(
        host.resume.lock().unwrap().is_none(),
        "the offer keeps nothing"
    );
    event(&stage, EventName::Select, "resume").await;
    // The link is not asked again: straight to the install offer.
    assert_eq!(step(&wf).await.as_deref(), Some("iso-offer"));
    assert_eq!(
        host.resume.lock().unwrap().as_ref().unwrap().args["url"],
        url
    );
    // Its end forgets it.
    event(&stage, EventName::Press, "cancel").await;
    assert!(!wf.active().await);
    assert!(host.resume.lock().unwrap().is_none());
}

#[tokio::test]
async fn left_it_starts_nothing() {
    let (stage, host, wf) = env();
    let args = json!({"workflow": "isolate_voices", "args": {"url": "https://youtu.be/x"}});
    wf.start("resume_work", args.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    event(&stage, EventName::Select, "discard").await;
    assert!(!wf.active().await);
    assert!(host.resume.lock().unwrap().is_none());
}

#[tokio::test]
async fn a_spoken_yes_takes_it_up() {
    let (_stage, _host, wf) = env();
    let args = json!({"workflow": "isolate_voices", "args": {"url": "https://youtu.be/x"}});
    wf.start("resume_work", args.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    wf.spoken("reprends").await.unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(step(&wf).await.as_deref(), Some("iso-offer"));
}

#[tokio::test]
async fn an_isolation_sent_to_the_background_frees_the_stage_then_opens_its_result() {
    use cs_engine::downloads::{Done, VideoRecall};
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let mut iso = FakeIsolation::new(FakeIsolation::sample(2));
    iso.secs = 1.0;
    let iso = Arc::new(iso);
    *host.isolation.lock().unwrap() = Some(iso.clone() as Arc<dyn IsolationHost>);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(cs_server::workflows::isolate_voices::Def)],
        Duration::from_secs(600),
    );
    let url = "https://youtu.be/LtzgAqzXAM8?t=10";
    let w2 = wf.clone();
    let run = tokio::spawn(async move {
        w2.start(
            "isolate_voices",
            json!({"url": url}).as_object().unwrap(),
            Origin::Click,
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let bar = stage.scene().unwrap();
    let label = bar.find("answer").unwrap().props["background"].clone();
    assert_eq!(label, "Continuer en arrière-plan");
    event(&stage, EventName::Press, "background").await;
    let out = tokio::time::timeout(Duration::from_millis(500), run)
        .await
        .expect("the step lets go at once")
        .unwrap()
        .unwrap();
    assert_eq!(out.view["done"], true, "{:?}", out.view);
    assert!(out.say.unwrap().contains("arrière-plan"));
    assert!(!wf.active().await, "the stage is free");
    assert!(host.resume.lock().unwrap().is_some(), "kept until it ends");
    let strip = stage.current_work().expect("a strip says it goes on");
    assert!(strip.starts_with("En arrière-plan"), "{strip}");
    // The work ends by itself and tells the host how to show it.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let calls = host.calls.lock().unwrap().clone();
    let done = calls
        .iter()
        .find(|c| c.starts_with("background done: isolate_voices"))
        .unwrap_or_else(|| panic!("{calls:?}"));
    assert!(done.contains(r#""reuse":"reuse""#), "{done}");
    assert!(
        stage.current_work().is_none(),
        "the strip goes with the work"
    );
    let args: serde_json::Map<String, Value> =
        serde_json::from_str(done.trim_start_matches("background done: isolate_voices ")).unwrap();
    // Started with those, it opens the stored result: nothing recomputed.
    *iso.recall.lock().unwrap() = Some(VideoRecall {
        done: Some(Done {
            at_ms: 1,
            voices: Some(2),
            result_id: Some("0123456789abcdef01234567".into()),
        }),
        ..Default::default()
    });
    let before = iso.calls.lock().unwrap().len();
    wf.start("isolate_voices", &args, Origin::Click)
        .await
        .unwrap();
    assert_eq!(step(&wf).await.as_deref(), Some("iso-result"));
    let after = iso.calls.lock().unwrap()[before..].to_vec();
    assert!(after.iter().any(|c| c.starts_with("reopen ")), "{after:?}");
    assert!(
        !after.iter().any(|c| c.starts_with("isolate ")),
        "{after:?}"
    );
}

#[tokio::test]
async fn said_in_the_background_lets_go_too() {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let mut iso = FakeIsolation::new(FakeIsolation::sample(2));
    iso.secs = 30.0;
    *host.isolation.lock().unwrap() = Some(Arc::new(iso) as Arc<dyn IsolationHost>);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(cs_server::workflows::isolate_voices::Def)],
        Duration::from_secs(600),
    );
    let w2 = wf.clone();
    tokio::spawn(async move {
        w2.start(
            "isolate_voices",
            json!({"url": "https://youtu.be/LtzgAqzXAM8?t=10"})
                .as_object()
                .unwrap(),
            Origin::Click,
        )
        .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    wf.spoken("continue en arrière-plan").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!wf.active().await);
    // "Cancel everything" still stops it.
    wf.cancel_everything().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let calls = host.calls.lock().unwrap().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("background done: isolate_voices failed")),
        "{calls:?}"
    );
}
