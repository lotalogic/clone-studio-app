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

//! The audio editor, with fakes and real files on a scratch disk: edits of
//! an isolated voice's cloning reference on the `isolate_voices` result
//! (spoken and clicked, undo, restore, the cloning-time length rule), and
//! the `audio_workbench` (browse, open, edit, listen, transcribe, export
//! anywhere but over the source, hand over to `clone_voice` with consent
//! untouched). No file name ever reaches the model. Writes the stage
//! fixtures of its scenes (`STAGE_FIXTURES_WRITE=1`).

use cs_server::editing::{EditHost, FakeEdits};
use cs_server::isolation::{FakeIsolation, IsolationHost};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName, Node};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    wf: Arc<Workflows>,
}

fn env(host: FakeHost) -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(host);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(cs_server::workflows::clone_voice::Def),
            Arc::new(cs_server::workflows::isolate_voices::Def),
            Arc::new(cs_server::workflows::audio_workbench::Def),
        ],
        Duration::from_secs(600),
    );
    Env { stage, host, wf }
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
        // The answer it started holds the workflow until it is applied.
        let _ = self.wf.status().await;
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
    fn node(&self, id: &str) -> Option<Node> {
        self.stage.scene().and_then(|s| s.find(id).cloned())
    }
    /// The id of the first node whose id starts with `prefix`.
    fn id_starting(&self, prefix: &str) -> Option<String> {
        self.stage.scene().and_then(|s| {
            s.walk()
                .into_iter()
                .find(|n| n.id.starts_with(prefix))
                .map(|n| n.id.clone())
        })
    }
    async fn say(&self, text: &str) -> Value {
        let out = self.wf.spoken(text).await.expect(text);
        let mut v = out.view;
        v["said"] = out.say.map(Value::from).unwrap_or(Value::Null);
        v
    }
}

fn fixture(name: &str, e: &Env) {
    let v = serde_json::to_value(cs_server::stage::protocol::ServerMsg::Scene {
        rev: 1,
        root: e.stage.scene(),
        title: Some("t".into()),
    })
    .unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/stage_fixtures/server/audio_editor")
        .join(name);
    let v = json!({"type": "scene", "rev": 1, "root": v["root"], "title": v["title"]});
    // A session's id is random: the fixture names a fixed one.
    let mut text = v.to_string();
    while let Some(i) = text.find("edit-").filter(|i| {
        text[i + 5..]
            .chars()
            .take(16)
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            && &text[i + 5..i + 21] != "0123456789abcdef"
    }) {
        text.replace_range(i + 5..i + 21, "0123456789abcdef");
    }
    let v: Value = serde_json::from_str(&text).unwrap();
    if std::env::var_os("STAGE_FIXTURES_WRITE").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
    } else if path.exists() {
        let on_disk: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk, v, "{name}");
    }
}

fn tone(secs: f64, rate: u32) -> Vec<f32> {
    (0..(secs * f64::from(rate)) as usize)
        .map(|i| 0.3 * ((i as f32) * 0.03).sin())
        .collect()
}

fn write_wav(path: &Path, x: &[f32], rate: u32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for s in x {
        w.write_sample((s * 32767.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

// ---------------------------------------------------------------- C2

/// An isolation result stored under `root` (its files real), two voices.
fn stored_result(root: &Path) -> cs_engine::isolate::IsolationResult {
    let r = FakeIsolation::sample(2);
    let d = cs_engine::isolate::cache_dir(root, &r.id);
    std::fs::create_dir_all(&d).unwrap();
    for f in ["original.wav", "vocals.wav"] {
        write_wav(&d.join(f), &tone(1.0, 16_000), 16_000);
    }
    for v in &r.voices {
        write_wav(&d.join(&v.excerpt.file), &tone(6.0, 16_000), 16_000);
        write_wav(&d.join(&v.reference.file), &tone(12.0, 16_000), 16_000);
    }
    std::fs::write(d.join("result.json"), serde_json::to_vec(&r).unwrap()).unwrap();
    assert!(cs_engine::isolate::load_cached(root, &r.id).is_some());
    r
}

async fn at_result(root: &Path) -> (Env, Arc<FakeIsolation>) {
    let r = stored_result(root);
    let iso = Arc::new(FakeIsolation::new(r));
    *iso.root.lock().unwrap() = Some(root.to_path_buf());
    let host = FakeHost::default();
    *host.isolation.lock().unwrap() = Some(iso.clone() as Arc<dyn IsolationHost>);
    let e = env(host);
    e.wf.start(
        "isolate_voices",
        json!({"url": "https://youtu.be/LtzgAqzXAM8?t=47"})
            .as_object()
            .unwrap(),
        Origin::Click,
    )
    .await
    .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
    (e, iso)
}

#[tokio::test]
async fn a_spoken_trim_updates_the_voice_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    let (e, iso) = at_result(tmp.path()).await;
    // No voice named, none heard yet, two voices: asked which.
    let v = e.say("enlève les 2 dernières secondes").await;
    assert!(
        v["invalid"].as_str().unwrap().contains("Quelle voix"),
        "{v}"
    );
    assert!(!iso.calls().iter().any(|c| c.starts_with("edit_voice")));

    let v = e.say("enlève les 2 dernières secondes de la voix 2").await;
    assert!(v.get("invalid").is_none(), "{v}");
    assert_eq!(v["said"], "C’est fait : 10 secondes.");
    let card = e.node("voice-2").unwrap();
    assert_eq!(card.props["title"], "Voix 2 · modifiée");
    let play = e.node("voice-2-play").unwrap();
    assert_eq!(play.props["clip"], "isolation-reference-2");
    assert_eq!(play.props["durationSecs"], 10.0);
    assert!(
        e.node("voice-2-ref").unwrap().props["text"]
            .as_str()
            .unwrap()
            .contains("original : 12,0 s")
    );
    // The editor of that voice is open: a range and the buttons; voice 1
    // is untouched (its clip to clone whole, an Edit button).
    assert!(e.id_starting("voice-2-range-").is_some());
    for b in ["act-keep-2", "act-remove-2", "act-undo-2", "act-restore-2"] {
        assert!(e.node(b).is_some(), "{b}");
    }
    assert_eq!(
        e.node("voice-1-play").unwrap().props["clip"],
        "isolation-reference-1"
    );
    assert_eq!(e.node("voice-1-play").unwrap().props["durationSecs"], 12.0);
    assert!(e.node("act-edit-1").is_some());
    // Edited: Cancel still leaves; undoing has its own words.
    assert!(e.node("cancel").is_some());
    fixture("1_voice_edited.json", &e);
    // Kept with the result on disk: "Reprendre" brings it back.
    let stored = cs_engine::isolate::load_cached(tmp.path(), "0123456789abcdef01234567").unwrap();
    let c = stored.voice(2).unwrap().current_reference();
    assert!(c.edited && (c.secs - 10.0).abs() < 1e-6, "{c:?}");
    assert_eq!(
        c.transcript, None,
        "what is said changed: transcribed again"
    );
    assert!(!stored.voice(1).unwrap().edited());

    // The next edit names no voice: the one being edited.
    let v = e.say("garde de 0 à 1,5 seconde").await;
    assert!(v.get("invalid").is_none(), "{v}");
    assert_eq!(e.node("voice-2-play").unwrap().props["durationSecs"], 1.5);
    let mark = e.node("voice-2-short").unwrap();
    assert!(
        mark.props["text"]
            .as_str()
            .unwrap()
            .contains("Trop court pour cloner"),
        "{:?}",
        mark.props
    );
    // Cloning it explains, with the figures; the edit stays.
    let v = e.say("clone la voix 2").await;
    assert_eq!(
        v["invalid"],
        "Cet extrait dure 1,5 s : il en faut au moins 3 pour cloner une voix. Dites « défais » ou choisissez un passage plus long."
    );
    assert_eq!(e.step().await.as_deref(), Some("iso-result"));
    assert_eq!(e.node("voice-2-play").unwrap().props["durationSecs"], 1.5);
    assert!(!iso.calls().iter().any(|c| c.starts_with("use_voice")));
    // "Écoute" plays what will be cloned.
    let v = e.say("écoute").await;
    assert!(v.get("invalid").is_none(), "{v}");
    assert!(
        e.host
            .calls()
            .contains(&"play Isolation(Reference(2))".to_string()),
        "{:?}",
        e.host.calls()
    );
    // "Défais" undoes the last edit; cloning is possible again.
    let v = e.say("défais").await;
    assert_eq!(v["said"], "Modification annulée : 10 secondes.");
    assert!(e.wf.active().await, "undo ended the workflow");
    assert!(e.node("voice-2-short").is_none());
    // Nothing exceeds the clip: a past-the-end range is refused plainly.
    let v = e.say("garde de 3 à 14 secondes").await;
    assert_eq!(
        v["invalid"],
        "14,0 s dépasse la fin : l’extrait dure 10,0 s."
    );
    let v = e.say("clone la voix 2").await;
    assert_eq!(v["result"]["handover"]["voice"], 2);
    // clone_voice takes the edited reference (the fake's use_voice reads
    // the current one).
    let mut args = Map::new();
    args.insert("isolation".into(), json!("0123456789abcdef01234567"));
    args.insert("isolated_voice".into(), json!(2));
    args.insert("language".into(), json!("fr"));
    args.insert("model".into(), json!("omnivoice"));
    e.wf.start("clone_voice", &args, Origin::Click)
        .await
        .unwrap();
    assert!(iso.calls().iter().any(|c| c.starts_with("use_voice")));
    assert!(e.host.created.lock().unwrap().is_empty(), "consent first");
}

#[tokio::test]
async fn clicked_edits_restore_and_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let (e, iso) = at_result(tmp.path()).await;
    // "Modifier" opens voice 1's editor without changing it.
    e.click("act-edit-1", EventName::Press, json!(null)).await;
    let range = e.id_starting("voice-1-range-").expect("a range");
    assert_eq!(e.node(&range).unwrap().props["durationSecs"], 12.0);
    assert_eq!(
        e.node("voice-1-play").unwrap().props["clip"],
        "isolation-reference-1"
    );
    assert!(e.node("act-undo-1").is_none(), "nothing to undo yet");
    fixture("2_voice_opened.json", &e);
    // Keep without dragging: asked to choose the selection.
    e.click("act-keep-1", EventName::Press, json!(null)).await;
    assert!(
        e.node("wf-notice").unwrap().props["text"]
            .as_str()
            .unwrap()
            .contains("Faites glisser")
    );
    // Dragged, then kept: 4 s.
    e.click(&range, EventName::Range, json!({"start": 2.0, "end": 6.0}))
        .await;
    e.click("act-keep-1", EventName::Press, json!(null)).await;
    assert_eq!(e.node("voice-1-play").unwrap().props["durationSecs"], 4.0);
    let new_range = e.id_starting("voice-1-range-").unwrap();
    assert_ne!(new_range, range, "a new version, a new range");
    // Remove the dragged part of the new version.
    e.click(
        &new_range,
        EventName::Range,
        json!({"start": 1.0, "end": 2.0}),
    )
    .await;
    e.click("act-remove-1", EventName::Press, json!(null)).await;
    assert_eq!(e.node("voice-1-play").unwrap().props["durationSecs"], 3.0);
    // Reopened from the download memory: the edited state.
    let r = iso.reopen("0123456789abcdef01234567").await.unwrap();
    assert!((r.voice(1).unwrap().current_reference().secs - 3.0).abs() < 1e-6);
    // Back to the original, said.
    let v = e.say("rétablis l'original de la voix 1").await;
    assert_eq!(v["said"], "L’original est rétabli : 12 secondes.");
    assert_eq!(e.node("voice-1").unwrap().props["title"], "Voix 1");
    assert!(e.node("cancel").is_some(), "nothing edited: Cancel is back");
    let names: Vec<String> = std::fs::read_dir(cs_engine::isolate::cache_dir(
        tmp.path(),
        "0123456789abcdef01234567",
    ))
    .unwrap()
    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
    .filter(|n| n.contains(".e"))
    .collect();
    assert!(names.is_empty(), "the edited files went: {names:?}");
    // Not edited: "annule" ends the workflow as before.
    e.say("annule").await;
    assert!(!e.wf.active().await);
}

/// The edits the interpreter gives as values (`edit`, `seconds`, `from`,
/// `to`, `voice_number`): run by the same path as words and buttons, for
/// the voice named, else the one played or edited last.
#[tokio::test]
async fn edits_given_as_values_update_the_player_and_the_clip_cloned() {
    let tmp = tempfile::tempdir().unwrap();
    let (e, iso) = at_result(tmp.path()).await;
    let vals = |v: Value| v.as_object().unwrap().clone();
    // One player per voice: the clip that will be cloned, with its length.
    for n in [1, 2] {
        let play = e.node(&format!("voice-{n}-play")).unwrap();
        assert_eq!(play.props["clip"], format!("isolation-reference-{n}"));
        assert_eq!(play.props["durationSecs"], 12.0);
        assert!(
            e.node(&format!("voice-{n}-ref")).unwrap().props["text"]
                .as_str()
                .unwrap()
                .starts_with("À cloner : 12,0 s")
        );
    }
    // The interpreter is told the values this step takes.
    let view = e.wf.interpreter_view().await;
    let keys: Vec<&str> = view["step"]["takes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["key"].as_str())
        .collect();
    assert_eq!(
        keys,
        ["edit", "seconds", "from", "to", "voice_number"],
        "{view}"
    );
    assert_eq!(
        view["step"]["takes"][0]["options"],
        json!(cs_server::workflows::isolate_voices::EDIT_OPS)
    );
    // No voice named, none played or edited, two voices: asked which.
    let out =
        e.wf.fill_spoken(&vals(json!({"edit": "trim_end", "seconds": 2.0})))
            .await
            .unwrap();
    assert!(
        out.view["invalid"]
            .as_str()
            .unwrap()
            .contains("Quelle voix"),
        "{:?}",
        out.view
    );
    // Voice 2 played: "shorten the end by 2 s" is for it.
    e.click("voice-2-play", EventName::Play, json!("start"))
        .await;
    let out =
        e.wf.fill_spoken(&vals(json!({"edit": "trim_end", "seconds": 2.0})))
            .await
            .unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(out.say.as_deref(), Some("C’est fait : 10 secondes."));
    assert_eq!(e.node("voice-2-play").unwrap().props["durationSecs"], 10.0);
    assert_eq!(e.node("voice-1-play").unwrap().props["durationSecs"], 12.0);
    // Voice 1 named: from 0:01 to 7 s kept.
    let out =
        e.wf.fill_spoken(&vals(
            json!({"edit": "keep", "from": 1.0, "to": 7.0, "voice_number": 1}),
        ))
        .await
        .unwrap();
    assert_eq!(out.say.as_deref(), Some("C’est fait : 6 secondes."));
    assert_eq!(e.node("voice-1-play").unwrap().props["durationSecs"], 6.0);
    // Refusals in the user's language; nothing changes.
    let out =
        e.wf.fill_spoken(&vals(json!({"edit": "trim_start", "voice_number": 1})))
            .await
            .unwrap();
    assert!(
        out.view["invalid"]
            .as_str()
            .unwrap()
            .starts_with("Combien de secondes"),
        "{:?}",
        out.view
    );
    let out =
        e.wf.fill_spoken(&vals(json!({"edit": "trim_start", "seconds": 9.0})))
            .await
            .unwrap();
    assert!(out.view.get("invalid").is_some(), "{:?}", out.view);
    assert_eq!(e.node("voice-1-play").unwrap().props["durationSecs"], 6.0);
    // Undo (voice 1, the last edited), then restore voice 2.
    let out =
        e.wf.fill_spoken(&vals(json!({"edit": "undo"})))
            .await
            .unwrap();
    assert_eq!(
        out.say.as_deref(),
        Some("Modification annulée : 12 secondes.")
    );
    let out =
        e.wf.fill_spoken(&vals(json!({"edit": "restore", "voice_number": 2})))
            .await
            .unwrap();
    assert_eq!(
        out.say.as_deref(),
        Some("L’original est rétabli : 12 secondes.")
    );
    assert_eq!(e.node("voice-2").unwrap().props["title"], "Voix 2");
    // Voice 2 again: 3 s off its start, by words now.
    let v = e.say("enlève les 3 premières secondes").await;
    assert_eq!(v["said"], "C’est fait : 9 secondes.");
    // Kept with the result: the clip cloned is the edited one, its pieces
    // the source ranges, its transcript to be redone.
    let stored = cs_engine::isolate::load_cached(tmp.path(), "0123456789abcdef01234567").unwrap();
    let c = stored.voice(2).unwrap().current_reference();
    assert!(c.edited && (c.secs - 9.0).abs() < 1e-6, "{c:?}");
    assert_eq!(c.transcript, None);
    assert!(!stored.voice(1).unwrap().edited());
    // "Clone cette voix": the voice being edited.
    let v = e.say("clone cette voix").await;
    assert_eq!(v["result"]["handover"]["voice"], 2, "{v}");
    let mut args = Map::new();
    args.insert("isolation".into(), json!("0123456789abcdef01234567"));
    args.insert("isolated_voice".into(), json!(2));
    args.insert("language".into(), json!("fr"));
    args.insert("model".into(), json!("omnivoice"));
    e.wf.start("clone_voice", &args, Origin::Click)
        .await
        .unwrap();
    assert!(
        iso.calls()
            .contains(&"use_voice 0123456789abcdef01234567 2".to_string()),
        "{:?}",
        iso.calls()
    );
    assert!(e.host.created.lock().unwrap().is_empty(), "consent first");
}

// ---------------------------------------------------------------- C3

struct Files {
    _dir: tempfile::TempDir,
    root: PathBuf,
    music: PathBuf,
    data: PathBuf,
}

fn files() -> Files {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("world");
    let music = root.join("Home/Music");
    std::fs::create_dir_all(&music).unwrap();
    write_wav(
        &music.join("Entretien secret.wav"),
        &tone(10.0, 16_000),
        16_000,
    );
    write_wav(&music.join("Long.wav"), &tone(30.0, 16_000), 16_000);
    std::fs::write(music.join("notes.txt"), "x").unwrap();
    let data = dir.path().join("data");
    Files {
        _dir: dir,
        root,
        music,
        data,
    }
}

fn workbench_env(f: &Files) -> (Env, Arc<FakeEdits>) {
    let host = FakeHost::default();
    *host.browse_root.lock().unwrap() = Some(f.root.clone());
    *host.start.lock().unwrap() = Some(f.music.clone());
    let edits = Arc::new(FakeEdits::new(f.data.clone()));
    *host.edits.lock().unwrap() = Some(edits.clone() as Arc<dyn EditHost>);
    (env(host), edits)
}

fn entry_id(e: &Env, name: &str) -> String {
    let n = e.node("files").unwrap();
    n.props["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == name)
        .unwrap_or_else(|| panic!("{name} in {:?}", n.props["entries"]))["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn open(e: &Env, name: &str) {
    let id = entry_id(e, name);
    e.click(
        "files",
        EventName::Press,
        json!({"action": "open", "entry": id}),
    )
    .await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("wb-editor"));
}

/// Nothing the model receives names the file.
async fn no_file_name(e: &Env, also: &[&Value]) {
    let mut seen = vec![
        e.wf.status().await.unwrap_or(Value::Null).to_string(),
        e.wf.context(cs_lang::Lang::French)
            .await
            .unwrap_or_default(),
    ];
    seen.extend(also.iter().map(|v| v.to_string()));
    for s in seen {
        assert!(!s.contains("Entretien") && !s.contains("Long.wav"), "{s}");
        assert!(!s.contains("/Music"), "{s}");
    }
}

#[tokio::test]
async fn browse_open_edit_listen_undo_transcribe_and_export() {
    let f = files();
    let before = std::fs::read(f.music.join("Entretien secret.wav")).unwrap();
    let (e, edits) = workbench_env(&f);
    let v =
        e.wf.start("audio_workbench", &Map::new(), Origin::Voice)
            .await
            .unwrap()
            .view;
    assert_eq!(v["step"]["id"], "wb-files");
    settle().await;
    no_file_name(&e, &[&v]).await;
    open(&e, "Entretien secret.wav").await;
    let play = e.node("wb-play").unwrap();
    let clip0 = play.props["clip"].as_str().unwrap().to_string();
    assert!(
        clip0.starts_with("edit-") && clip0.ends_with("-0"),
        "{clip0}"
    );
    assert_eq!(play.props["durationSecs"], 10.0);
    assert!(
        e.node("wb-file").unwrap().props["text"]
            .as_str()
            .unwrap()
            .starts_with("Entretien secret.wav · 10,0 s"),
        "the name is shown on the page"
    );
    no_file_name(&e, &[]).await;
    // Spoken edits, exact amounts.
    let v = e.say("enlève les 2 dernières secondes").await;
    assert_eq!(v["said"], "C’est fait : 8 secondes.");
    let play = e.node("wb-play").unwrap();
    assert_eq!(play.props["durationSecs"], 8.0);
    assert!(play.props["clip"].as_str().unwrap().ends_with("-1"));
    let v = e.say("enlève la première seconde").await;
    assert_eq!(v["said"], "C’est fait : 7 secondes.");
    // Listen: the version shown.
    e.say("écoute").await;
    let calls = e.host.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("play Edited") && c.contains("version: 2")),
        "{calls:?}"
    );
    // "Défais": the last edit only.
    let v = e.say("défais").await;
    assert_eq!(v["said"], "Modification annulée : 8 secondes.");
    assert!(e.wf.active().await);
    // No minimum while editing: one second is fine.
    e.say("garde de 0 à 1 seconde").await;
    assert_eq!(e.node("wb-play").unwrap().props["durationSecs"], 1.0);
    assert!(e.node("wb-short").is_some());
    fixture("3_editor_short.json", &e);
    // Cloning it explains with the figures; the edit stays.
    let v = e.say("clone cette voix").await;
    assert_eq!(
        v["invalid"],
        "Cet extrait dure 1,0 s : il en faut au moins 3 pour cloner une voix. Dites « défais » ou choisissez un passage plus long."
    );
    assert_eq!(e.node("wb-play").unwrap().props["durationSecs"], 1.0);
    // Back to the original; an empty result is refused plainly.
    e.say("rétablis l'original").await;
    let v = e.say("enlève les 12 dernières secondes").await;
    assert_eq!(
        v["invalid"],
        "Il ne resterait rien : l’extrait dure 10,0 s."
    );
    // Dragged selection, removed by click.
    let range = e.id_starting("wb-range-").unwrap();
    e.click(&range, EventName::Range, json!({"start": 4.0, "end": 6.0}))
        .await;
    e.click("act-remove", EventName::Press, json!(null)).await;
    assert_eq!(e.node("wb-play").unwrap().props["durationSecs"], 8.0);
    // Transcribed in the language said; shown, not read.
    let v = e.say("transcris en anglais").await;
    assert_eq!(v["said"], "Voici la transcription.");
    assert!(edits.calls().contains(&"transcribe 8.0 s en".to_string()));
    assert_eq!(
        e.node("wb-transcript").unwrap().props["text"],
        "Bonjour, ceci est un essai."
    );
    assert!(
        e.node("wb-transcript-by").unwrap().props["text"]
            .as_str()
            .unwrap()
            .contains("(anglais)")
    );
    // Saved: never over the file it comes from.
    let src = f.music.join("Entretien secret.wav");
    *edits.save_to.lock().unwrap() = Some(src.clone());
    let v = e.say("enregistre sous").await;
    assert_eq!(
        v["invalid"],
        "Je ne remplace jamais le fichier d’origine : choisissez un autre nom."
    );
    let out = f.music.join("Entretien court.wav");
    *edits.save_to.lock().unwrap() = Some(out.clone());
    e.click("answer", EventName::Select, json!("export")).await;
    let (y, rate) = cs_engine::edit::read_mono(&out).unwrap();
    assert_eq!(y.len(), 8 * rate as usize);
    assert!(
        edits
            .calls()
            .iter()
            .any(|c| c == "save dialog Entretien secret (modifié).wav")
    );
    // Isolating a file's voices: said plainly, not yet.
    let v = e.say("isole les voix").await;
    assert!(v["invalid"].as_str().unwrap().contains("pas encore"), "{v}");
    no_file_name(&e, &[]).await;
    // Closed: the working copy goes, the user's file is as it was.
    let id = clip0
        .trim_start_matches("edit-")
        .trim_end_matches("-0")
        .to_string();
    assert!(cs_engine::edit::session_dir(&f.data, &id).exists());
    let v = e.say("ferme").await;
    assert_eq!(v["result"]["closed"], true);
    assert!(!cs_engine::edit::session_dir(&f.data, &id).exists());
    assert_eq!(std::fs::read(&src).unwrap(), before);
}

#[tokio::test]
async fn clone_this_voice_hands_over_with_consent_untouched() {
    let f = files();
    let (e, edits) = workbench_env(&f);
    e.wf.start("audio_workbench", &Map::new(), Origin::Voice)
        .await
        .unwrap();
    settle().await;
    open(&e, "Entretien secret.wav").await;
    e.say("enlève les 2 dernières secondes").await;
    let v = e.say("clone cette voix").await;
    assert_eq!(v["result"]["handover"], "clone_voice");
    assert!(v["result"].get("private").is_none(), "{v}");
    no_file_name(&e, &[&v]).await;
    let done = e.host.done.lock().unwrap().clone();
    let (name, result) = done.last().unwrap();
    assert_eq!(name, "audio_workbench");
    let session = result["private"]["edited"].as_str().unwrap().to_string();
    // The app starts clone_voice with the edited clip (workflow_done).
    let mut args = Map::new();
    args.insert("edited".into(), json!(session));
    args.insert("language".into(), json!("fr"));
    args.insert("model".into(), json!("omnivoice"));
    let v =
        e.wf.start("clone_voice", &args, Origin::Click)
            .await
            .unwrap()
            .view;
    assert!(edits.calls().contains(&"use_as_reference 8.00".to_string()));
    // No take, no file step: ConfirmField for the name, then the transcript and the consent.
    assert_eq!(v["step"]["id"], "details");
    no_file_name(&e, &[&v]).await;
    e.say("Interview").await;
    e.say("oui").await;
    e.click("answer", EventName::Submit, json!({"text": "Bonjour."}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    let consent = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(consent.contains("cet enregistrement"), "{consent}");
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert!(
        e.host.created.lock().unwrap().is_empty(),
        "no tick, no voice"
    );
}

#[tokio::test]
async fn a_long_single_span_goes_to_the_range_step() {
    let f = files();
    let (e, _edits) = workbench_env(&f);
    e.wf.start("audio_workbench", &Map::new(), Origin::Voice)
        .await
        .unwrap();
    settle().await;
    open(&e, "Long.wav").await;
    e.say("enlève les 4 premières secondes").await;
    let v = e.say("clone cette voix").await;
    assert_eq!(v["result"]["handover"], "clone_voice");
    let done = e.host.done.lock().unwrap().clone();
    let p = &done.last().unwrap().1["private"];
    assert_eq!(p["start"], 4.0);
    assert_eq!(p["end"], 30.0);
    let mut args = Map::new();
    for k in ["start", "end"] {
        args.insert(k.into(), p[k].clone());
    }
    args.insert("path".into(), p["file"].clone());
    args.insert("name".into(), json!("Long"));
    args.insert("language".into(), json!("fr"));
    args.insert("model".into(), json!("omnivoice"));
    let v =
        e.wf.start("clone_voice", &args, Origin::Click)
            .await
            .unwrap()
            .view;
    assert_eq!(v["step"]["id"], "range");
    let range = e.node("answer").unwrap();
    assert_eq!(range.props["start"], 4.0);
    assert_eq!(range.props["end"], 24.0, "20 s at most, as file mode");
    no_file_name(&e, &[&v]).await;
    // A span made of two pieces over 20 s: asked to keep a shorter part.
    e.wf.cancel(None).await.unwrap();
    e.wf.start("audio_workbench", &Map::new(), Origin::Voice)
        .await
        .unwrap();
    settle().await;
    open(&e, "Long.wav").await;
    e.say("supprime de 5 à 6 secondes").await;
    let v = e.say("clone cette voix").await;
    assert!(
        v["invalid"]
            .as_str()
            .unwrap()
            .contains("il en faut 20 au plus"),
        "{v}"
    );
}

#[test]
fn the_page_may_play_edit_clips_only_by_id() {
    use cs_server::editing::EditClip;
    assert!(EditClip::parse("edit-0123456789abcdef-2").is_some());
    assert!(EditClip::parse("edit-/etc/passwd-2").is_none());
    assert_eq!(
        cs_server::isolation::IsolationClip::parse("isolation-reference-2"),
        Some(cs_server::isolation::IsolationClip::Reference(2))
    );
}

#[tokio::test]
async fn a_downloaded_voice_note_is_cloned_without_its_path_in_view() {
    let host = FakeHost::default();
    let note = PathBuf::from(
        "/Users/someone/Downloads/Clone Studio/Voice note 2026-01-01 at 14.12.33.ogg",
    );
    *host.recent.lock().unwrap() = Some(note);
    let e = env(host);
    let mut args = Map::new();
    args.insert("download".into(), json!("last"));
    args.insert("name".into(), json!("Maman"));
    args.insert("language".into(), json!("fr"));
    args.insert("model".into(), json!("omnivoice"));
    let v =
        e.wf.start("clone_voice", &args, Origin::Model)
            .await
            .unwrap()
            .view;
    assert_eq!(v["step"]["id"], "range", "{v}");
    let seen = format!(
        "{v} {}",
        e.wf.context(cs_lang::Lang::French)
            .await
            .unwrap_or_default()
    );
    assert!(
        !seen.contains("WhatsApp") && !seen.contains("Downloads"),
        "{seen}"
    );
    assert!(e.host.created.lock().unwrap().is_empty(), "consent first");
    // Nothing downloaded: said plainly.
    let e = env(FakeHost::default());
    let err =
        e.wf.start("clone_voice", &args, Origin::Model)
            .await
            .unwrap_err();
    assert!(
        err.message.contains("Aucun fichier audio"),
        "{}",
        err.message
    );
}

/// "Envoie-le à Alice par WhatsApp" in the editor: the file open there (its
/// edited version once edited) becomes the file last chosen and the
/// workbench hands over to send_voice_message; no name reaches the model.
#[tokio::test]
async fn send_it_hands_the_open_file_over_as_the_file_last_chosen() {
    let f = files();
    let (e, _edits) = workbench_env(&f);
    e.wf.start("audio_workbench", &Map::new(), Origin::Voice)
        .await
        .unwrap();
    settle().await;
    open(&e, "Entretien secret.wav").await;
    let picked = e.host.last_file.lock().unwrap().clone().unwrap();
    assert!(picked.ends_with("Entretien secret.wav"), "{picked:?}");
    let v = e.say("envoie-le à Alice par WhatsApp").await;
    no_file_name(&e, &[&v]).await;
    let done = e.host.done.lock().unwrap().clone();
    let (name, result) = done.last().unwrap();
    assert_eq!(name, "audio_workbench");
    assert_eq!(result["send"]["to"], "Alice");
    assert_eq!(result["send"]["site"], "web.whatsapp.com");
    assert_eq!(e.host.last_file.lock().unwrap().clone(), Some(picked));
    // Edited: its edited version is the one handed over.
    e.wf.start("audio_workbench", &Map::new(), Origin::Voice)
        .await
        .unwrap();
    settle().await;
    open(&e, "Entretien secret.wav").await;
    e.say("enlève les 2 dernières secondes").await;
    e.say("envoie-le à Alice").await;
    let last = e.host.last_file.lock().unwrap().clone().unwrap();
    assert!(
        last.file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('v')),
        "{last:?}"
    );
    assert!(last.is_file());
}
