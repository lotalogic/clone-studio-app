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

//! `isolate_voices` with a fake host: install prompts, cancel while it
//! works, one voice, none, many, spoken choices, and the hand-over to
//! `clone_voice` with its consent untouched. Writes the stage fixtures of
//! its scenes (`STAGE_FIXTURES_WRITE=1`).

use cs_server::isolation::{FakeIsolation, IsolationHost, NeededModel};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, VoiceText, Workflows};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    iso: Arc<FakeIsolation>,
    wf: Arc<Workflows>,
}

fn env(iso: FakeIsolation) -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let iso = Arc::new(iso);
    *host.isolation.lock().unwrap() = Some(iso.clone() as Arc<dyn IsolationHost>);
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
    tokio::time::sleep(Duration::from_millis(60)).await;
}

impl Env {
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
    }
    async fn step(&self) -> Option<String> {
        // Every step shown so far accepts its own live updates.
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    async fn start(&self, args: Value) -> Value {
        self.wf
            .start("isolate_voices", args.as_object().unwrap(), Origin::Click)
            .await
            .unwrap()
            .view
    }
}

fn needed(id: &str, optional: bool) -> NeededModel {
    NeededModel {
        id: id.into(),
        name: id.into(),
        what: "for tests".into(),
        bytes: 913_106_900,
        licence: "MIT".into(),
        optional,
    }
}

fn fixture(name: &str, v: &Value) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/isolate_voices")
        .join(name);
    let v = json!({"type": "scene", "rev": 1, "root": v["root"], "title": v["title"]});
    if std::env::var_os("STAGE_FIXTURES_WRITE").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
    } else if path.exists() {
        let on_disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk, v, "{name}");
    }
}

fn scene_json(e: &Env) -> Value {
    serde_json::to_value(cs_server::stage::protocol::ServerMsg::Scene {
        rev: 1,
        root: e.stage.scene(),
        title: Some("t".into()),
    })
    .unwrap()
}

#[tokio::test]
async fn installs_then_isolates_then_hands_one_voice_to_clone_voice() {
    let iso = FakeIsolation::new(FakeIsolation::sample(2));
    *iso.missing.lock().unwrap() = vec![
        needed("melband-roformer-vocals", false),
        needed("sortformer-4spk-v2.1", true),
    ];
    let e = env(iso);
    let v = e.start(json!({})).await;
    assert_eq!(v["step"]["id"], "iso-link");
    fixture("1_link.json", &scene_json(&e));
    // A pasted link (a value) moves on.
    e.click(
        "answer",
        EventName::Submit,
        json!({"url": "https://youtu.be/LtzgAqzXAM8?t=47", "start": "", "end": ""}),
    )
    .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-offer"));
    fixture("2_offer.json", &scene_json(&e));
    // Downloading accepts the licence: neither a spoken yes, nor a press
    // without the box ticked, starts it.
    let _ = e.wf.spoken("oui").await;
    assert_eq!(e.step().await.as_deref(), Some("iso-offer"));
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-offer"));
    assert!(!e.iso.calls().iter().any(|c| c.starts_with("install")));
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    // The optional one next: skipped.
    assert_eq!(e.step().await.as_deref(), Some("iso-offer"));
    e.click("answer", EventName::Press, json!("cancel")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
    fixture("3_result.json", &scene_json(&e));
    let calls = e.iso.calls();
    assert!(
        calls.contains(&"install melband-roformer-vocals".to_string()),
        "{calls:?}"
    );
    assert!(!calls.iter().any(|c| c.contains("sortformer")));
    assert!(
        calls
            .iter()
            .any(|c| c == "isolate https://youtu.be/LtzgAqzXAM8?t=47 47 167 fr"),
        "{calls:?}"
    );
    // The honest line is there; the set-aside group is folded.
    let scene = e.stage.scene().unwrap();
    assert!(scene.find("iso-honesty").is_some());
    assert!(scene.find("iso-discarded").is_some());
    // "écoute la voix 1" plays it, in code: the clip that will be cloned.
    let out = e.wf.spoken("écoute la voix 1").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert!(
        e.host
            .calls()
            .contains(&"play Isolation(Reference(1))".to_string()),
        "{:?}",
        e.host.calls()
    );
    // Its player shows it playing, until the sound ends.
    let state = |e: &Env| {
        e.stage
            .scene()
            .unwrap()
            .find("voice-1-play")
            .map(|n| n.props["state"].clone())
    };
    assert_eq!(state(&e), Some(json!("playing")));
    // "la deuxième" picks voice 2: the workflow ends, clone_voice is
    // started by the host with the hand-over (as the app's workflow_done).
    let out = e.wf.spoken("la deuxième").await.unwrap();
    assert_eq!(out.view["result"]["handover"]["voice"], 2);
    // The hand-over carries the language: clone_voice opens at the name.
    assert_eq!(out.view["result"]["handover"]["language"], "fr");
    assert!(!e.wf.active().await);
    let mut args = Map::new();
    args.insert(
        "isolation".into(),
        out.view["result"]["handover"]["isolation"].clone(),
    );
    args.insert("isolated_voice".into(), json!(2));
    args.insert("language".into(), json!("fr"));
    args.insert("model".into(), json!("omnivoice"));
    let v =
        e.wf.start("clone_voice", &args, Origin::Click)
            .await
            .unwrap()
            .view;
    assert!(
        e.iso
            .calls()
            .iter()
            .any(|c| c == "use_voice 0123456789abcdef01234567 2")
    );
    // The details are asked (name prefilled), then the transcript check:
    // no take, no review, no cleaning.
    assert_eq!(v["step"]["id"], "details");
    // ConfirmField pre-filled with the proposed name ("Voix 2 de la vidéo"):
    // saying a replacement updates the field, and saying "oui" confirms it.
    assert_eq!(
        v["step"]["prompt"],
        "« Voix 2 de la vidéo », c’est bien ça ?"
    );
    let out = e.wf.spoken("Le pilote").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(e.step().await.as_deref(), Some("details"));
    let out = e.wf.spoken("oui").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(e.step().await.as_deref(), Some("transcript"));
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["name"], "Pilote");
    e.click(
        "answer",
        EventName::Submit,
        json!({"text": "Faut parfois savoir courir."}),
    )
    .await;
    // The consent of a video excerpt, by click only.
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    let scene = e.stage.scene().unwrap();
    let consent = serde_json::to_string(&scene).unwrap();
    assert!(consent.contains("cette vidéo"), "{consent}");
    let out = e.wf.spoken("oui je consens").await;
    assert!(out.is_none() || e.host.created.lock().unwrap().is_empty());
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert!(
        e.host.created.lock().unwrap().is_empty(),
        "no tick, no voice"
    );
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].name, "Pilote");
    assert!(matches!(&created[0].text, Some(VoiceText::Transcript(t)) if t.starts_with("Faut")));
    assert!(
        !e.host.calls().iter().any(|c| c == "clean"),
        "no cleaning after a separator"
    );
}

#[tokio::test]
async fn a_required_model_declined_ends_it_and_nothing_runs() {
    let iso = FakeIsolation::new(FakeIsolation::sample(2));
    *iso.missing.lock().unwrap() = vec![needed("campplus-voxceleb", false)];
    let e = env(iso);
    e.start(json!({"url": "https://youtu.be/LtzgAqzXAM8"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-offer"));
    e.click("answer", EventName::Press, json!("cancel")).await;
    assert!(!e.wf.active().await);
    // Only the download memory was asked about the link: nothing ran.
    assert!(
        e.iso.calls().iter().all(|c| c.starts_with("recall ")),
        "{:?}",
        e.iso.calls()
    );
}

#[tokio::test]
async fn cancel_while_it_works_goes_back_to_the_link() {
    let mut iso = FakeIsolation::new(FakeIsolation::sample(2));
    iso.secs = 30.0;
    let e = env(iso);
    let e = Arc::new(e);
    let e2 = e.clone();
    let run = tokio::spawn(async move {
        e2.start(json!({"url": "https://youtu.be/LtzgAqzXAM8?t=10"}))
            .await
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The progress bar's Cancel.
    let scene = e.stage.scene().unwrap();
    assert_eq!(scene.find("answer").unwrap().props["cancellable"], true);
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "answer".into(),
        name: EventName::Dismiss,
        value: None,
    });
    let v = tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(v["step"]["id"], "iso-link");
    assert!(e.iso.calls().contains(&"isolate cancelled".to_string()));
    // "annule" then ends the workflow.
    e.wf.spoken("annule").await.unwrap();
    assert!(!e.wf.active().await);
}

#[tokio::test]
async fn one_voice_none_and_many() {
    // One voice.
    let e = env(FakeIsolation::new(FakeIsolation::sample(1)));
    let v = e
        .start(json!({"url": "https://youtu.be/LtzgAqzXAM8"}))
        .await;
    assert_eq!(v["step"]["id"], "iso-result");
    assert!(v["step"]["prompt"].as_str().unwrap().contains("une voix"));
    // None: only shouts.
    let mut r = FakeIsolation::sample(0);
    r.voices.clear();
    let e = env(FakeIsolation::new(r));
    let v = e
        .start(json!({"url": "https://youtu.be/LtzgAqzXAM8"}))
        .await;
    assert_eq!(v["step"]["id"], "iso-none");
    fixture("4_none.json", &scene_json(&e));
    e.click("answer", EventName::Select, json!("again")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-link"));
    // More than four (Sortformer's limit does not limit the voices).
    let e = env(FakeIsolation::new(FakeIsolation::sample(6)));
    let v = e
        .start(json!({"url": "https://youtu.be/LtzgAqzXAM8"}))
        .await;
    let opts = v["step"]["expects"]["options"].as_array().unwrap();
    assert_eq!(
        opts.iter()
            .filter(|o| o["id"].as_str().unwrap().starts_with("clone-"))
            .count(),
        6
    );
    let out = e.wf.spoken("clone la voix numéro 6").await.unwrap();
    assert_eq!(out.view["result"]["handover"]["voice"], 6);
}

#[tokio::test]
async fn a_long_range_asks_first_and_a_bad_link_is_refused() {
    let e = env(FakeIsolation::new(FakeIsolation::sample(2)));
    let v = e
        .start(json!({"url": "https://youtu.be/LtzgAqzXAM8", "start": "0:00", "end": "5:00"}))
        .await;
    assert_eq!(v["step"]["id"], "iso-long");
    assert!(v["step"]["prompt"].as_str().unwrap().contains("minutes"));
    e.click("answer", EventName::Select, json!("continue"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
    let e = env(FakeIsolation::new(FakeIsolation::sample(2)));
    // A link to the local network is refused before anything runs; any
    // other site's public https link is accepted (yt-dlp decides).
    let v = e.start(json!({"url": "https://192.168.1.2/x"})).await;
    assert_eq!(v["step"]["id"], "iso-link");
    e.click("answer", EventName::Submit, json!({"url": "pas un lien"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-link"));
    assert!(e.iso.calls().is_empty());
}

#[test]
fn the_page_may_play_isolation_clips_only_by_name() {
    use cs_server::isolation::IsolationClip;
    assert_eq!(
        IsolationClip::parse("isolation-voice-2"),
        Some(IsolationClip::Voice(2))
    );
    assert_eq!(IsolationClip::parse("isolation-voice-0"), None);
    assert_eq!(IsolationClip::parse("isolation-voice-../x"), None);
    assert_eq!(
        IsolationClip::parse("isolation-original"),
        Some(IsolationClip::Original)
    );
}

#[tokio::test]
async fn a_memory_refusal_is_said_with_its_figures_and_offers_three_ways() {
    let iso = FakeIsolation::new(FakeIsolation::sample(2));
    iso.memory_short
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let e = env(iso);
    let v = e
        .start(json!({"url": "https://youtu.be/LtzgAqzXAM8?t=47"}))
        .await;
    assert_eq!(v["step"]["id"], "iso-failed");
    // Said: the cause in one sentence; shown: the figures, in French.
    let prompt = v["step"]["prompt"].as_str().unwrap();
    assert!(prompt.contains("mémoire"), "{prompt}");
    let scene = e.stage.scene().unwrap();
    let why = scene.find("iso-failed-why").unwrap().props["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(why.contains("3,8") && why.contains("2,3"), "{why}");
    let opts: Vec<String> = scene.find("answer").unwrap().props["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(opts, ["retry", "anyway", "excerpt"]);
    fixture("6_failed_memory.json", &scene_json(&e));

    // Try again: the rule refuses again.
    e.click("answer", EventName::Select, json!("retry")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-failed"));

    // "Try anyway" by voice only reaches the trusted confirm; a press
    // without the box ticked runs nothing.
    e.wf.spoken("essaie quand même").await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("iso-anyway"));
    fixture("7_anyway.json", &scene_json(&e));
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-anyway"));
    assert!(!e.iso.calls().iter().any(|c| c.ends_with("despite-memory")));
    // Back keeps the failure.
    e.click("answer", EventName::Press, json!("cancel")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-failed"));
    // The click, its box ticked: runs despite the rule, once.
    e.click("answer", EventName::Select, json!("anyway")).await;
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
    let calls = e.iso.calls();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.ends_with("despite-memory"))
            .count(),
        1,
        "{calls:?}"
    );
}

#[tokio::test]
async fn an_excerpt_instead_goes_to_clone_voice_with_the_link() {
    let iso = FakeIsolation::new(FakeIsolation::sample(2));
    iso.memory_short
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let e = env(iso);
    e.start(json!({"url": "https://youtu.be/LtzgAqzXAM8?t=47"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-failed"));
    e.click("answer", EventName::Select, json!("excerpt")).await;
    settle().await;
    // clone_voice runs, the link kept and its use an excerpt: the name
    // and language first, as for any link, then the link's range step.
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["workflow"], "clone_voice", "{s}");
    let known = s["params"]["known"].to_string();
    assert!(
        known.contains("\"url\"") && known.contains("link_use"),
        "{s}"
    );
    e.click("answer", EventName::Submit, json!({"text": "Alice"}))
        .await;
    let mut seen = Vec::new();
    for _ in 0..4 {
        let id = e.step().await.unwrap_or_default();
        seen.push(id.clone());
        if id == "video" {
            break;
        }
        if id == "model" {
            let scene = e.stage.scene().unwrap();
            let first = scene.find("answer").unwrap().props["options"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o.get("disabled").is_none())
                .unwrap()["id"]
                .clone();
            e.click("answer", EventName::Select, first).await;
        }
    }
    assert_eq!(seen.last().map(String::as_str), Some("video"), "{seen:?}");
    let scene = e.stage.scene().unwrap();
    let fields = scene.find("answer").unwrap().props["fields"].clone();
    assert_eq!(fields[0]["value"], "https://youtu.be/LtzgAqzXAM8?t=47");
    assert!(e.iso.calls().iter().all(|c| !c.contains("despite-memory")));
}

#[tokio::test]
async fn a_paste_click_fills_the_link_field_only() {
    let e = env(FakeIsolation::new(FakeIsolation::sample(2)));
    e.start(json!({})).await;
    let scene = e.stage.scene().unwrap();
    let f = &scene.find("answer").unwrap().props["fields"][0];
    assert_eq!(f["id"], "url");
    assert_eq!(f["pasteLabel"], "Coller");
    // The page could not read the clipboard: the host reads it; the
    // first line fills the field, nothing is submitted.
    *e.host.clipboard.lock().unwrap() =
        Some("  https://youtu.be/LtzgAqzXAM8?t=47 \nsecond line".into());
    e.click("answer", EventName::Press, json!({"paste": "url"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-link"));
    let scene = e.stage.scene().unwrap();
    assert_eq!(
        scene.find("answer").unwrap().props["fields"][0]["value"],
        "https://youtu.be/LtzgAqzXAM8?t=47"
    );
    assert!(e.iso.calls().iter().all(|c| !c.starts_with("isolate")));
    // A field without the button is never filled that way.
    *e.host.clipboard.lock().unwrap() = Some("1:05".into());
    e.click("answer", EventName::Press, json!({"paste": "start"}))
        .await;
    let scene = e.stage.scene().unwrap();
    assert!(
        scene.find("answer").unwrap().props["fields"][1]
            .get("value")
            .is_none_or(|v| v != "1:05")
    );
}
