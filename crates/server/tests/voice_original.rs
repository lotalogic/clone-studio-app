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

//! `clone_voice` with `from_voice`: a voice made again with another model
//! from the recording kept with one of the user's voices. The old voice is
//! untouched, its model is not offered, its kept transcript is shown to be
//! checked, and the consent step is the one of its source, by click only.

use cs_engine::voices::{KeptOriginal, OriginalVersion, VideoSource};
use cs_engine::{ModelId, RefTextSource, ReferenceSource, VoiceMeta};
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
    wf: Arc<Workflows>,
}

fn voice(id: &str, name: &str, language: &str, kept: bool, video: bool) -> VoiceMeta {
    VoiceMeta {
        id: id.into(),
        name: name.into(),
        language: language.into(),
        model: ModelId::Zonos3Mini,
        ref_text: String::new(),
        ref_text_source: RefTextSource::None,
        created_unix: 1,
        engine: "zonos3-mini".into(),
        source: video.then(|| {
            ReferenceSource::Video(
                VideoSource::new("https://youtu.be/dQw4w9WgXcQ", 3.0, 12.0, None).unwrap(),
            )
        }),
        cleaning: None,
        conditions: None,
        tuning: None,
        reference_level: None,
        output_level: None,
        original: kept.then(|| KeptOriginal {
            secs: 8.0,
            rate: 48_000,
            used: OriginalVersion::Original,
            text: "Bonjour à tous.".into(),
            text_source: Some(RefTextSource::Confirmed),
            saved_unix: 1,
            group: String::new(),
        }),
        clone_secs: None,
        original_dropped: false,
    }
}

fn env() -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    *host.more_voices.lock().unwrap() = vec![
        voice("va", "Alice", "fr", true, true),
        voice("vb", "Bob", "fr", false, false),
        voice("vc", "Carol", "en", true, false),
    ];
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(cs_server::workflows::clone_voice::Def)],
        Duration::from_secs(600),
    );
    Env { stage, host, wf }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

impl Env {
    async fn click(&self, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: "answer".into(),
            name,
            value: Some(value),
        });
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }
    async fn start(&self, a: Value) -> Result<Value, String> {
        self.wf
            .start("clone_voice", &args(a), Origin::Voice)
            .await
            .map(|o| o.view)
            .map_err(|e| e.message)
    }
}

#[tokio::test]
async fn a_voice_is_made_again_with_another_model_after_consent() {
    let e = env();
    let v = e
        .start(json!({"from_voice": "alice", "model": "omnivoice"}))
        .await
        .unwrap();
    assert!(e.host.calls().iter().any(|c| c == "use original va"));
    // No take, no review: the name (prefilled), then the transcript kept
    // with the recording, to be checked.
    assert_eq!(v["step"]["id"], "details", "{v}");
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["expects"]["fields"][0]["value"], "Alice", "{s}");
    assert_eq!(s["values"]["language"], "fr", "{s}");
    let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(
        scene.contains("Depuis l’enregistrement gardé avec « Alice »"),
        "{scene}"
    );
    e.click(EventName::Submit, json!({"text": "Alice 2"})).await;
    assert_eq!(e.step().await.as_deref(), Some("transcript"));
    assert!(
        !e.host.calls().iter().any(|c| c.starts_with("transcribe")),
        "the kept transcript is used"
    );
    let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(scene.contains("Bonjour à tous."), "{scene}");
    e.click(EventName::Submit, json!({"text": "Bonjour à tous."}))
        .await;
    // The consent of its source (a video), by click only.
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    let consent = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(consent.contains("cette vidéo"), "{consent}");
    let _ = e.wf.spoken("oui je consens").await;
    e.click(EventName::Press, json!("confirm")).await;
    assert!(
        e.host.created.lock().unwrap().is_empty(),
        "no tick, no voice"
    );
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].name, "Alice 2");
    assert_eq!(created[0].language, "fr");
    assert_eq!(created[0].model, ModelId::Omnivoice);
    assert!(
        matches!(&created[0].text, Some(VoiceText::Transcript(t)) if t == "Bonjour à tous."),
        "{:?}",
        created[0].text
    );
}

#[tokio::test]
async fn its_own_model_is_not_offered_and_the_language_is_the_voices() {
    let e = env();
    // Carol speaks English: the new voice too, whatever the default.
    let v = e.start(json!({"from_voice": "vc"})).await.unwrap();
    assert_eq!(v["step"]["id"], "details", "{v}");
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["language"], "en", "{s}");
    // One other model clones: it is taken, the old one is not.
    assert_eq!(s["values"]["model"], "omnivoice", "{s}");
    // Without an English model besides its own, it is said.
    let e = env();
    e.host
        .models
        .lock()
        .unwrap()
        .retain(|m| m.id == ModelId::Zonos3Mini);
    let r = e.start(json!({"from_voice": "Carol"})).await;
    assert!(
        r.as_ref().is_err_and(|m| m.contains("Aucun autre modèle")),
        "{r:?}"
    );
    assert!(e.wf.status().await.is_none());
}

#[tokio::test]
async fn the_model_step_shows_the_voices_model_disabled() {
    let e = env();
    e.host
        .models
        .lock()
        .unwrap()
        .push(cs_engine::ModelInfo::new(
            ModelId::from_static("qwen3-tts-audiocpp"),
            true,
        ));
    e.start(json!({"from_voice": "Alice", "name": "Alice bis"}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("model"));
    let s = e.wf.status().await.unwrap();
    let options = s["step"]["expects"]["options"].as_array().unwrap().clone();
    let zonos = options
        .iter()
        .find(|o| o["id"] == "zonos3-mini")
        .unwrap_or_else(|| panic!("{options:?}"));
    assert!(
        zonos["reason"]
            .as_str()
            .is_some_and(|d| d.contains("Déjà le modèle de « Alice »")),
        "{zonos}"
    );
    assert!(
        options
            .iter()
            .filter(|o| o["id"] != "zonos3-mini")
            .all(|o| o["disabled"] != true),
        "{options:?}"
    );
}

#[tokio::test]
async fn refused_without_a_kept_recording_or_with_its_own_model() {
    for (a, why) in [
        (json!({"from_voice": "Bob"}), "ne garde pas"),
        (json!({"from_voice": "Zorglub"}), "Aucune de vos voix"),
        (
            json!({"from_voice": "Alice", "model": "zonos3-mini"}),
            "déjà faite avec",
        ),
    ] {
        let e = env();
        let r = e.start(a.clone()).await;
        assert!(r.as_ref().is_err_and(|m| m.contains(why)), "{a}: {r:?}");
        assert!(e.wf.status().await.is_none(), "{a}");
        assert!(
            !e.host.calls().iter().any(|c| c.starts_with("use original")),
            "{a}: nothing loaded"
        );
    }
}

/// Several models ticked from the old voice's recording: one voice each,
/// named with the model when the name is the old one, all after one
/// consent listing them; a model that fails leaves the others made.
#[tokio::test]
async fn several_models_make_one_voice_each_and_a_failure_keeps_the_others() {
    let e = env();
    e.host
        .models
        .lock()
        .unwrap()
        .push(cs_engine::ModelInfo::new(
            ModelId::from_static("qwen3-tts-audiocpp"),
            true,
        ));
    *e.host.fail_models.lock().unwrap() = vec![ModelId::from_static("qwen3-tts-audiocpp")];
    let v = e
        .start(json!({"from_voice": "Carol", "models": ["omnivoice", "qwen3-tts-audiocpp"]}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "details", "{v}");
    e.click(EventName::Submit, json!({"text": "Carol"})).await;
    assert_eq!(e.step().await.as_deref(), Some("transcript"));
    e.click(EventName::Submit, json!({"text": "Bonjour à tous."}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    let consent = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(consent.contains("OmniVoice, Qwen3"), "{consent}");
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(created.len(), 2);
    // One name, one line per model: the model is not added to the name.
    assert_eq!(created[0].name, "Carol");
    assert_eq!(created[1].name, "Carol");
    assert_eq!(created[0].from_voice.as_deref(), Some("vc"));
    assert_eq!(created[1].model, ModelId::from_static("qwen3-tts-audiocpp"));
    assert_eq!(created[1].from_voice.as_deref(), Some("vc"));
    assert_eq!(e.step().await.as_deref(), Some("result"));
    let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(
        scene.contains("Carol · OmniVoice · créée en 2,5 s"),
        "{scene}"
    );
    assert!(scene.contains("voix non créée"), "{scene}");
    let s = e.wf.status().await.unwrap();
    let voices = s["step"]["result"]["voices"].as_array().unwrap().clone();
    assert_eq!(voices.len(), 2, "{s}");
    assert_eq!(voices[0]["clone_secs"], 2.5);
    assert!(voices[1]["error"].is_string());
}

impl Env {
    async fn press(&self, id: &str) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name: EventName::Press,
            value: None,
        });
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
}

/// The model step of a new voice: its boxes, the one in use ticked by
/// default; any number ticked; Continue makes one voice per model, the
/// second from the recording the first kept.
#[tokio::test]
async fn the_model_step_ticks_the_model_in_use_and_takes_several() {
    let e = env();
    *e.host.current_model.lock().unwrap() = Some(ModelId::Zonos3Mini);
    e.start(json!({"mode": "script", "name": "Ana", "language": "fr", "choose_model": true}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("model"));
    let scene = serde_json::to_value(e.stage.scene().unwrap()).unwrap();
    let answer = find(&scene, "answer").unwrap();
    assert_eq!(answer["props"]["multi"], true);
    assert_eq!(answer["props"]["value"], json!(["zonos3-mini"]));
    // Both ticked, then Continue.
    e.click(EventName::Select, json!(["zonos3-mini", "omnivoice"]))
        .await;
    let scene = serde_json::to_value(e.stage.scene().unwrap()).unwrap();
    assert_eq!(
        find(&scene, "answer").unwrap()["props"]["value"],
        json!(["zonos3-mini", "omnivoice"])
    );
    assert_eq!(e.step().await.as_deref(), Some("model"), "a tick stays");
    e.press("act-models-go").await;
    let s = e.wf.status().await.unwrap();
    assert_ne!(s["step"]["id"], "model", "{s}");
    // On to the take (the consent listing the models is checked from a
    // kept recording above, where no take is needed).
    assert_eq!(e.step().await.as_deref(), Some("record"));
}

/// Said: "with all of them" ticks every model that can make the voice.
#[tokio::test]
async fn all_of_them_said_on_the_model_step() {
    let e = env();
    e.start(json!({"mode": "script", "name": "Ana", "language": "fr", "choose_model": true}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("model"));
    let out = e.wf.spoken("avec tous les modèles").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    let s = e.wf.status().await.unwrap();
    assert_ne!(s["step"]["id"], "model", "{s}");
    assert!(
        s["params"]["known"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == "model"),
        "{s}"
    );
}

fn find<'a>(n: &'a Value, id: &str) -> Option<&'a Value> {
    if n["id"] == id {
        return Some(n);
    }
    for k in ["root", "children"] {
        match &n[k] {
            Value::Array(a) => {
                if let Some(f) = a.iter().find_map(|c| find(c, id)) {
                    return Some(f);
                }
            }
            v @ Value::Object(_) => {
                if let Some(f) = find(v, id) {
                    return Some(f);
                }
            }
            _ => {}
        }
    }
    None
}

impl Env {
    async fn toggle(&self, id: &str, on: bool) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name: EventName::Change,
            value: Some(json!(on)),
        });
        tokio::time::sleep(Duration::from_millis(60)).await;
    }

    /// From an old voice's recording to its consent step.
    async fn to_consent(&self, args: Value) {
        self.start(args).await.unwrap();
        self.click(EventName::Submit, json!({"text": "Carol"}))
            .await;
        self.click(EventName::Submit, json!({"text": "Bonjour à tous."}))
            .await;
        assert_eq!(self.step().await.as_deref(), Some("consent"));
    }
}

fn keep_switch(e: &Env) -> Value {
    let scene = serde_json::to_value(e.stage.scene().unwrap()).unwrap();
    find(&scene, "act-keep-original").unwrap().clone()
}

/// The recording is kept by default: the switch is on and nothing is
/// deleted after the voice is made.
#[tokio::test]
async fn the_recording_is_kept_by_default() {
    let e = env();
    e.to_consent(json!({"from_voice": "Carol", "model": "omnivoice"}))
        .await;
    let sw = keep_switch(&e);
    assert_eq!(sw["props"]["value"], true, "{sw}");
    assert_eq!(sw["trusted"], true);
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    assert!(
        !e.host
            .calls()
            .iter()
            .any(|c| c.starts_with("forget original"))
    );
}

/// Unticked: every model ticked still makes its voice from the recording,
/// then the recording of each is deleted (and the result says nothing
/// about it was kept).
#[tokio::test]
async fn unticked_every_voice_is_made_then_its_recording_deleted() {
    let e = env();
    e.host
        .models
        .lock()
        .unwrap()
        .push(cs_engine::ModelInfo::new(
            ModelId::from_static("qwen3-tts-audiocpp"),
            true,
        ));
    e.to_consent(json!({"from_voice": "Carol", "models": ["omnivoice", "qwen3-tts-audiocpp"]}))
        .await;
    e.toggle("act-keep-original", false).await;
    assert_eq!(keep_switch(&e)["props"]["value"], false);
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    assert_eq!(e.host.created.lock().unwrap().len(), 2);
    let calls = e.host.calls();
    let forgotten: Vec<_> = calls
        .iter()
        .filter(|c| c.starts_with("forget original"))
        .collect();
    assert_eq!(forgotten, ["forget original v1", "forget original v2"]);
    // Both forgotten only after both were made.
    let last_create = calls
        .iter()
        .rposition(|c| c.starts_with("create "))
        .unwrap();
    let first_forget = calls.iter().position(|c| c.starts_with("forget ")).unwrap();
    assert!(last_create < first_forget, "{calls:?}");
}

/// Never from a model or a word: the value is the click's alone.
#[tokio::test]
async fn keeping_the_recording_is_never_set_by_a_model() {
    let e = env();
    e.to_consent(json!({"from_voice": "Carol", "model": "omnivoice", "keep_original": false}))
        .await;
    assert_eq!(keep_switch(&e)["props"]["value"], true);
    let values = json!({"keep_original": false});
    let _ =
        e.wf.answer_from_model(None, None, None, values.as_object(), None)
            .await;
    let _ =
        e.wf.answer_from_model(None, None, None, None, Some("act-keep-original"))
            .await;
    assert_eq!(keep_switch(&e)["props"]["value"], true);
    let _ = e.wf.spoken("ne garde pas l'enregistrement").await;
    assert_eq!(keep_switch(&e)["props"]["value"], true);
    // A fresh clone is back at the default, whatever the last one chose.
    e.toggle("act-keep-original", false).await;
    e.wf.cancel(None).await.unwrap();
    e.to_consent(json!({"from_voice": "Carol", "model": "omnivoice"}))
        .await;
    assert_eq!(keep_switch(&e)["props"]["value"], true);
}

/// A voice of the same name with the same model: a trusted step asks
/// before the consent; Overwrite is a click with its box ticked, never a
/// word nor the model's answer; the new voice then takes the old one's id.
#[tokio::test]
async fn a_name_and_model_already_there_is_overwritten_only_by_a_click() {
    let e = env();
    let mut old = voice("vo", "carol", "en", false, false);
    old.model = ModelId::Omnivoice;
    e.host.more_voices.lock().unwrap().push(old);
    *e.host.assistant.lock().unwrap() = Some("vo".into());
    e.start(json!({"from_voice": "Carol", "model": "omnivoice"}))
        .await
        .unwrap();
    e.click(EventName::Submit, json!({"text": "Carol"})).await;
    assert_eq!(e.step().await.as_deref(), Some("name-conflict"));
    let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(scene.contains("carol · OmniVoice"), "{scene}");
    assert!(scene.contains("l’assistant parle"), "{scene}");
    // Neither a word nor the model's answer overwrites.
    let _ = e.wf.spoken("oui écrase-la").await;
    assert_eq!(e.step().await.as_deref(), Some("name-conflict"));
    let _ =
        e.wf.answer_from_model(None, None, None, None, Some("confirm"))
            .await;
    assert_eq!(e.step().await.as_deref(), Some("name-conflict"));
    // Without its box ticked, the click is refused.
    e.click(EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("name-conflict"));
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("transcript"));
    e.click(EventName::Submit, json!({"text": "Bonjour à tous."}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].name, "Carol");
    assert_eq!(created[0].replace.as_deref(), Some("vo"));
}

/// Keep both, said or clicked: the name is asked again, and another name
/// makes a new voice beside the old one.
#[tokio::test]
async fn keep_both_asks_another_name_and_never_replaces() {
    let e = env();
    let mut old = voice("vo", "Carol", "en", false, false);
    old.model = ModelId::Omnivoice;
    e.host.more_voices.lock().unwrap().push(old);
    e.start(json!({"from_voice": "Carol", "model": "omnivoice"}))
        .await
        .unwrap();
    e.click(EventName::Submit, json!({"text": "Carol"})).await;
    assert_eq!(e.step().await.as_deref(), Some("name-conflict"));
    e.wf.spoken("on garde les deux").await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("details"));
    e.click(EventName::Submit, json!({"text": "Carol 2"})).await;
    assert_eq!(e.step().await.as_deref(), Some("transcript"));
    e.click(EventName::Submit, json!({"text": "Bonjour à tous."}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    e.click(EventName::Change, json!(true)).await;
    e.click(EventName::Press, json!("confirm")).await;
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(created[0].name, "Carol 2");
    assert_eq!(created[0].replace, None);
}

/// The name exists with another model only: no question, one line says
/// the new voice joins the name.
#[tokio::test]
async fn a_name_with_other_models_only_is_joined_without_a_question() {
    let e = env();
    e.start(json!({"from_voice": "Carol", "model": "omnivoice"}))
        .await
        .unwrap();
    e.click(EventName::Submit, json!({"text": "Carol"})).await;
    assert_eq!(e.step().await.as_deref(), Some("transcript"));
}

/// A name given up front: the question comes before the take, so nothing
/// is recorded for a voice the user would not make.
#[tokio::test]
async fn the_conflict_is_asked_before_the_take() {
    let e = env();
    e.start(json!({"mode": "script", "name": "ALICE", "language": "fr", "model": "zonos3-mini"}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("name-conflict"));
    e.press("act-keep-both").await;
    assert_eq!(e.step().await.as_deref(), Some("details"));
}
