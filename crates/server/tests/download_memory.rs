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

//! A link already downloaded or processed (cs-engine `downloads`): the
//! workflows ask once before downloading again (`iso-known`,
//! `video-known`), reuse silently what is the same bytes, and "Reprendre"
//! reopens the stored result without running anything.

use cs_engine::downloads::{Done, VideoRecall};
use cs_server::isolation::{FakeIsolation, IsolationHost};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

const DAY: u64 = 1_764_000_000_000;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    iso: Arc<FakeIsolation>,
    wf: Arc<Workflows>,
}

fn env() -> Env {
    env_secs(0.0)
}

/// Each isolation takes `secs` (its working step can be looked at).
fn env_secs(secs: f32) -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let mut iso = FakeIsolation::new(FakeIsolation::sample(3));
    iso.secs = secs;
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
    async fn isolate(&self) -> Value {
        let v = self
            .wf
            .start(
                "isolate_voices",
                json!({"url": "https://youtu.be/LtzgAqzXAM8?t=47"})
                    .as_object()
                    .unwrap(),
                Origin::Click,
            )
            .await
            .unwrap()
            .view;
        settle().await;
        v
    }
    /// Starts the isolation without waiting for its work: the working step
    /// can be looked at.
    async fn isolate_in_background(self: &Arc<Self>) {
        let me = self.clone();
        tokio::spawn(async move {
            me.isolate().await;
        });
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    fn ran(&self) -> bool {
        self.iso
            .calls()
            .iter()
            .any(|c| c.starts_with("isolate ") || c.starts_with("isolate_again"))
    }
    fn text(&self, id: &str) -> Option<String> {
        self.stage.scene().and_then(|s| {
            s.find(id)
                .map(|n| n.props["text"].as_str().unwrap_or("").to_string())
        })
    }
}

/// Writes the scene on screen as a stage fixture (`STAGE_FIXTURES_WRITE=1`);
/// the page check renders it. Not compared: its dates are local time.
fn fixture(e: &Env, name: &str) {
    if std::env::var_os("STAGE_FIXTURES_WRITE").is_none() {
        return;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/download_memory")
        .join(name);
    let v = serde_json::to_value(cs_server::stage::protocol::ServerMsg::Scene {
        rev: 1,
        root: e.stage.scene(),
        title: Some("t".into()),
    })
    .unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
}

fn done(voices: Option<u32>) -> VideoRecall {
    VideoRecall {
        title: Some("Iron Man".into()),
        audio_ms: Some(DAY),
        done: Some(Done {
            at_ms: DAY,
            voices,
            result_id: Some("0123456789abcdef01234567".into()),
        }),
        bytes: 350_000_000,
        ..Default::default()
    }
}

#[tokio::test]
async fn an_isolation_done_before_is_asked_and_reuse_runs_nothing() {
    let e = env();
    *e.iso.recall.lock().unwrap() = Some(done(Some(3)));
    let v = e.isolate().await;
    assert_eq!(v["step"]["id"], "iso-known");
    let say = v["step"]["prompt"].as_str().unwrap();
    assert!(
        say.starts_with("Déjà téléchargé le ") && say.contains("3 voix isolées"),
        "{say}"
    );
    assert!(say.ends_with("Reprendre ce résultat ou télécharger de nouveau ?"));
    // What exists is shown: the title, the range, the size.
    assert_eq!(e.text("known-title").as_deref(), Some("Iron Man"));
    assert!(e.text("known-facts").unwrap().contains("0:47 → 2:47"));
    fixture(&e, "iso_known.json");
    // "reprends": the stored voices at once, no pipeline.
    let out = e.wf.spoken("reprends").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
    assert!(!e.ran(), "{:?}", e.iso.calls());
    assert!(
        e.iso
            .calls()
            .contains(&"reopen 0123456789abcdef01234567".to_string())
    );
    assert!(e.stage.scene().unwrap().find("voice-3-play").is_some());
}

#[tokio::test]
async fn download_again_recomputes_and_a_failure_keeps_the_old_result() {
    let e = env();
    *e.iso.recall.lock().unwrap() = Some(done(Some(3)));
    e.isolate().await;
    e.iso.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    e.click("answer", EventName::Select, json!("again")).await;
    settle().await;
    assert!(e.iso.calls().iter().any(|c| c.starts_with("isolate_again")));
    assert_eq!(e.step().await.as_deref(), Some("iso-link"));
    let notice = e.wf.status().await.unwrap()["step"]["notice"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(
        notice.contains("Le résultat précédent est gardé"),
        "{notice}"
    );
    // The memory still has it: asked again, reusable.
    e.click(
        "answer",
        EventName::Submit,
        json!({"url": "https://youtu.be/LtzgAqzXAM8?t=47", "start": "", "end": ""}),
    )
    .await;
    assert_eq!(e.step().await.as_deref(), Some("iso-known"));
    e.iso.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    let out = e.wf.spoken("retélécharge").await.unwrap();
    assert!(out.view.get("invalid").is_none());
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
}

#[tokio::test]
async fn audio_already_here_is_reused_silently_and_gone_files_are_said() {
    let e = Arc::new(env_secs(0.3));
    *e.iso.recall.lock().unwrap() = Some(VideoRecall {
        audio_ms: Some(DAY),
        ..Default::default()
    });
    e.isolate_in_background().await;
    // The working step on screen (no question for the same bytes).
    let line = e
        .text("iso-detail")
        .expect("the working step, its detail line");
    assert!(
        line.starts_with("Audio déjà téléchargé le ") && line.ends_with("réutilisé."),
        "{line}"
    );
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));

    let e = Arc::new(env_secs(0.3));
    *e.iso.recall.lock().unwrap() = Some(VideoRecall {
        gone_ms: Some(DAY),
        ..Default::default()
    });
    e.isolate_in_background().await;
    let line = e.text("iso-detail").unwrap();
    assert!(
        line.contains("n’est plus là : je le télécharge de nouveau"),
        "{line}"
    );
}

#[tokio::test]
async fn an_older_version_is_redone_not_offered() {
    let e = Arc::new(env_secs(0.3));
    *e.iso.recall.lock().unwrap() = Some(VideoRecall {
        audio_ms: Some(DAY),
        older_ms: Some(DAY),
        ..Default::default()
    });
    e.isolate_in_background().await;
    assert!(e.text("iso-detail").unwrap().contains("version précédente"));
}

#[tokio::test]
async fn the_same_video_range_is_asked_in_clone_voice() {
    let e = env();
    *e.host.video_recall.lock().unwrap() = Some(done(None));
    e.wf.start(
        "clone_voice",
        json!({"url": "https://youtu.be/abcdefghijk", "name": "Bob", "language": "en", "model": "omnivoice", "link_use": "range"})
            .as_object()
            .unwrap(),
        Origin::Model,
    )
    .await
    .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("video"));
    e.click(
        "answer",
        EventName::Submit,
        json!({"url": "https://youtu.be/abcdefghijk", "start": "1:00", "end": "1:12"}),
    )
    .await;
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["id"], "video-known");
    assert!(
        s["step"]["prompt"]
            .as_str()
            .unwrap()
            .starts_with("Déjà téléchargé le ")
    );
    assert!(!e.host.calls().iter().any(|c| c.starts_with("import_video")));
    let out = e.wf.spoken("le même").await.unwrap();
    assert!(out.view.get("invalid").is_none());
    assert_eq!(e.step().await.as_deref(), Some("review"));
    assert!(
        e.host
            .calls()
            .contains(&"import_video https://youtu.be/abcdefghijk 60 72".to_string())
    );

    // Another range of audio already here: cut from it, said on the review.
    let e = env();
    *e.host.video_recall.lock().unwrap() = Some(VideoRecall {
        audio_ms: Some(DAY),
        ..Default::default()
    });
    let mut args = Map::new();
    args.insert("url".into(), "https://youtu.be/abcdefghijk".into());
    args.insert("name".into(), "Bob".into());
    args.insert("language".into(), "en".into());
    args.insert("model".into(), "omnivoice".into());
    args.insert("link_use".into(), "range".into());
    e.wf.start("clone_voice", &args, Origin::Model)
        .await
        .unwrap();
    e.click(
        "answer",
        EventName::Submit,
        json!({"url": "https://youtu.be/abcdefghijk", "start": "1:00", "end": "1:12"}),
    )
    .await;
    assert_eq!(e.step().await.as_deref(), Some("review"));
    assert!(
        e.text("import-note")
            .unwrap()
            .starts_with("Audio déjà téléchargé le ")
    );
    // "Télécharger de nouveau" elsewhere: the again path.
    let e = env();
    *e.host.video_recall.lock().unwrap() = Some(done(None));
    e.wf.start("clone_voice", &args, Origin::Model)
        .await
        .unwrap();
    e.click(
        "answer",
        EventName::Submit,
        json!({"url": "https://youtu.be/abcdefghijk", "start": "1:00", "end": "1:12"}),
    )
    .await;
    e.click("answer", EventName::Select, json!("again")).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));
    assert!(
        e.host
            .calls()
            .contains(&"import_video_again https://youtu.be/abcdefghijk 60 72".to_string())
    );
}

fn web_env(
    file: Option<cs_server::workflows::downloads::KnownFile>,
) -> (Env, Arc<cs_server::workflows::downloads::FakeDownloads>) {
    use cs_server::workflows::downloads::{FakeDownloads, ListDef, WebDef};
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    let dl = Arc::new(FakeDownloads::default());
    *dl.file.lock().unwrap() = file;
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(WebDef { host: dl.clone() }),
            Arc::new(ListDef { host: dl.clone() }),
        ],
        Duration::from_secs(600),
    );
    let iso = Arc::new(FakeIsolation::new(FakeIsolation::sample(1)));
    (
        Env {
            stage,
            host,
            iso,
            wf,
        },
        dl,
    )
}

fn saved() -> cs_server::workflows::downloads::KnownFile {
    cs_server::workflows::downloads::KnownFile {
        name: "rapport.pdf".into(),
        folder: "Clone Studio".into(),
        at_ms: DAY,
        bytes: 2_500_000,
    }
}

#[tokio::test]
async fn a_web_file_saved_before_asks_open_or_again() {
    let (e, dl) = web_env(Some(saved()));
    let args = json!({"url": "https://example.com/rapport.pdf"});
    let v =
        e.wf.start("web_download", args.as_object().unwrap(), Origin::Click)
            .await
            .unwrap()
            .view;
    assert_eq!(v["step"]["id"], "web-known");
    let p = v["step"]["prompt"].as_str().unwrap();
    assert!(
        p.starts_with("Déjà téléchargé le ")
            && p.ends_with("dans Clone Studio : l’ouvrir ou le retélécharger ?"),
        "{p}"
    );
    // The file's name is shown, never in what the model gets.
    assert!(!v.to_string().contains("rapport.pdf"));
    assert_eq!(e.text("known-file").as_deref(), Some("rapport.pdf"));
    fixture(&e, "web_known.json");
    let out = e.wf.spoken("ouvre-le").await.unwrap();
    assert!(out.view.get("invalid").is_none());
    assert!(
        dl.calls()
            .contains(&"reveal https://example.com/rapport.pdf".to_string())
    );

    // Downloaded again; a failure says why and asks again.
    let (e, dl) = web_env(Some(saved()));
    e.wf.start("web_download", args.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    dl.fail_again
        .store(true, std::sync::atomic::Ordering::SeqCst);
    e.wf.spoken("retélécharge").await.unwrap();
    settle().await;
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["id"], "web-known");
    assert!(
        s["step"]["notice"]
            .as_str()
            .unwrap()
            .contains("did not start")
    );
    dl.fail_again
        .store(false, std::sync::atomic::Ordering::SeqCst);
    e.click("answer", EventName::Select, json!("again")).await;
    assert!(e.wf.status().await.is_none(), "done");
    assert_eq!(
        dl.calls()
            .iter()
            .filter(|c| c.starts_with("again "))
            .count(),
        2
    );
    // Nothing saved from that address: no question.
    let (e, _) = web_env(None);
    assert!(
        e.wf.start("web_download", args.as_object().unwrap(), Origin::Model)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_listing_is_shown_never_sent_to_the_model() {
    let (e, dl) = web_env(None);
    *dl.items.lock().unwrap() = vec![cs_engine::downloads::Remembered {
        kind: "video",
        title: "Iron Man (2008) – scène".into(),
        at_ms: DAY,
        bytes: 300_000_000,
        isolations: 1,
        voices: 3,
        excerpts: 0,
    }];
    let v =
        e.wf.start("downloads_list", &Map::new(), Origin::Model)
            .await
            .unwrap()
            .view;
    assert!(!v.to_string().contains("Iron Man"), "{v}");
    let scene = e.stage.scene().unwrap();
    let items = &scene.find("downloads").unwrap().props["items"];
    assert_eq!(items[0]["title"], "Iron Man (2008) – scène");
    assert!(
        items[0]["subtitle"]
            .as_str()
            .unwrap()
            .contains("3 voix isolée")
    );
    fixture(&e, "downloads_list.json");
}
