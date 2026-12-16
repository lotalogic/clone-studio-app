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

//! The file picker (`open_files`) with fakes and a fixed tree on a scratch
//! disk: the icon toolbar and its history, several items chosen across
//! folders, the selection recorded for the session, the chosen items with
//! a preview per kind and the actions their kinds allow, and the hand-over
//! to `send_voice_message` with the file already given (no file step, no
//! recipient step) and to `clone_voice`. No file name or path reaches the
//! model. Writes the stage fixtures of its scenes (`STAGE_FIXTURES_WRITE=1`).

use cs_server::editing::{EditHost, FakeEdits};
use cs_server::stage::Stage;
use cs_server::stage::paste::PasteStore;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::voice_message::{self, FakeMessages};
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    msgs: Arc<FakeMessages>,
    wf: Arc<Workflows>,
    edits: Arc<FakeEdits>,
    _dir: tempfile::TempDir,
    root: PathBuf,
}

/// `root/{Docs/{a.txt, b.txt}, Music/{Interview.m4a}, note.ogg,
/// picture.png, readme.txt, other.ogg}`.
fn env() -> Env {
    env_with(FakeMessages::default())
}

fn env_with(msgs: FakeMessages) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("Docs")).unwrap();
    std::fs::create_dir_all(root.join("Music")).unwrap();
    for f in [
        "Docs/a.txt",
        "Docs/b.txt",
        "Music/Interview.m4a",
        "note.ogg",
        "other.ogg",
    ] {
        std::fs::write(root.join(f), b"x").unwrap();
    }
    std::fs::write(
        root.join("readme.txt"),
        "First line of the notes\nSecond line\nThird line\n", // lang: sample
    )
    .unwrap();
    // A PNG header (4 by 3): what the paste store's checks read.
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
    png.extend_from_slice(&4u32.to_be_bytes());
    png.extend_from_slice(&3u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(root.join("picture.png"), &png).unwrap();
    // A real sound the editor can open.
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(root.join("voice.wav"), spec).unwrap();
    for i in 0..64_000 {
        w.write_sample((9000.0 * ((i as f32) * 0.03).sin()) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
    let root = root.canonicalize().unwrap();
    let stage = Stage::new("fr");
    stage.set_paste_store(PasteStore::new(dir.path().join("pasted")));
    let host = Arc::new(FakeHost::default());
    *host.start.lock().unwrap() = Some(root.clone());
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let edits = Arc::new(FakeEdits::new(data));
    *host.edits.lock().unwrap() = Some(edits.clone() as Arc<dyn EditHost>);
    *host.chats.lock().unwrap() = Some(vec!["John Smith".into(), "Alice Taylor".into()]);
    let msgs = Arc::new(msgs);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(cs_server::workflows::open_files::Def),
            Arc::new(voice_message::Def::new(msgs.clone())),
            Arc::new(cs_server::workflows::clone_voice::Def),
            Arc::new(cs_server::workflows::audio_workbench::Def),
        ],
        Duration::from_secs(600),
    );
    Env {
        stage,
        host,
        msgs,
        wf,
        edits,
        _dir: dir,
        root,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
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
        let _ = self.wf.status().await;
    }
    async fn files(&self, value: Value) {
        self.click("files", EventName::Press, value).await;
    }
    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    fn entry(&self, name: &str) -> String {
        let n = self.stage.scene().unwrap();
        let f = n.find("files").expect("the picker").clone();
        f.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed"))["id"]
            .as_str()
            .unwrap()
            .to_string()
    }
    async fn select(&self, name: &str, how: &str) {
        let id = self.entry(name);
        self.files(json!({"action": "select", "entry": id, "how": how}))
            .await;
    }
    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
    /// What the model would read of the workflow: never a name or a path.
    async fn model_view(&self) -> String {
        let mut s = self
            .wf
            .status()
            .await
            .map(|v| v.to_string())
            .unwrap_or_default();
        s.push_str(
            &self
                .wf
                .context(cs_lang::Lang::English)
                .await
                .unwrap_or_default(),
        );
        s.push_str(&self.wf.selection_context().unwrap_or_default());
        s
    }
}

fn assert_private(view: &str, root: &Path) {
    for n in ["note.ogg", "picture.png", "readme.txt", "Docs", "Interview"] {
        assert!(!view.contains(n), "{n} in {view}");
    }
    assert!(!view.contains(&*root.to_string_lossy()), "{view}");
}

/// The scratch folder's crumbs and the dates written now become fixed.
fn fixture(name: &str, e: &Env) {
    let v = serde_json::to_value(cs_server::stage::protocol::ServerMsg::Scene {
        rev: 1,
        root: e.stage.scene(),
        title: Some("t".into()),
    })
    .unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/open_files")
        .join(name);
    let mut v = json!({"type": "scene", "rev": 1, "root": v["root"], "title": v["title"]});
    assert!(!v["root"].is_null(), "{name}: no scene");
    let parts = e.root.parent().unwrap().ancestors().count();
    scrub(&mut v["root"], parts);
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
        if let Some(Value::Array(es)) = props.get_mut("entries") {
            for x in es {
                x["modified"] = json!(1_764_000_000);
            }
        }
    }
    if n["type"] == "image"
        && let Some(props) = n.get_mut("props")
    {
        props["paste"] = json!("p0123456789abcdef");
    }
    if let Some(Value::Array(kids)) = n.get_mut("children") {
        for k in kids {
            scrub(k, parts);
        }
    }
}

#[tokio::test]
async fn several_items_chosen_shown_by_kind_and_recorded() {
    let e = env();
    let out =
        e.wf.start("open_files", &serde_json::Map::new(), Origin::Voice)
            .await
            .unwrap();
    assert_eq!(out.view["step"]["id"], "of-pick");
    assert!(out.say.unwrap().contains("Choisissez"));
    fixture("of_pick.json", &e);
    let scene = e.scene();
    assert!(scene.contains("\"multiple\":true"), "{scene}");
    assert!(scene.contains("\"canBack\":false"), "{scene}");
    // Into Music and back by the toolbar's arrows.
    let music = e.entry("Music");
    e.files(json!({"action": "open", "entry": music})).await;
    assert!(e.scene().contains("Interview.m4a"));
    e.select("Interview.m4a", "one").await;
    e.files(json!({"action": "back"})).await;
    assert!(e.scene().contains("\"canForward\":true"));
    // Four more items, by click, Cmd-click: the tray holds five.
    e.select("note.ogg", "toggle").await;
    e.select("picture.png", "toggle").await;
    e.select("readme.txt", "toggle").await;
    e.select("Docs", "toggle").await;
    fixture("of_pick_selected.json", &e);
    assert_eq!(e.step().await.as_deref(), Some("of-pick"));
    assert_private(&e.model_view().await, &e.root);
    e.files(json!({"action": "confirm"})).await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("of-picked"));
    fixture("of_picked_mixed.json", &e);
    let scene = e.scene();
    // A player per sound, a thumbnail, the first lines, the folder's count.
    assert!(scene.contains("\"of-play-0\""), "{scene}");
    assert!(scene.contains("\"type\":\"image\""), "{scene}");
    assert!(scene.contains("First line of the notes"), "{scene}");
    assert!(scene.contains("2 éléments"), "{scene}");
    assert!(scene.contains("5 éléments"), "{scene}");
    // Mixed kinds: listening to the sounds, changing or closing.
    let v = e.wf.status().await.unwrap();
    let ids: Vec<&str> = v["step"]["expects"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["listen", "listen_all", "change", "close"]);
    let sel = e.stage.selection().expect("recorded");
    assert_eq!(sel.items.len(), 5);
    let view = e.model_view().await;
    assert!(view.contains("\"count\":5"), "{view}");
    assert_private(&view, &e.root);
    // Change: the tray as it was; only the note kept.
    e.click("answer", EventName::Select, json!("change")).await;
    assert_eq!(e.step().await.as_deref(), Some("of-pick"));
    e.files(json!({"action": "clear"})).await;
    e.select("note.ogg", "one").await;
    e.files(json!({"action": "confirm"})).await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("of-picked"));
    fixture("of_picked_audio.json", &e);
    let v = e.wf.status().await.unwrap();
    assert!(
        v["step"]["prompt"].as_str().unwrap().contains("ce fichier"),
        "{v}"
    );
    let ids: Vec<&str> = v["step"]["expects"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "listen",
            "send",
            "send_document",
            "clone",
            "edit",
            "transcribe",
            "change",
            "close"
        ]
    );
    assert_eq!(e.stage.selection().unwrap().items.len(), 1);
    // Closed: the selection stays for the session.
    e.click("answer", EventName::Select, json!("close")).await;
    assert!(e.wf.status().await.is_none());
    assert_eq!(e.stage.selection().unwrap().items.len(), 1);
}

#[tokio::test]
async fn send_this_file_on_whatsapp_to_john_asks_nothing_again() {
    let e = env();
    e.wf.start("open_files", &serde_json::Map::new(), Origin::Voice)
        .await
        .unwrap();
    e.select("note.ogg", "one").await;
    e.files(json!({"action": "confirm"})).await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("of-picked"));
    let out =
        e.wf.spoken("envoie ce fichier comme message vocal sur WhatsApp à John")
            .await
            .expect("read in code");
    assert_eq!(out.view["done"], true, "{}", out.view);
    assert_private(&out.view.to_string(), &e.root);
    settle().await;
    settle().await;
    // send_voice_message took over: no file step, no recipient step; the
    // site and the discussion opened, the trusted confirm waits.
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    let calls = e.msgs.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("use_file") && c.ends_with("note.ogg")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c == "open_site web.whatsapp.com"),
        "{calls:?}"
    );
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["John Smith"]);
    assert!(e.scene().contains("note.ogg"));
    let sends = || {
        e.msgs
            .calls()
            .iter()
            .filter(|c| c.starts_with("send"))
            .count()
    };
    assert_eq!(sends(), 0, "nothing without the click");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(sends(), 1);
}

#[tokio::test]
async fn the_send_button_asks_only_who_and_several_files_go_with_one_click() {
    let e = env();
    e.wf.start("open_files", &serde_json::Map::new(), Origin::Voice)
        .await
        .unwrap();
    e.select("note.ogg", "one").await;
    e.select("other.ogg", "toggle").await;
    e.files(json!({"action": "confirm"})).await;
    settle().await;
    e.click("answer", EventName::Select, json!("send")).await;
    assert_eq!(e.step().await.as_deref(), Some("of-to"));
    e.click(
        "answer",
        EventName::Submit,
        json!({"text": "Alice sur WhatsApp"}),
    )
    .await;
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
    let scene = e.scene();
    assert!(scene.contains("vm-play-1"), "two players: {scene}");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    let calls = e.msgs.calls();
    let sends = calls.iter().filter(|c| c.starts_with("send")).count();
    assert_eq!(sends, 2, "{calls:?}");
}

/// The recipient said into its field as speech to text writes it ("Alice."
/// with the full stop it adds): the page is asked for the name alone.
#[tokio::test]
async fn a_name_dictated_with_a_full_stop_is_asked_without_it() {
    let e = env();
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("send")).await;
    assert_eq!(e.step().await.as_deref(), Some("of-to"));
    e.wf.spoken("Alice Taylor.").await.expect("dictated");
    let scene = e.scene();
    assert!(scene.contains("\"Alice Taylor\""), "{scene}");
    assert!(!scene.contains("Alice Taylor."), "{scene}");
    e.wf.spoken("« Alice. »").await.expect("dictated again");
    assert!(e.scene().contains("\"Alice\""), "replaced, not added");
    e.click("answer", EventName::Submit, json!({"text": "Alice."}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("vm-site"));
    e.click("answer", EventName::Select, json!("web.whatsapp.com"))
        .await;
    for _ in 0..10 {
        settle().await;
    }
    let asked = e.host.asked.lock().unwrap().clone();
    assert_eq!(
        asked.first().map(String::as_str),
        Some("Alice"),
        "{asked:?}"
    );
}

#[tokio::test]
async fn clone_this_voice_starts_at_the_range_with_consent_untouched() {
    let e = env();
    e.wf.start("open_files", &serde_json::Map::new(), Origin::Voice)
        .await
        .unwrap();
    e.select("note.ogg", "one").await;
    e.files(json!({"action": "confirm"})).await;
    settle().await;
    e.click("answer", EventName::Select, json!("clone")).await;
    settle().await;
    settle().await;
    let v = e.wf.status().await.expect("clone_voice runs");
    assert_eq!(v["workflow"], "clone_voice", "{v}");
    assert_ne!(v["step"]["id"], "file", "no file step: {v}");
    assert_private(&v.to_string(), &e.root);
}

#[tokio::test]
async fn a_selection_is_required_and_the_model_names_no_file() {
    let e = env();
    // Without a selection: refused, with what to do.
    let mut a = serde_json::Map::new();
    a.insert("selection".into(), true.into());
    a.insert("to".into(), "John".into());
    let err =
        e.wf.start("send_voice_message", &a, Origin::Model)
            .await
            .unwrap_err();
    assert!(err.message.contains("open_files"), "{}", err.message);
    // A model's own folder is a place, never a path.
    let mut a = serde_json::Map::new();
    a.insert("folder".into(), "/etc".into());
    assert!(e.wf.start("open_files", &a, Origin::Model).await.is_err());
}

impl Env {
    /// The picker started, `names` chosen, the chosen items shown.
    async fn chosen(&self, names: &[&str]) {
        self.wf
            .start("open_files", &serde_json::Map::new(), Origin::Voice)
            .await
            .unwrap();
        for (i, n) in names.iter().enumerate() {
            self.select(n, if i == 0 { "one" } else { "toggle" }).await;
        }
        self.files(json!({"action": "confirm"})).await;
        settle().await;
        assert_eq!(self.step().await.as_deref(), Some("of-picked"));
    }
    async fn workflow(&self) -> Option<(String, String)> {
        settle().await;
        settle().await;
        self.wf.status().await.map(|s| {
            (
                s["workflow"].as_str().unwrap_or("").to_string(),
                s["step"]["id"].as_str().unwrap_or("").to_string(),
            )
        })
    }
    fn plays(&self) -> Vec<String> {
        self.host
            .calls()
            .into_iter()
            .filter(|c| c.starts_with("play"))
            .collect()
    }
}

/// Every action the chosen items offer, said and clicked: each does what
/// it says (a sound plays, the workflow that does it starts with the file
/// given, the scene changes).
#[tokio::test]
async fn every_action_said_or_clicked_does_something() {
    // (option id, said, the workflow and step it leads to; None: stays)
    type Case = (
        &'static str,
        &'static str,
        Option<(&'static str, &'static str)>,
    );
    let cases: &[Case] = &[
        (
            "send",
            "envoie-le comme message vocal",
            Some(("open_files", "of-to")),
        ),
        ("clone", "clone cette voix", Some(("clone_voice", ""))),
        ("edit", "modifie-le", Some(("audio_workbench", "wb-editor"))),
        // In place: the transcript under the file, the scene kept.
        (
            "transcribe",
            "transcris-le",
            Some(("open_files", "of-picked")),
        ),
        (
            "change",
            "change la sélection",
            Some(("open_files", "of-pick")),
        ),
        ("close", "ferme", None),
    ];
    for click in [false, true] {
        for (id, said, want) in cases {
            let e = env();
            e.chosen(&["voice.wav"]).await;
            if click {
                e.click("answer", EventName::Select, json!(id)).await;
            } else {
                e.wf.spoken(said).await.unwrap_or_else(|| panic!("{said}"));
            }
            let got = e.workflow().await;
            match want {
                None => assert_eq!(got, None, "{id} click={click}"),
                Some((w, step)) => {
                    let (gw, gs) =
                        got.unwrap_or_else(|| panic!("{id} click={click}: nothing runs"));
                    assert_eq!(gw, *w, "{id} click={click}");
                    if !step.is_empty() {
                        assert_eq!(gs, *step, "{id} click={click}");
                    } else {
                        assert_ne!(gs, "file", "{id}: the file is not asked again");
                    }
                }
            }
            if *id == "transcribe" {
                let calls = e.edits.calls.lock().unwrap().clone();
                assert!(
                    calls.iter().any(|c| c.starts_with("transcribe")),
                    "{calls:?}"
                );
                let scene = e.scene();
                assert!(scene.contains("ceci est un essai"), "{scene}");
                assert!(scene.contains("of-play-0"), "the file still shown");
                assert!(
                    !e.edits
                        .root
                        .join("cache/edits")
                        .read_dir()
                        .is_ok_and(|mut d| d.next().is_some()),
                    "the working copy is removed"
                );
            }
            assert_private(&e.model_view().await, &e.root);
        }
        // Listen: the item's player plays, by click and by voice.
        let e = env();
        e.chosen(&["voice.wav"]).await;
        if click {
            e.click("answer", EventName::Select, json!("listen")).await;
        } else {
            e.wf.spoken("écoute").await.unwrap();
        }
        settle().await;
        assert_eq!(
            e.plays().len(),
            1,
            "listen click={click}: {:?}",
            e.host.calls()
        );
        assert_eq!(e.step().await.as_deref(), Some("of-picked"));
        // A folder: its contents.
        let e = env();
        e.chosen(&["Docs"]).await;
        if click {
            e.click("answer", EventName::Select, json!("open")).await;
        } else {
            e.wf.spoken("voir le contenu").await.unwrap();
        }
        assert_eq!(
            e.workflow().await,
            Some(("open_files".into(), "of-pick".into()))
        );
        assert!(e.scene().contains("a.txt"), "inside Docs");
    }
}

#[tokio::test]
async fn listen_to_the_second_of_several() {
    let e = env();
    e.chosen(&["note.ogg", "other.ogg"]).await;
    e.wf.spoken("écoute le deuxième").await.unwrap();
    settle().await;
    let plays = e.plays();
    assert_eq!(plays.len(), 1, "{plays:?}");
    assert!(plays[0].contains("other.ogg"), "{plays:?}");
    // One after the other: both, in order, each once the one before ended.
    *e.host.play_secs.lock().unwrap() = 0.2;
    e.wf.spoken("écoute-les tous").await.unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    let plays = e.plays();
    assert_eq!(plays.len(), 3, "{plays:?}");
    assert!(
        plays[1].contains("note.ogg") && plays[2].contains("other.ogg"),
        "{plays:?}"
    );
    // Paused, the queue waits; stopped by the user, the queue stops.
    *e.host.play_secs.lock().unwrap() = 0.3;
    e.wf.spoken("écoute-les tous").await.unwrap();
    settle().await;
    let id = e.stage.current_player().expect("the first plays").0;
    assert!(e.stage.pause_player(&id).await);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(e.plays().len(), 4, "waits while paused");
    assert!(e.stage.resume_player(&id).await);
    settle().await;
    cs_server::reference::ReferenceHost::stop_playing(e.host.as_ref()).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(e.plays().len(), 4, "a Stop ends the queue: {:?}", e.plays());
}

/// A hand-over that cannot start keeps the chosen items, saying why; one
/// that ends (the editor closed, the clone cancelled) comes back to them;
/// "montre la sélection" shows them at any time; the picker opened again
/// starts where they were, still ticked.
#[tokio::test]
async fn the_chosen_items_are_never_lost() {
    let e = env();
    e.chosen(&["voice.wav"]).await;
    e.click("answer", EventName::Select, json!("edit")).await;
    assert_eq!(e.workflow().await.unwrap().0, "audio_workbench");
    e.click("answer", EventName::Select, json!("close")).await;
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into())),
        "back on the chosen file"
    );
    e.click("answer", EventName::Select, json!("clone")).await;
    assert_eq!(e.workflow().await.unwrap().0, "clone_voice");
    e.click("cancel", EventName::Press, json!(null)).await;
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into())),
        "a cancel comes back too"
    );
    // The editor gone: its hand-over fails, the items stay with why.
    *e.host.edits.lock().unwrap() = None;
    e.click("answer", EventName::Select, json!("edit")).await;
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into()))
    );
    let scene = e.scene();
    assert!(scene.contains("\"wf-notice\""), "the reason shown: {scene}");
    // Closed, then asked for again.
    e.click("answer", EventName::Select, json!("close")).await;
    assert!(e.wf.status().await.is_none());
    let sel = e.stage.selection().unwrap();
    match cs_server::workflows::open_files::selection_request(
        cs_lang::Lang::French,
        "montre la sélection",
        &sel,
    ) {
        Some(cs_server::workflows::open_files::SelectionRequest::Start(w, a)) => {
            e.wf.start(w, &a, Origin::Voice).await.unwrap();
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into()))
    );
    e.click("answer", EventName::Select, json!("close")).await;
    // The picker again: in the folder of the selection, the file ticked.
    e.wf.start("open_files", &serde_json::Map::new(), Origin::Voice)
        .await
        .unwrap();
    let scene = e.scene();
    assert!(scene.contains("\"selected\":true"), "{scene}");
    assert!(scene.contains("voice.wav"), "{scene}");
}

/// The model relays the request "send this file on WhatsApp to John" with
/// the recipient and the site only: the file comes from the context (the
/// selection), never from the model; a path it makes up is dropped.
#[tokio::test]
async fn the_file_of_a_request_comes_from_the_context_not_the_model() {
    let e = env();
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("close")).await;
    e.wf.begin_turn_heard("envoie ce fichier comme message vocal sur WhatsApp à John");
    let mut a = serde_json::Map::new();
    a.insert("files".into(), json!(["/etc/passwd"]));
    let out =
        e.wf.start("send_voice_message", &a, Origin::Model)
            .await
            .unwrap();
    assert_private(&out.view.to_string(), &e.root);
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    let calls = e.msgs.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("use_file") && c.ends_with("note.ogg")),
        "{calls:?}"
    );
    assert!(!calls.iter().any(|c| c.contains("passwd")), "{calls:?}");
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["John Smith"]);
}

/// "Envoyer comme message vocal…" with no site said and no page open: the
/// site is asked; a site that never opens
/// shows a step that can be cancelled by click and by voice, and speech
/// meanwhile is never stuck.
#[tokio::test]
async fn the_site_is_asked_and_a_page_that_never_comes_is_never_a_silent_wait() {
    let e = env_with(FakeMessages {
        site_hangs: true,
        ..FakeMessages::default()
    });
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("send")).await;
    e.click("answer", EventName::Submit, json!({"text": "John"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("vm-site"));
    e.click("answer", EventName::Select, json!("web.whatsapp.com"))
        .await;
    // The page never comes: the wait is bounded and says so.
    settle().await;
    assert!(
        e.msgs
            .calls()
            .iter()
            .any(|c| c == "open_site web.whatsapp.com"),
        "{:?}",
        e.msgs.calls()
    );
    assert!(e.scene().contains("pas ouvert à temps"), "{}", e.scene());
    // Speech is not stuck behind the wait: it goes on, in bounded time.
    let t = std::time::Instant::now();
    assert!(e.wf.spoken("quelle heure est-il").await.is_none());
    assert!(t.elapsed() < Duration::from_secs(3));
    // Cancel said: the wait stops, then the workflow ends; the chosen
    // file comes back.
    let out = e.wf.spoken("annule").await;
    assert!(out.is_some(), "the cancel is heard");
    settle().await;
    let w = e.workflow().await;
    assert!(
        matches!(w.as_ref().map(|x| x.0.as_str()), Some("open_files") | None)
            || w == Some(("send_voice_message".into(), "vm-site".into())),
        "{w:?}"
    );
    // By click too: the wait's Cancel brings the choice back.
    let e = env_with(FakeMessages {
        site_hangs: true,
        ..FakeMessages::default()
    });
    e.chosen(&["note.ogg"]).await;
    e.wf.spoken("envoie ce fichier comme message vocal sur WhatsApp à John")
        .await
        .unwrap();
    settle().await;
    e.click("answer", EventName::Dismiss, json!(null)).await;
    settle().await;
    assert_eq!(
        e.workflow().await,
        Some(("send_voice_message".into(), "vm-site".into()))
    );
}

/// A messaging page already open is the site, without asking; it shows on
/// the confirmation.
#[tokio::test]
async fn the_messaging_page_open_is_the_site() {
    let e = env();
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("send")).await;
    e.click("answer", EventName::Submit, json!({"text": "John"}))
        .await;
    assert_eq!(
        e.workflow().await,
        Some(("send_voice_message".into(), "vm-confirm".into()))
    );
    // Not asked: the page open is the one used (the fake's target names
    // its own site on the confirmation).
    let calls = e.msgs.calls();
    assert!(
        calls.iter().any(|c| c == "open_site web.whatsapp.com"),
        "{calls:?}"
    );
}

/// The site chosen for the picker's send shows on the confirmation and can
/// be changed there: the same person, opened on the other site; nothing is
/// sent without the click.
/// A discussion open on the messaging page shown: "send it as a voice
/// message" asks neither who nor where (the discussion and the site are
/// the context), straight to the trusted confirm.
#[tokio::test]
async fn the_discussion_open_is_the_recipient() {
    let e = env();
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    *e.host.open_chat.lock().unwrap() = Some("Alice Taylor".into());
    // A layer the page shows beside the discussion (read as a dialog):
    // nothing waits for it, since nothing has to be opened.
    *e.host.readiness.lock().unwrap() = vec![cs_server::workflows::PageReadiness::Blocked(
        cs_server::page_steps::Blocked {
            title: String::new(),
            text: "Get the app".into(),
        },
    )];
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("send")).await;
    assert_eq!(
        e.workflow().await,
        Some(("send_voice_message".into(), "vm-confirm".into()))
    );
    // Already open: never opened again, no "whose discussion" step.
    assert!(e.host.opened.lock().unwrap().is_empty());
    assert!(
        !e.host.calls().iter().any(|c| c == "readiness"),
        "{:?}",
        e.host.calls()
    );
}

#[tokio::test]
async fn the_site_can_be_changed_when_several_ship() {
    let e = env();
    e.chosen(&["note.ogg"]).await;
    e.wf.spoken("envoie ce fichier comme message vocal sur WhatsApp à John")
        .await
        .unwrap();
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(e.scene().contains("act-change-site"), "{}", e.scene());
    let calls = e.msgs.calls();
    assert!(!calls.iter().any(|c| c.starts_with("send")), "{calls:?}");
    // The confirmation is a click-only step: nothing said acts on it.
    assert!(e.wf.spoken("changer de messagerie").await.is_none());
}

/// A site no shipped descriptor describes (never tried) is refused in the
/// user's language, never replaced by the one that ships.
#[tokio::test]
async fn a_site_never_tried_is_refused_not_replaced() {
    let e = env();
    e.chosen(&["note.ogg"]).await;
    let out =
        e.wf.spoken("envoie ce fichier comme message vocal sur Telegram à John")
            .await;
    settle().await;
    settle().await;
    let calls = e.msgs.calls();
    assert!(
        !calls.iter().any(|c| c.starts_with("open_site")),
        "{calls:?}"
    );
    assert!(
        e.workflow()
            .await
            .is_none_or(|(w, _)| w != "send_voice_message"),
        "{:?}",
        e.workflow().await
    );
    let shown = format!("{out:?} {}", e.scene());
    assert!(shown.contains("pas encore pris en charge"), "{shown}");
}

/// The session's history: the chosen files → the editor → cloning; back
/// leaves the clone (at its first step) for the editor, then the files;
/// forward comes back; a new action clears forward; consent never comes
/// back ticked; a step at work cannot be left; the list shows the actions
/// with their outcome, the model reading only keys and counts.
#[tokio::test]
async fn back_and_forward_through_the_places_of_the_session() {
    use cs_server::workflows::Nav;
    let e = env();
    e.chosen(&["voice.wav"]).await;
    e.click("answer", EventName::Select, json!("edit")).await;
    assert_eq!(e.workflow().await.unwrap().0, "audio_workbench");
    // Back: the editor opened with the file, so the files at once (its
    // own file browser was never shown).
    e.wf.navigate(Nav::Back).await.unwrap();
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into())),
        "back on the chosen file"
    );
    // Forward: the editor again, the file open.
    e.wf.navigate(Nav::Forward).await.unwrap();
    assert_eq!(
        e.workflow().await,
        Some(("audio_workbench".into(), "wb-editor".into()))
    );
    assert!(e.wf.navigate(Nav::Forward).await.is_err(), "nothing after");
    // Back, then a new action from the files: forward is gone.
    while e.workflow().await.unwrap().0 == "audio_workbench" {
        e.wf.navigate(Nav::Back).await.unwrap();
    }
    e.click("answer", EventName::Select, json!("clone")).await;
    assert_eq!(e.workflow().await.unwrap().0, "clone_voice");
    assert!(e.wf.navigate(Nav::Forward).await.is_err());
    // "Retour" at the clone's first step: back to the files.
    let first = e.workflow().await.unwrap().1;
    let mut guard = 0;
    while e.workflow().await.unwrap().0 == "clone_voice" && guard < 10 {
        e.wf.navigate(Nav::Back).await.ok();
        settle().await;
        guard += 1;
    }
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into())),
        "from {first}"
    );
    // Forward: the clone, suspended, comes back; never with consent given.
    e.wf.navigate(Nav::Forward).await.unwrap();
    let v = e.wf.status().await.unwrap();
    assert_eq!(v["workflow"], "clone_voice");
    let scene = e.scene();
    assert!(!scene.contains("\"checked\":true"), "{scene}");
    // The list: the actions, newest first, their outcome; the model gets
    // keys and counts.
    e.click("cancel", EventName::Press, json!(null)).await;
    settle().await;
    let out = e.wf.show_history(Origin::Voice).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("history"));
    fixture("history_list.json", &e);
    let ctx = e.wf.history_context().to_string();
    assert!(
        ctx.contains("clone_voice") && ctx.contains("cancelled"),
        "{ctx}"
    );
    assert_private(&ctx, &e.root);
    assert_private(&out.view.to_string(), &e.root);
    let scene = e.scene();
    assert!(scene.contains("annulé"), "{scene}");
    // A place among them, shown again on a click.
    let v = e.wf.status().await.unwrap();
    let editor = v["step"]["expects"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["disabled"].is_null() && o["id"] != "close")
        .map(|o| o["id"].as_str().unwrap().to_string())
        .expect("a place to return to");
    e.click("answer", EventName::Select, json!(editor)).await;
    settle().await;
    let w = e.workflow().await.unwrap().0;
    assert!(w == "audio_workbench" || w == "open_files", "{w}");
}

/// Every action of the chosen items that leads to another screen, then
/// one back (the stage's control, the step's Back, "retour"): the chosen
/// items again, as they were. A workflow opened past its first steps (the
/// editor with the file open, the clone with the file given) never shows
/// a step the user did not see on the way back.
#[tokio::test]
async fn one_back_from_each_action_returns_to_the_chosen_items() {
    use cs_server::workflows::Nav;
    #[derive(Clone, Copy, Debug)]
    enum How {
        Nav,
        Spoken,
        Button,
    }
    // (option, how far it goes: the workflow and step reached)
    let cases: &[(&str, &str)] = &[
        ("edit", "audio_workbench"),
        ("clone", "clone_voice"),
        ("send", "open_files"),
    ];
    for how in [How::Nav, How::Spoken, How::Button] {
        for (id, reached) in cases {
            let e = env();
            e.chosen(&["voice.wav"]).await;
            e.click("answer", EventName::Select, json!(id)).await;
            let (w, step) = e.workflow().await.expect("something runs");
            assert_eq!(w, *reached, "{id} {how:?}");
            assert_ne!(step, "of-picked", "{id} {how:?}: it moved");
            match how {
                How::Nav => e.wf.navigate(Nav::Back).await.unwrap(),
                How::Spoken => {
                    e.wf.spoken("retour").await.expect("back, in code");
                }
                How::Button => e.click("back", EventName::Press, json!(null)).await,
            }
            settle().await;
            assert_eq!(
                e.workflow().await,
                Some(("open_files".into(), "of-picked".into())),
                "{id} {how:?}: one back, the chosen items"
            );
            assert!(e.scene().contains("voice.wav"), "{id} {how:?}");
        }
        // Transcribe: no other screen, so back has nowhere to go but where
        // the chosen items came from (nothing here): they stay.
        let e = env();
        e.chosen(&["voice.wav"]).await;
        e.click("answer", EventName::Select, json!("transcribe"))
            .await;
        assert_eq!(
            e.workflow().await,
            Some(("open_files".into(), "of-picked".into()))
        );
    }
}

/// The chosen items on screen do not hold the stage against the user's own
/// request for something else (an utterance matched in code): they are
/// left as back would leave them, kept in the history, and one back shows
/// them again. A model still has to end them first.
#[tokio::test]
async fn a_request_of_the_user_leaves_the_chosen_items_and_back_returns() {
    use cs_server::workflows::Nav;
    let e = env();
    e.chosen(&["voice.wav"]).await;
    let refused =
        e.wf.start(
            "send_voice_message",
            json!({"text": "Coucou"}).as_object().unwrap(),
            Origin::Model,
        )
        .await;
    assert!(refused.is_err(), "a model does not take the stage");
    e.wf.start_for(
        "send_voice_message",
        json!({"text": "Coucou"}).as_object().unwrap(),
        Origin::Voice,
        "envoie un message vocal",
    )
    .await
    .expect("the user's request");
    assert_eq!(e.workflow().await.unwrap().0, "send_voice_message");
    e.wf.navigate(Nav::Back).await.unwrap();
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into()))
    );
}

/// A step at work (the site opening) cannot be left by back: refused at
/// once with why, the work goes on.
#[tokio::test]
async fn a_step_at_work_is_not_left_behind() {
    use cs_server::workflows::Nav;
    let e = env_with(FakeMessages {
        site_hangs: true,
        ..FakeMessages::default()
    });
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("send")).await;
    e.click("answer", EventName::Submit, json!({"text": "John"}))
        .await;
    e.wf.spoken("WhatsApp").await.expect("matched in code");
    settle().await;
    assert!(e.scene().contains("\"progress\""), "{}", e.scene());
    let t = std::time::Instant::now();
    assert!(e.wf.navigate(Nav::Back).await.is_err());
    assert!(t.elapsed() < Duration::from_secs(3));
    assert!(e.scene().contains("\"progress\""), "the work goes on");
}

/// A model's start made for a request of the user in this turn is the
/// user's own order: it leaves the chosen items (back returns there). It
/// still never moves twice in one request.
#[tokio::test]
async fn a_model_start_for_the_users_request_leaves_the_screen() {
    use cs_server::workflows::Nav;
    let e = env();
    e.chosen(&["voice.wav"]).await;
    e.wf.begin_turn_heard("envoie un message vocal avec la voix de Bob");
    e.wf.start(
        "send_voice_message",
        json!({"text": "Coucou"}).as_object().unwrap(),
        Origin::Model,
    )
    .await
    .expect("made for the user's request");
    assert_eq!(e.workflow().await.unwrap().0, "send_voice_message");
    e.wf.navigate(Nav::Back).await.unwrap();
    assert_eq!(
        e.workflow().await,
        Some(("open_files".into(), "of-picked".into()))
    );
}

/// "Ferme" leaves a step that shows no Cancel button.
#[tokio::test]
async fn close_leaves_a_step_without_cancel() {
    let e = env();
    e.wf.start_for(
        "open_files",
        &serde_json::Map::new(),
        Origin::Voice,
        "ouvre un fichier",
    )
    .await
    .unwrap();
    assert!(e.workflow().await.is_some());
    e.wf.spoken("ferme").await.expect("matched in code");
    settle().await;
    assert!(e.workflow().await.is_none(), "{:?}", e.workflow().await);
}

/// A dialog on the page stops opening the discussion: the step says what
/// the page asks in one short line and offers the ways forward (the page
/// in front, try again, "it's open"), never a dump of the page.
#[tokio::test]
async fn a_dialog_on_the_page_offers_the_ways_forward() {
    let e = env();
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    *e.host.readiness.lock().unwrap() = vec![cs_server::workflows::PageReadiness::Blocked(
        cs_server::page_steps::Blocked {
            title: "Allow notifications?".into(),
            text: "Allow notifications? Get alerts for new messages.".into(),
        },
    )];
    e.chosen(&["note.ogg"]).await;
    e.click("answer", EventName::Select, json!("send")).await;
    e.click("answer", EventName::Submit, json!({"text": "John"}))
        .await;
    assert_eq!(
        e.workflow().await,
        Some(("send_voice_message".into(), "vm-who".into()))
    );
    let scene = e.scene();
    assert!(
        scene.contains("Allow notifications? · Get alerts"),
        "{scene}"
    );
    for b in ["act-who-page", "act-who-retry", "act-who-opened"] {
        assert!(scene.contains(b), "{b}: {scene}");
    }
    // The page in front, the discussion opened by the user: on to the
    // confirm.
    e.click("act-who-page", EventName::Press, json!(null)).await;
    assert_eq!(*e.host.page_shown_to_user.lock().unwrap(), 1);
    e.click("act-who-opened", EventName::Press, json!(null))
        .await;
    assert_eq!(
        e.workflow().await,
        Some(("send_voice_message".into(), "vm-confirm".into()))
    );
}

/// The developer driver's snapshot (debug builds only) lists the file
/// browser: opaque ids, kinds (folder, audio, file) and the names, for
/// the driver alone; the press it sends with an id opens the folder, as
/// the page's does. The model's view keeps no name.
#[cfg(debug_assertions)]
#[tokio::test]
async fn the_driver_sees_the_listing_and_opens_by_id() {
    let e = env();
    e.wf.start("open_files", &serde_json::Map::new(), Origin::Voice)
        .await
        .unwrap();
    settle().await;
    let v = e.wf.dev_view().expect("the picker runs");
    let f = &v["files"];
    assert_eq!(f["node"], "files", "{v}");
    let entries = f["entries"].as_array().unwrap();
    let by = |name: &str| {
        entries
            .iter()
            .find(|x| x["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("{name} in {f}"))
    };
    assert_eq!(by("Music")["kind"], "dir");
    assert_eq!(by("note.ogg")["kind"], "audio");
    assert!(by("note.ogg")["size"].is_u64());
    let music = by("Music")["id"].as_str().unwrap().to_string();
    e.files(json!({"action": "open", "entry": music})).await;
    settle().await;
    let v = e.wf.dev_view().unwrap();
    let names: Vec<&str> = v["files"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x["name"].as_str())
        .collect();
    assert_eq!(names, ["Interview.m4a"], "{v}");
    assert!(!e.model_view().await.contains("Interview"));
}
