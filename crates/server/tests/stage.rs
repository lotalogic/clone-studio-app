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

//! The stage end to end: the WebSocket over real loopback sockets, the
//! `ui_*` and workflow tools, `clone_voice` with a fake host (clicks only,
//! model answers, voice answers, cancel at each step), the trust rules, and
//! the JSON fixtures the page is written against
//! (`tests/stage_fixtures/`; `STAGE_FIXTURES_WRITE=1` rewrites them).

use cs_engine::{ModelId, ModelInfo};
use cs_server::stage::protocol::{ClientMsg, EventName, Node, Op};
use cs_server::stage::scene::Allow;
use cs_server::stage::{
    Approval, AudioSource, Framing, PresenceState, PresenceStyle, PressAction, Role, ServerMsg,
    Stage, StaticFiles, Tone,
};
use cs_server::workflows::fake::{FakeHost, stage_tools};
use cs_server::workflows::{Origin, VoiceText, Workflows};
use cs_server::{TokenCell, ToolOutput, Tools};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

/// An absolute path on this platform: Unix paths as they are, on Windows
/// the same on drive C (`/Users/me` is not absolute there).
fn abs(unix: &str) -> String {
    if cfg!(windows) {
        format!("C:{unix}")
    } else {
        unix.to_string()
    }
}
use tokio_tungstenite::tungstenite::{self, Message, client::IntoClientRequest};

const TOKEN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    wf: Arc<Workflows>,
    tools: Tools,
    _dir: tempfile::TempDir,
}

fn env_with(host: FakeHost, idle: Duration) -> Env {
    let stage = Stage::new("fr");
    let host = Arc::new(host);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(cs_server::workflows::clone_voice::Def)],
        idle,
    );
    let dir = tempfile::tempdir().unwrap();
    let tools = stage_tools(stage.clone(), wf.clone(), &dir.path().join("q"));
    Env {
        stage,
        host,
        wf,
        tools,
        _dir: dir,
    }
}

fn env() -> Env {
    env_with(FakeHost::default(), Duration::from_secs(600))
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

    /// A model's tool call, and what it leads to: a call that puts a step
    /// at work comes back at once (its turn is not held), told so; the
    /// view is then the one the work ends on, as the next call reads it.
    async fn call(&self, name: &str, args: Value) -> ToolOutput {
        let mut out = self
            .tools
            .run(name, args.as_object().cloned())
            .await
            .unwrap();
        if let Some(v) = out.structured.as_ref()
            && v["working"] == true
            && v["invalid"].is_null()
        {
            assert!(v["note"].is_string(), "the model is told it goes on: {v}");
            if let Some(after) = self.wf.status().await {
                out.structured = Some(after);
            }
        }
        out
    }

    async fn answer(&self, answer: Value) -> Value {
        let s = self.wf.status().await.unwrap();
        let out = self
            .call(
                "workflow_answer",
                json!({"workflow_id": s["workflow_id"], "step_id": s["step"]["id"], "answer": answer}),
            )
            .await;
        assert!(!out.is_error, "{}", out.summary);
        out.structured.unwrap()
    }

    /// Ticks the trusted consent box and confirms, as the page does.
    async fn consent_click(&self) {
        self.click("answer", EventName::Change, json!(true)).await;
        self.click("answer", EventName::Press, json!("confirm"))
            .await;
    }
}

// ---------------------------------------------------------------- clone_voice

#[tokio::test]
async fn clone_voice_by_clicks_only() {
    let e = env();
    let out =
        e.wf.start("clone_voice", &Map::new(), Origin::Click)
            .await
            .unwrap();
    assert_eq!(out.view["step"]["id"], "mode");
    let scene = e.stage.scene().unwrap();
    assert!(
        scene.walk().iter().all(|n| n.trusted),
        "workflow scenes are trusted"
    );
    e.click("answer", EventName::Select, json!("script")).await;
    assert_eq!(e.step().await.as_deref(), Some("details"));
    // ConfirmField pre-filled: user can open the model picker via act-change-model
    // or submit directly with the default voice model.
    e.click("act-change-model", EventName::Press, Value::Null)
        .await;
    assert_eq!(e.step().await.as_deref(), Some("model"));
    e.click("answer", EventName::Select, json!("omnivoice"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("details"));
    e.click("answer", EventName::Submit, json!({"text": "Ma voix"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("record"));
    let scene = e.stage.scene().unwrap();
    assert!(
        scene.find("script").unwrap().props["text"]
            .as_str()
            .unwrap()
            .starts_with("Samedi")
    );
    e.click("answer", EventName::Record, json!("start")).await;
    e.click("answer", EventName::Record, json!("stop")).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));
    e.click("hear", EventName::Play, json!("start")).await;
    // Explicit cleaning choice runs DeepFilterNet and shows the A/B version step.
    e.click("answer", EventName::Select, json!("clean")).await;
    assert_eq!(e.step().await.as_deref(), Some("version"));
    e.click("answer", EventName::Select, json!("cleaned")).await;
    // Script mode: no transcript check.
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    // A press without the tick creates nothing.
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    assert!(e.host.created.lock().unwrap().is_empty());
    e.consent_click().await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].name, "Ma voix");
    assert!(matches!(&created[0].text, Some(VoiceText::Script(s)) if s.starts_with("Samedi")));
    e.click("answer", EventName::Select, json!("listen")).await;
    e.click("answer", EventName::Select, json!("finish")).await;
    assert!(!e.wf.active().await);
    assert!(!e.stage.workflow_active());
    let calls = e.host.calls();
    for c in ["record", "clean", "choose cleaned", "create Ma voix"] {
        assert!(calls.iter().any(|x| x == c), "{c} in {calls:?}");
    }
    assert!(calls.iter().any(|x| x.starts_with("play Reference")));
    assert!(calls.iter().any(|x| x.starts_with("speak_with v1")));
    assert!(
        !calls.iter().any(|x| x == "discard"),
        "a created voice keeps nothing to discard"
    );
    // Each click advance spoke the next prompt.
    assert!(
        e.host
            .said
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.contains("consentement"))
    );
}

#[tokio::test]
async fn clone_voice_by_model_answers_with_consent_on_screen() {
    let e = env();
    let out = e
        .call("workflow_start", json!({"name": "clone_voice", "args": {"url": "https://youtu.be/abcdefghijk", "start": "1:00"}}))
        .await;
    assert!(!out.is_error, "{}", out.summary);
    let v = out.structured.unwrap();
    assert_eq!(v["step"]["id"], "details", "the link chose the video mode");
    let v = e.answer(json!({"name": "Bob", "language": "en"})).await;
    assert_eq!(
        v["step"]["id"], "details",
        "ConfirmField waits for confirmation"
    );
    // Confirm the name, and pick OmniVoice explicitly.
    let v = e.answer(json!("oui")).await;
    assert_eq!(v["step"]["id"], "video");
    let _ = e
        .call("workflow_answer", json!({"values": {"model": "OmniVoice"}}))
        .await;
    let fields = &v["step"]["expects"]["fields"];
    assert_eq!(fields[0]["value"], "https://youtu.be/abcdefghijk");
    // The rules are in code: a 30 s range is refused with the reason.
    let v = e
        .answer(json!({"url": "https://youtu.be/abcdefghijk", "start": "1:00", "end": "1:30"}))
        .await;
    assert!(v["invalid"].as_str().unwrap().contains("Trop long"), "{v}");
    let v = e
        .answer(json!({"url": "https://youtu.be/abcdefghijk", "start": "1:00", "end": "1:12"}))
        .await;
    assert_eq!(v["step"]["id"], "review");
    let v = e.answer(json!("clean")).await;
    assert_eq!(v["step"]["id"], "version");
    let v = e.answer(json!("original")).await;
    assert_eq!(
        v["step"]["id"], "transcript",
        "OmniVoice needs the transcript of a video"
    );
    assert_eq!(
        v["step"]["expects"]["value"],
        "Bonjour, je teste ma voix pour Clone Studio."
    );
    let v = e.answer(json!("Hello, I am testing my voice.")).await;
    assert_eq!(v["step"]["id"], "consent");
    assert_eq!(v["step"]["user_only"], true);
    // Nothing but a click on the trusted card gives consent.
    let refused = e.answer(json!("confirm")).await;
    assert!(
        refused["invalid"]
            .as_str()
            .unwrap()
            .contains("Only the user")
    );
    let refused = e.answer(json!({"checked": true, "press": "confirm"})).await;
    assert!(refused.get("invalid").is_some());
    assert!(
        e.wf.spoken("oui, je confirme, j'ai son autorisation")
            .await
            .is_none(),
        "voice goes to the model, which cannot answer"
    );
    let fake = e
        .call(
            "ui_show",
            json!({"scene": {"id": "c", "type": "confirm", "props": {
        "title": "Consentement", "confirmLabel": "Créer la voix", "cancelLabel": "Annuler",
        "check": {"label": "C’est ma propre voix"}}}}),
        )
        .await;
    assert!(
        fake.is_error && fake.summary.contains("workflow"),
        "model scenes are refused during a workflow"
    );
    assert!(
        e.call(
            "ui_ask",
            json!({"scene": {"id": "x", "type": "button", "props": {"label": "OK"}}})
        )
        .await
        .is_error
    );
    e.stage.on_client(ClientMsg::Custom {
        id: "answer".into(),
        name: "press".into(),
        value: Some(json!("confirm")),
    });
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    assert!(e.host.created.lock().unwrap().is_empty());
    e.consent_click().await;
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["id"], "result");
    assert_eq!(s["step"]["result"]["voice_id"], "v1");
    let created = e.host.created.lock().unwrap().clone();
    assert_eq!(
        created[0].text,
        Some(VoiceText::Transcript(
            "Hello, I am testing my voice.".into()
        ))
    );
    let v = e.answer(json!("finish")).await;
    assert_eq!(v["done"], true);
    assert_eq!(v["result"]["created"], true);
    let calls = e.host.calls();
    assert!(
        calls.contains(&"import_video https://youtu.be/abcdefghijk 60 72".to_string()),
        "{calls:?}"
    );
}

#[tokio::test]
async fn voice_answers_are_matched_in_code() {
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Model)
        .await
        .unwrap();
    let out = e.wf.spoken("Lire le texte, s'il te plaît").await.unwrap();
    assert_eq!(out.view["step"]["id"], "details");
    assert!(out.say.unwrap().contains("bien ça"));
    // A spoken name updates ConfirmField and asks confirmation.
    let out = e.wf.spoken("Elle s'appelle Maman").await.unwrap();
    assert_eq!(out.view["step"]["id"], "details");
    assert!(out.say.unwrap().contains("Maman"));
    assert_eq!(out.view["step"]["expects"]["fields"][0]["value"], "Maman");
    assert_eq!(
        e.wf.spoken("oui").await.unwrap().view["step"]["id"],
        "record"
    );
    let out = e.wf.spoken("vas-y").await.unwrap();
    assert_eq!(out.view["recording"], true);
    settle().await;
    e.click("answer", EventName::Record, json!("stop")).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));
    assert_eq!(
        e.wf.spoken("retour").await.unwrap().view["step"]["id"],
        "record"
    );
    let out = e.wf.spoken("annule").await.unwrap();
    assert_eq!(out.view["cancelled"], true);
    assert!(e.host.calls().contains(&"discard".to_string()));
    assert!(!e.host.has_reference());
    assert!(e.stage.scene().is_none());
}

#[tokio::test]
async fn cancel_at_each_step_leaves_nothing() {
    // The answers that walk the file mode to the result, one per step.
    let script: Vec<(&str, EventName, Value)> = vec![
        ("answer", EventName::Select, json!("file")),
        ("act-change-model", EventName::Press, Value::Null),
        ("answer", EventName::Select, json!("zonos3-mini")),
        ("answer", EventName::Submit, json!({"text": "F"})),
        (
            "answer",
            EventName::Submit,
            json!({"path": abs("/tmp/message.m4a")}),
        ),
        ("use", EventName::Press, Value::Null),
        ("answer", EventName::Select, json!("clean")),
        ("answer", EventName::Select, json!("cleaned")),
    ];
    for k in 0..=script.len() {
        let e = env();
        e.wf.start("clone_voice", &Map::new(), Origin::Click)
            .await
            .unwrap();
        for (id, name, v) in &script[..k] {
            e.click(id, *name, v.clone()).await;
        }
        let at = e.step().await.unwrap();
        if at == "consent" {
            // The confirm carries its own Cancel.
            e.click("answer", EventName::Press, json!("cancel")).await;
        } else {
            e.click("cancel", EventName::Press, Value::Null).await;
        }
        assert!(!e.wf.active().await, "cancelled at {at}");
        assert!(!e.host.has_reference(), "nothing left at {at}");
        assert!(e.host.calls().contains(&"discard".to_string()), "{at}");
        assert!(e.stage.scene().is_none());
        assert!(e.host.created.lock().unwrap().is_empty());
        if k == script.len() {
            assert_eq!(at, "consent", "ZONOS3-Mini needs no transcript");
        }
    }
}

#[tokio::test]
async fn file_ranges_models_and_stale_answers() {
    let host = FakeHost::default();
    *host.models.lock().unwrap() = vec![
        ModelInfo::new(ModelId::Omnivoice, true),
        ModelInfo::new(ModelId::Zonos3Mini, false),
    ];
    let e = env_with(host, Duration::from_secs(600));
    let out =
        e.wf.start(
            "clone_voice",
            &Map::from_iter([("path".into(), json!("message.m4a"))]),
            Origin::Model,
        )
        .await
        .unwrap();
    let wf_id = out.view["workflow_id"].as_str().unwrap().to_string();
    let _ = e.answer(json!({"name": "F"})).await;
    let v = e.answer(json!("oui")).await;
    assert_eq!(
        v["step"]["id"], "file",
        "the only installed model is taken without asking"
    );
    assert_eq!(v["values"]["model"], "omnivoice");
    let v = e
        .call(
            "workflow_answer",
            json!({"values": {"model": "zonos3-mini"}}),
        )
        .await
        .structured
        .unwrap();
    assert!(
        v["invalid"].as_str().unwrap().contains("pas installé"),
        "{v}"
    );
    assert!(
        e.wf.spoken("zonos").await.is_none(),
        "a model not installed is never picked by voice"
    );
    let v = e.answer(json!({"path": "message.m4a"})).await;
    assert!(v["invalid"].as_str().unwrap().contains("chemin complet"));
    let v = e
        .answer(json!({"path": abs("/Users/me/message.m4a")}))
        .await;
    assert_eq!(v["step"]["id"], "range");
    assert_eq!(v["step"]["expects"]["duration_secs"], 42.0);
    let scene = e.stage.scene().unwrap();
    let range = scene.find("answer").unwrap();
    assert_eq!(
        range.props["source"], "file-1",
        "the range is bound to the probed file"
    );
    // Moving the range and hearing it are the host's, without the model.
    e.click(
        "answer",
        EventName::Range,
        json!({"start": 2.0, "end": 26.0}),
    )
    .await;
    e.click("answer", EventName::Play, json!("start")).await;
    assert!(
        e.host
            .calls()
            .iter()
            .any(|c| c.contains("FileRange") && c.contains("start: 2.0"))
    );
    e.click("use", EventName::Press, Value::Null).await;
    assert_eq!(e.step().await.as_deref(), Some("range"), "24 s is too long");
    e.click(
        "answer",
        EventName::Range,
        json!({"start": 2.0, "end": 12.0}),
    )
    .await;
    // A stale step id whose answer is no value: invalid, with the step
    // shown now; nothing changes.
    let out = e
        .call(
            "workflow_answer",
            json!({"workflow_id": wf_id, "step_id": "file", "answer": {"path": "/x"}}),
        )
        .await;
    assert!(!out.is_error, "{}", out.summary);
    let v = out.structured.unwrap();
    assert!(v["invalid"].as_str().unwrap().contains("moved on"), "{v}");
    assert_eq!(v["step"]["id"], "range");
    e.click("use", EventName::Press, Value::Null).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));
    assert!(e.host.calls().contains(&format!(
        "import_file {} 2 12",
        abs("/Users/me/message.m4a")
    )));
    // One workflow at a time: starting it again returns the running one.
    let out = e
        .call("workflow_start", json!({"name": "clone_voice"}))
        .await;
    assert!(!out.is_error, "{}", out.summary);
    let v = out.structured.unwrap();
    assert_eq!(v["workflow_id"], wf_id.as_str());
    assert_eq!(v["already_running"], true);
    assert_eq!(v["step"]["id"], "review");
}

// ---------------------------------------------------------------- slots

/// The user's own session (2026-11-21): the mode is shown, "John en
/// français" is said. The name and language are kept, the mode is still
/// asked, by a prompt that asks only for it; then the mode moves on.
#[tokio::test]
async fn name_and_language_said_while_the_mode_is_shown() {
    let e = env();
    let out = e
        .call("workflow_start", json!({"name": "clone_voice"}))
        .await
        .structured
        .unwrap();
    assert_eq!(out["step"]["id"], "mode");
    assert!(
        out["say_now"]
            .as_str()
            .unwrap()
            .starts_with("Comment voulez-vous"),
        "the turn says the step's own prompt"
    );
    let out = e.wf.spoken("John en français").await.unwrap();
    assert_eq!(out.view["step"]["id"], "mode", "the mode is still missing");
    let say = out.say.unwrap();
    assert!(
        say.contains("John") && say.contains("Comment voulez-vous enregistrer"),
        "{say}"
    );
    assert!(
        !say.contains("langue"),
        "it asks only what is missing: {say}"
    );
    assert_eq!(out.view["values"]["name"], "John");
    assert_eq!(out.view["values"]["language"], "fr");
    let known = e.stage.scene().unwrap().find("wf-known").unwrap().props["text"].clone();
    assert!(known.as_str().unwrap().contains("John"), "shown: {known}");
    let out = e.wf.spoken("en lisant le texte").await.unwrap();
    assert_eq!(
        out.view["step"]["id"], "record",
        "details are known and the default model is used without asking"
    );
    // Back from the take goes to what was skipped over.
    assert_eq!(
        e.wf.spoken("retour").await.unwrap().view["step"]["id"],
        "mode"
    );
}

#[tokio::test]
async fn everything_in_the_first_utterance() {
    let host = FakeHost::default();
    *host.models.lock().unwrap() = vec![
        ModelInfo::new(ModelId::Omnivoice, true),
        ModelInfo::new(ModelId::Zonos3Mini, false),
    ];
    let e = env_with(host, Duration::from_secs(600));
    let v = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"mode": "script", "name": "John", "language": "français"}}),
        )
        .await
        .structured
        .unwrap();
    assert_eq!(v["step"]["id"], "record", "{v}");
    assert!(v["say_now"].as_str().unwrap().contains("Enregistrer"));
    assert!(
        e.stage.scene().unwrap().find("script").unwrap().props["text"]
            .as_str()
            .unwrap()
            .starts_with("Samedi")
    );
}

#[tokio::test]
async fn values_in_each_order() {
    let groups = [
        json!({"mode": "free"}),
        json!({"name": "Ana", "language": "es"}),
        json!({"model": "zonos3-mini"}),
    ];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in orders {
        let e = env();
        e.wf.start("clone_voice", &Map::new(), Origin::Model)
            .await
            .unwrap();
        let mut last = Value::Null;
        for i in order {
            let out = e
                .call("workflow_answer", json!({"values": groups[i]}))
                .await;
            assert!(!out.is_error, "{order:?}: {}", out.summary);
            last = out.structured.unwrap();
            assert!(last.get("invalid").is_none(), "{order:?}: {last}");
            if last["step"]["id"] == "details" && last["values"]["name"].is_null() {
                // When name arrived on the ConfirmField step, confirm it.
                last = e.answer(json!("oui")).await;
            }
        }
        assert_eq!(last["step"]["id"], "record", "{order:?}");
        assert_eq!(
            last["values"],
            json!({"mode": "free", "name": "Ana", "language": "es", "model": "zonos3-mini", "missing": []}),
            "{order:?}"
        );
    }
}

#[tokio::test]
async fn stale_step_ids_are_tolerated_for_values() {
    let e = env();
    let start =
        e.wf.start("clone_voice", &Map::new(), Origin::Model)
            .await
            .unwrap();
    let wf = start.view["workflow_id"].clone();
    // Code took the mode; the model, slower, answers the mode step too.
    e.wf.spoken("parler librement").await.unwrap();
    let v = e
        .call(
            "workflow_answer",
            json!({"workflow_id": wf, "step_id": "mode", "answer": "video"}),
        )
        .await
        .structured
        .unwrap();
    assert!(v.get("invalid").is_none(), "{v}");
    assert_eq!(v["values"]["mode"], "video", "applied as the value it is");
    assert_eq!(v["step"]["id"], "details");
    // No step id at all: fills ConfirmField then confirms.
    let v = e
        .call(
            "workflow_answer",
            json!({"answer": {"name": "Zoé", "language": "fr"}}),
        )
        .await
        .structured
        .unwrap();
    assert_eq!(v["step"]["id"], "details");
    let v = e.answer(json!("oui")).await;
    assert_eq!(v["step"]["id"], "video");
    // A details answer once another step is shown: the name changes, the step stays.
    let v = e
        .call(
            "workflow_answer",
            json!({"step_id": "details", "answer": {"name": "Zoé B"}}),
        )
        .await
        .structured
        .unwrap();
    assert_eq!(v["step"]["id"], "video");
    assert_eq!(v["values"]["name"], "Zoé B");
}

#[tokio::test]
async fn an_invalid_value_changes_nothing() {
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Model)
        .await
        .unwrap();
    let v = e
        .call(
            "workflow_answer",
            json!({"values": {"mode": "script", "language": "klingon"}}),
        )
        .await
        .structured
        .unwrap();
    assert!(v["invalid"].as_str().unwrap().contains("klingon"), "{v}");
    assert_eq!(v["step"]["id"], "mode", "the step shown now comes back");
    assert_eq!(
        e.wf.status().await.unwrap()["values"]["mode"],
        Value::Null,
        "all or nothing"
    );
    let v = e
        .call("workflow_answer", json!({"values": {"colour": "blue"}}))
        .await
        .structured
        .unwrap();
    assert!(v["invalid"].as_str().unwrap().contains("colour"));
}

#[tokio::test]
async fn starting_twice_returns_the_running_workflow() {
    let e = env();
    let a = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"mode": "script"}}),
        )
        .await
        .structured
        .unwrap();
    let b = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"name": "Bob", "language": "en"}}),
        )
        .await
        .structured
        .unwrap();
    assert_eq!(a["workflow_id"], b["workflow_id"]);
    assert_eq!(b["already_running"], true);
    assert_eq!(
        b["step"]["id"], "details",
        "the values pre-filled ConfirmField"
    );
    assert_eq!(b["step"]["expects"]["fields"][0]["value"], "Bob");
    assert!(
        !e.host.calls().contains(&"discard".to_string()),
        "nothing restarted"
    );
}

#[tokio::test]
async fn a_prompt_said_while_busy_comes_later_or_not_at_all() {
    use std::sync::atomic::Ordering;
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Click)
        .await
        .unwrap();
    settle().await;
    e.host.said.lock().unwrap().clear();
    e.host.busy.store(true, Ordering::SeqCst);
    e.click("answer", EventName::Select, json!("script")).await;
    assert!(e.host.said.lock().unwrap().is_empty());
    assert!(e.wf.has_deferred());
    e.host.busy.store(false, Ordering::SeqCst);
    e.wf.say_deferred().await;
    let said = e.host.said.lock().unwrap().clone();
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("bien ça"), "{said:?}");
    // Deferred again, then the step changes: the stale prompt is dropped.
    e.host.said.lock().unwrap().clear();
    e.host.busy.store(true, Ordering::SeqCst);
    e.click("act-change-model", EventName::Press, Value::Null)
        .await;
    assert!(e.wf.has_deferred());
    e.wf.spoken("OmniVoice").await.unwrap();
    e.host.busy.store(false, Ordering::SeqCst);
    e.wf.say_deferred().await;
    assert!(
        e.host.said.lock().unwrap().is_empty(),
        "the model step's prompt is stale"
    );
    assert!(!e.wf.has_deferred());
}

#[tokio::test]
async fn consent_is_given_by_a_click_only_whatever_the_values() {
    let e = env();
    // Values cannot reach the consent: an unknown key is ignored at start
    // and refused later.
    e.wf.start(
        "clone_voice",
        &Map::from_iter([
            ("mode".into(), json!("script")),
            ("name".into(), json!("C")),
            ("language".into(), json!("fr")),
            ("model".into(), json!("zonos3-mini")),
            ("consent".into(), json!(true)),
        ]),
        Origin::Model,
    )
    .await
    .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("record"));
    e.click("answer", EventName::Record, json!("start")).await;
    e.click("answer", EventName::Record, json!("stop")).await;
    e.answer(json!("continue")).await;
    e.answer(json!("cleaned")).await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    for args in [
        json!({"values": {"consent": true}}),
        json!({"values": {"name": "D"}}),
        json!({"answer": "confirm"}),
        json!({"step_id": "consent", "answer": true}),
    ] {
        let v = e
            .call("workflow_answer", args.clone())
            .await
            .structured
            .unwrap();
        assert!(v.get("invalid").is_some(), "{args}: {v}");
    }
    let v = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"consent": true}}),
        )
        .await
        .structured
        .unwrap();
    assert!(v.get("invalid").is_some(), "{v}");
    for said in [
        "oui",
        "John en français",
        "je confirme",
        "elle s'appelle Bob",
    ] {
        assert!(e.wf.spoken(said).await.is_none(), "{said}");
    }
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    assert!(e.host.created.lock().unwrap().is_empty());
    e.consent_click().await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
}

/// The result step of a new voice, reached by clicks (consent included).
async fn at_result(e: &Env) {
    e.wf.start(
        "clone_voice",
        &Map::from_iter([
            ("mode".into(), json!("script")),
            ("name".into(), json!("test")),
            ("language".into(), json!("fr")),
            ("model".into(), json!("zonos3-mini")),
        ]),
        Origin::Model,
    )
    .await
    .unwrap();
    e.click("answer", EventName::Record, json!("start")).await;
    e.click("answer", EventName::Record, json!("stop")).await;
    e.answer(json!("continue")).await;
    e.consent_click().await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    settle().await;
}

fn said(e: &Env) -> Vec<String> {
    e.host.said.lock().unwrap().clone()
}

fn listens(e: &Env) -> usize {
    e.host
        .calls()
        .iter()
        .filter(|c| c.starts_with("speak_with v1"))
        .count()
}

/// was said again after each click on Listen, and its speech cut the sample
/// after a second. The prompt is said once, when the step is shown; listening
/// (by click or by voice) plays the sample and says nothing more.
#[tokio::test]
async fn the_result_prompt_is_said_once_and_listening_plays_the_sample() {
    let e = env();
    at_result(&e).await;
    // The automatic end-of-clone test sentence already played once.
    assert_eq!(listens(&e), 1);
    let prompts = |e: &Env| said(e).iter().filter(|s| s.contains("est prête")).count();
    assert_eq!(prompts(&e), 1, "{:?}", said(&e));
    e.host.said.lock().unwrap().clear();
    // Clicks on Listen: the sample each time, never the prompt again.
    for n in 1..=3 {
        e.click("answer", EventName::Select, json!("listen")).await;
        assert_eq!(listens(&e), 1 + n);
    }
    // By voice: the same path as the click, matched in code.
    for (n, words) in ["Écouter.", "écoute-la", "Fais-moi écouter", "Oui."]
        .iter()
        .enumerate()
    {
        assert!(e.wf.expects_spoken(words).await, "{words}");
        let out = e.wf.spoken(words).await.expect(words);
        assert_eq!(out.say, None, "{words}: nothing said over the sample");
        assert_eq!(listens(&e), 5 + n, "{words}");
        assert_eq!(e.step().await.as_deref(), Some("result"));
    }
    settle().await;
    assert!(said(&e).is_empty(), "{:?}", said(&e));
    // Free words are not an expected answer (the owner gate stays strict).
    assert!(!e.wf.expects_spoken("raconte-moi une histoire").await);
    // A cancel is the way out: lenient, like Back.
    assert!(e.wf.expects_spoken("annule").await);
    assert!(e.wf.expects_spoken("Annulez.").await);
    // "Continuer" ends it.
    assert!(e.wf.expects_spoken("Continuer.").await);
    let out = e.wf.spoken("Continuer.").await.unwrap();
    assert_eq!(out.view["done"], true, "{}", out.view);
}

/// A prompt never cuts a clip the user asked for: it waits for its end, and
/// is dropped if the step changed meanwhile.
#[tokio::test]
async fn a_prompt_waits_for_the_clip_playing_and_is_dropped_if_stale() {
    use std::sync::atomic::Ordering;
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Click)
        .await
        .unwrap();
    settle().await;
    e.host.said.lock().unwrap().clear();
    e.host.clip.store(true, Ordering::SeqCst);
    e.click("answer", EventName::Select, json!("script")).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(said(&e).is_empty(), "said over the clip: {:?}", said(&e));
    e.host.clip.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(said(&e).len(), 1, "{:?}", said(&e));
    assert!(said(&e)[0].contains("bien ça"), "{:?}", said(&e));
    // Waiting for a clip, then the step moves on: the first prompt is
    // dropped, only the new step's is said.
    e.host.said.lock().unwrap().clear();
    e.host.clip.store(true, Ordering::SeqCst);
    e.click("act-change-model", EventName::Press, Value::Null)
        .await;
    e.click("answer", EventName::Select, json!("omnivoice"))
        .await;
    e.host.clip.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let s = said(&e);
    assert_eq!(s.len(), 1, "{s:?}");
    assert!(
        !s[0].contains("Quel modèle"),
        "the model step's prompt is stale: {s:?}"
    );
}

/// A value understood from speech is written into the field on screen at
/// once, as a patch of the step shown (not a new scene).
#[tokio::test]
async fn a_spoken_value_patches_the_field_shown() {
    let e = env();
    e.wf.start(
        "clone_voice",
        &Map::from_iter([("mode".into(), json!("script"))]),
        Origin::Model,
    )
    .await
    .unwrap();
    let (_, mut rx, _guard) = e.stage.connect();
    let out = e.wf.spoken("John").await.unwrap();
    assert_eq!(
        out.view["step"]["id"], "details",
        "the language is still to confirm"
    );
    let msgs: Vec<Value> = std::iter::from_fn(|| rx.try_recv().ok())
        .map(|m| serde_json::from_str(&m).unwrap())
        .collect();
    assert!(
        msgs.iter().all(|m| m["type"] != "scene"),
        "no new scene: {msgs:?}"
    );
    let patch = msgs.iter().find(|m| m["type"] == "patch").expect("a patch");
    let fields = patch["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "answer")
        .unwrap()["props"]["fields"]
        .clone();
    assert_eq!(fields[0]["value"], "John", "{patch}");
    // Confirming the name advances straight to recording with the default model.
    let out = e.wf.spoken("oui").await.unwrap();
    assert_eq!(out.view["step"]["id"], "record");
    assert_eq!(out.view["values"]["name"], "John");
    assert_eq!(out.view["values"]["language"], "fr");
}

// ---------------------------------------------------------------- file browser

struct Tree {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
}

/// Home/Downloads with a few files and folders, a hidden file, a text
/// file, a link to a folder outside, an unreadable folder.
fn files_tree() -> Tree {
    let dir = tempfile::tempdir().unwrap();
    // The plain form on Windows (canonicalize answers `\\?\C:\…`), as the
    // browser shows and remembers folders.
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let root = std::path::PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
    let dl = root.join("Home/Downloads");
    for d in [
        "Home/Music",
        "Home/Desktop",
        "Home/Downloads/Interviews",
        "Home/Downloads/Verrou",
        "Outside",
    ] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    for f in [
        "Home/Downloads/annonce.m4a",
        "Home/Downloads/notes.txt",
        "Home/Downloads/.cache.m4a",
        "Home/Downloads/Interviews/interview marie.m4a",
        "Home/Downloads/Interviews/interview paul.mp3",
        "Outside/secret.wav",
    ] {
        std::fs::write(root.join(f), b"x").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("Outside"), dl.join("Ailleurs")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dl.join("Verrou"), std::fs::Permissions::from_mode(0o000))
            .unwrap();
    }
    // Windows: a junction (what a user can make without Developer Mode,
    // and what Explorer shows as a linked folder), and a folder whose
    // listing is denied to everyone (removable afterwards: deleting an
    // empty folder needs no listing right).
    #[cfg(windows)]
    {
        // cmd's mklink takes neither `\\?\` nor forward slashes.
        let plain = |p: std::path::PathBuf| {
            std::path::PathBuf::from(
                p.to_string_lossy()
                    .trim_start_matches(r"\\?\")
                    .replace('/', "\\"),
            )
        };
        let run = |args: &[&std::ffi::OsStr]| {
            let s = std::process::Command::new(args[0])
                .args(&args[1..])
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(s.success(), "{args:?}");
        };
        let (link, target) = (plain(dl.join("Ailleurs")), plain(root.join("Outside")));
        run(&[
            "cmd".as_ref(),
            "/c".as_ref(),
            "mklink".as_ref(),
            "/J".as_ref(),
            link.as_os_str(),
            target.as_os_str(),
        ]);
        let locked = plain(dl.join("Verrou"));
        run(&[
            "icacls".as_ref(),
            locked.as_os_str(),
            "/deny".as_ref(),
            "*S-1-1-0:(RD)".as_ref(),
        ]);
    }
    Tree { _dir: dir, root }
}

fn browsing(tree: &Tree) -> FakeHost {
    let host = FakeHost::default();
    *host.browse_root.lock().unwrap() = Some(tree.root.clone());
    host
}

fn files_node(e: &Env) -> Node {
    e.stage.scene().unwrap().find("files").unwrap().clone()
}

fn entry_names(n: &Node) -> Vec<String> {
    n.props["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap().to_string())
        .collect()
}

fn entry_id(n: &Node, name: &str) -> String {
    n.props["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == name)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn at_file_step(tree: &Tree) -> Env {
    let e = env_with(browsing(tree), Duration::from_secs(600));
    e.wf.start(
        "clone_voice",
        &Map::from_iter([
            ("mode".into(), json!("file")),
            ("name".into(), json!("F")),
            ("language".into(), json!("fr")),
            ("model".into(), json!("omnivoice")),
        ]),
        Origin::Model,
    )
    .await
    .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("file"));
    settle().await;
    e
}

#[tokio::test]
async fn the_file_browser_lists_what_can_be_read() {
    let tree = files_tree();
    let e = at_file_step(&tree).await;
    let n = files_node(&e);
    assert!(n.trusted);
    let crumbs: Vec<&str> = n.props["crumbs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        crumbs,
        ["Dossier personnel", "Téléchargements"],
        "it starts in Downloads"
    );
    assert_eq!(
        entry_names(&n),
        ["Ailleurs", "Interviews", "Verrou", "annonce.m4a"],
        "folders first; no hidden file; the text file left out"
    );
    assert_eq!(n.props["hidden"], 1);
    let ailleurs = &n.props["entries"][0];
    assert_eq!(ailleurs["kind"], "dir", "a link shows as what it points to");
    assert_eq!(ailleurs["link"], true);
    assert_eq!(
        n.props["entries"][3]["duration"], 42.0,
        "probed in the background"
    );
    let places: Vec<&str> = n.props["places"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["kind"].as_str().unwrap())
        .collect();
    assert_eq!(places, ["home", "desktop", "downloads", "music"]);
    // Everything: the text file greyed, not openable.
    e.click(
        "files",
        EventName::Press,
        json!({"action": "filter", "all": true}),
    )
    .await;
    let n = files_node(&e);
    assert!(entry_names(&n).contains(&"notes.txt".to_string()));
    let notes = entry_id(&n, "notes.txt");
    e.click(
        "files",
        EventName::Press,
        json!({"action": "open", "entry": notes}),
    )
    .await;
    assert_eq!(e.step().await.as_deref(), Some("file"));
    // By date, then the unreadable folder says why.
    e.click(
        "files",
        EventName::Press,
        json!({"action": "sort", "by": "date"}),
    )
    .await;
    let n = files_node(&e);
    assert_eq!(n.props["sort"], "date");
    let locked = entry_id(&n, "Verrou");
    e.click(
        "files",
        EventName::Press,
        json!({"action": "open", "entry": locked}),
    )
    .await;
    let n = files_node(&e);
    assert!(
        n.props["error"].as_str().unwrap().contains("accès"),
        "{:?}",
        n.props
    );
    assert!(n.props["entries"].as_array().unwrap().is_empty());
    e.click("files", EventName::Press, json!({"action": "up"}))
        .await;
    assert!(entry_names(&files_node(&e)).contains(&"Interviews".to_string()));
}

#[tokio::test]
async fn the_file_browser_takes_only_its_own_ids() {
    let tree = files_tree();
    let e = at_file_step(&tree).await;
    let before = files_node(&e);
    let interviews = entry_id(&before, "Interviews");
    for forged in [
        json!({"action": "open", "entry": "e999-0"}),
        json!({"action": "open", "entry": "../../Outside"}),
        json!({"action": "open", "entry": tree.root.join("Outside").to_string_lossy()}),
        json!({"action": "open", "path": "/etc"}),
        json!({"action": "place", "place": "p-root"}),
        json!({"action": "crumb", "crumb": "c0-0"}),
    ] {
        e.click("files", EventName::Press, forged.clone()).await;
        assert_eq!(files_node(&e).props, before.props, "{forged}");
    }
    e.click(
        "files",
        EventName::Press,
        json!({"action": "open", "entry": interviews.clone()}),
    )
    .await;
    let inside = files_node(&e);
    assert_eq!(
        entry_names(&inside),
        ["interview marie.m4a", "interview paul.mp3"]
    );
    // The old listing's id is stale now (even if the page still had it).
    e.stage.on_client(ClientMsg::Event {
        rev: e.stage.rev(),
        id: "files".into(),
        name: EventName::Press,
        value: Some(json!({"action": "open", "entry": interviews})),
    });
    settle().await;
    assert_eq!(files_node(&e).props, inside.props);
    // A link is followed to its target, which the crumbs then show.
    e.click("files", EventName::Press, json!({"action": "up"}))
        .await;
    let ailleurs = entry_id(&files_node(&e), "Ailleurs");
    e.click(
        "files",
        EventName::Press,
        json!({"action": "open", "entry": ailleurs}),
    )
    .await;
    let n = files_node(&e);
    assert_eq!(entry_names(&n), ["secret.wav"]);
    let last = n.props["crumbs"].as_array().unwrap().last().unwrap()["label"].clone();
    assert_eq!(last, "Outside");
    // A model cannot show a file browser of its own.
    e.wf.cancel(None).await.unwrap();
    let out = e
        .call(
            "ui_show",
            json!({"scene": {"id": "f", "type": "files", "props": {"crumbs": [], "entries": [{"id": "x", "name": "/etc/passwd", "kind": "file"}]}}}),
        )
        .await;
    assert!(
        out.is_error && out.summary.contains("app itself"),
        "{}",
        out.summary
    );
}

#[tokio::test]
async fn the_file_browser_by_voice() {
    let tree = files_tree();
    let e = at_file_step(&tree).await;
    let out = e.wf.spoken("ouvre le dossier interviews").await.unwrap();
    assert_eq!(out.say.as_deref(), Some("Interviews."));
    let out = e.wf.spoken("interview").await.unwrap();
    assert!(
        out.say.unwrap().starts_with("J'en vois 2"),
        "ambiguous: asked"
    );
    let n = files_node(&e);
    assert!(
        n.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["highlight"] == true)
    );
    let out = e.wf.spoken("le deuxième").await.unwrap();
    assert_eq!(out.view["step"]["id"], "range", "picked among the two");
    assert!(
        e.host
            .calls()
            .iter()
            .any(|c| c.starts_with("probe ") && c.ends_with("interview paul.mp3"))
    );
    assert_eq!(
        e.host.remembered.lock().unwrap().clone(),
        Some(tree.root.join("Home/Downloads/Interviews")),
        "the next browser starts there"
    );
    // The names never reach the model's context.
    let e = at_file_step(&tree).await;
    let ctx = e.wf.context(cs_lang::Lang::French).await.unwrap();
    assert!(
        !ctx.contains("annonce") && !ctx.contains("Interviews"),
        "{ctx}"
    );
    assert!(e.wf.spoken("remonte").await.is_some());
    assert!(e.wf.spoken("ouvre Téléchargements").await.is_some());
    assert!(
        e.wf.spoken("ouvre le dossier Photos de vacances")
            .await
            .is_none(),
        "not on screen: the model's"
    );
}

#[tokio::test]
async fn an_abandoned_workflow_is_cancelled() {
    let e = env_with(FakeHost::default(), Duration::from_millis(150));
    e.wf.start("clone_voice", &Map::new(), Origin::Model)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(5500)).await;
    assert!(!e.wf.active().await);
    assert!(e.host.calls().contains(&"discard".to_string()));
}

// ---------------------------------------------------------------- ui_ask

fn ask_scene() -> Value {
    json!({"id": "root", "type": "stack", "children": [
        {"id": "pick", "type": "choice", "props": {"question": "Laquelle ?", "options": [
            {"id": "a", "label": "Alice"}, {"id": "b", "label": "Bob"}]}}]})
}

#[tokio::test]
async fn ui_ask_resolves_on_a_click_or_speech_and_one_at_a_time() {
    let e = env();
    let tools = e.tools.clone();
    let task = tokio::spawn(async move {
        tools
            .run("ui_ask", json!({"scene": ask_scene()}).as_object().cloned())
            .await
            .unwrap()
    });
    settle().await;
    let second = e.call("ui_ask", json!({"scene": ask_scene()})).await;
    assert!(second.is_error && second.summary.contains("busy"));
    e.click("pick", EventName::Select, json!("b")).await;
    let out = task.await.unwrap();
    let v = out.structured.unwrap();
    assert_eq!(v["answer"], "event");
    assert_eq!(
        v["event"],
        json!({"id": "pick", "name": "select", "value": "b"})
    );

    let tools = e.tools.clone();
    let task = tokio::spawn(async move {
        tools
            .run("ui_ask", json!({"scene": ask_scene()}).as_object().cloned())
            .await
            .unwrap()
    });
    settle().await;
    assert!(e.stage.awaits_voice());
    assert!(e.stage.deliver_spoken("plutôt Bob"));
    let v = task.await.unwrap().structured.unwrap();
    assert_eq!(v, json!({"answer": "spoken", "spoken": "plutôt Bob"}));
}

#[tokio::test(start_paused = true)]
async fn ui_ask_times_out_and_frees_the_slot_when_cancelled() {
    let e = env();
    let v = e
        .call("ui_ask", json!({"scene": ask_scene(), "timeout_secs": 5}))
        .await
        .structured
        .unwrap();
    assert_eq!(v["answer"], "timeout");
    // A turn cancelled mid-ask drops the call: the next ask is free.
    let run = e
        .tools
        .run("ui_ask", json!({"scene": ask_scene()}).as_object().cloned());
    assert!(
        tokio::time::timeout(Duration::from_secs(1), run)
            .await
            .is_err()
    );
    assert!(!e.stage.awaits_voice());
    let again = e.tools.run(
        "ui_ask",
        json!({"scene": ask_scene(), "timeout_secs": 5})
            .as_object()
            .cloned(),
    );
    assert_eq!(
        again.await.unwrap().structured.unwrap()["answer"],
        "timeout"
    );
    let bad = e
        .call(
            "ui_ask",
            json!({"scene": ask_scene(), "timeout_secs": 4000}),
        )
        .await;
    assert!(bad.is_error);
}

#[tokio::test]
async fn ui_tools_report_scene_errors() {
    let e = env();
    let out = e.call("ui_show", json!({"scene": {"id": "x", "type": "button", "props": {"label": "Go", "colour": "red"}}})).await;
    assert!(
        out.is_error && out.summary.contains("unknown prop \"colour\""),
        "{}",
        out.summary
    );
    let out = e
        .call("ui_show", json!({"scene": ask_scene(), "title": "Choix"}))
        .await;
    assert!(!out.is_error);
    let out = e
        .call(
            "ui_patch",
            json!({"ops": [{"op": "set", "id": "pick", "props": {"question": "Qui ?"}}]}),
        )
        .await;
    assert!(!out.is_error);
    assert_eq!(
        e.stage.scene().unwrap().find("pick").unwrap().props["question"],
        "Qui ?"
    );
    let out = e
        .call("ui_custom", json!({"html": "<p>hi</p>", "height": 200}))
        .await;
    assert!(!out.is_error);
    assert_eq!(e.stage.scene().unwrap().kind, "custom");
    assert!(!e.call("ui_clear", json!({})).await.is_error);
    assert!(e.stage.scene().is_none());
}

#[tokio::test]
async fn outside_agents_get_no_stage_or_workflow_tool() {
    let dir = tempfile::tempdir().unwrap();
    let notify: cs_server::Notify = Arc::new(|_| {});
    let queue = Arc::new(cs_server::CloneQueue::new(dir.path().join("q"), notify));
    let external = Tools::new(
        Arc::new(cs_server::workflows::fake::NullStudio),
        None,
        cs_server::AgentCloneQueue::new(queue),
    );
    let names: Vec<String> = external.specs().into_iter().map(|s| s.name).collect();
    for n in cs_server::UI_TOOLS
        .iter()
        .chain(cs_server::WORKFLOW_TOOLS.iter())
        .chain([&cs_server::WINDOW_TOOL])
    {
        assert!(!names.iter().any(|x| x == n), "{n} offered");
        assert!(external.run(n, None).await.is_err(), "{n} dispatched");
    }
    let e = env();
    let names: Vec<String> = e.tools.specs().into_iter().map(|s| s.name).collect();
    assert!(names.iter().any(|n| n == "workflow_answer") && names.iter().any(|n| n == "ui_ask"));
}

// ---------------------------------------------------------------- approvals

#[tokio::test]
async fn only_a_click_on_the_trusted_card_approves() {
    use cs_server::stage::{ApprovalHost, Decision};
    #[derive(Default)]
    struct Answers(std::sync::Mutex<Vec<bool>>);
    #[async_trait::async_trait]
    impl ApprovalHost for Answers {
        async fn answer(&self, _: &Approval, d: Decision) -> cs_server::ApiResult<()> {
            self.0
                .lock()
                .unwrap()
                .push(matches!(d, Decision::Approve(Some(_))));
            Ok(())
        }
        async fn listen(&self, _: &Approval) -> cs_server::ApiResult<()> {
            Ok(())
        }
    }
    let e = env();
    let answers = Arc::new(Answers::default());
    e.stage.set_approval_host(answers.clone());
    e.stage.set_approvals(vec![Approval::Clone {
        request_id: "r1".into(),
        name: "Maman".into(),
        language: "fr".into(),
        model: "OmniVoice".into(),
        duration_secs: 8.0,
        by_assistant: false,
    }]);
    // The model draws a look-alike, with the same check label, and asks.
    let tools = e.tools.clone();
    let task = tokio::spawn(async move {
        tools
            .run(
                "ui_ask",
                json!({"scene": {"id": "card-1-confirm", "type": "confirm", "props": {
                    "title": "Un agent demande de cloner une voix : « Maman »",
                    "confirmLabel": "Approuver et cloner", "cancelLabel": "Refuser",
                    "check": {"label": "C’est ma propre voix, ou la personne qui parle dans cet enregistrement m’a donné l’autorisation de cloner sa voix."}}}})
                .as_object()
                .cloned(),
            )
            .await
            .unwrap()
    });
    settle().await;
    e.click("card-1-confirm", EventName::Change, json!(true))
        .await;
    e.click("card-1-confirm", EventName::Press, json!("confirm"))
        .await;
    let v = task.await.unwrap().structured.unwrap();
    assert_eq!(v["answer"], "event", "it answered the model's own ask");
    e.stage.deliver_spoken("j'approuve");
    e.stage.on_client(ClientMsg::Custom {
        id: "host-card-1-confirm".into(),
        name: "press".into(),
        value: Some(json!("confirm")),
    });
    for t in cs_server::TOOL_NAMES {
        // No tool takes a card id; a few with plausible arguments.
        let _ = e
            .tools
            .run(
                t,
                json!({"request_id": "r1", "consent": true})
                    .as_object()
                    .cloned(),
            )
            .await;
    }
    settle().await;
    assert!(answers.0.lock().unwrap().is_empty(), "nothing approved");
    e.click("host-card-1-confirm", EventName::Change, json!(true))
        .await;
    e.click("host-card-1-confirm", EventName::Press, json!("confirm"))
        .await;
    assert_eq!(*answers.0.lock().unwrap(), vec![true]);
}

// ---------------------------------------------------------------- WebSocket

async fn server() -> (Arc<Stage>, cs_server::stage::StageServer) {
    server_framed(Framing::none()).await
}

async fn server_framed(framing: Framing) -> (Arc<Stage>, cs_server::stage::StageServer) {
    let stage = Stage::new("fr");
    let s = cs_server::stage::start(
        stage.clone(),
        0,
        TokenCell::new(TOKEN),
        StaticFiles::Placeholder,
        framing,
    )
    .await
    .unwrap();
    (stage, s)
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn open(
    port: u16,
    origin: Option<String>,
    host: Option<String>,
) -> Result<Ws, tungstenite::Error> {
    let mut req = format!("ws://127.0.0.1:{port}/stage/ws")
        .into_client_request()
        .unwrap();
    if let Some(o) = origin {
        req.headers_mut().insert("origin", o.parse().unwrap());
    }
    if let Some(h) = host {
        req.headers_mut().insert("host", h.parse().unwrap());
    }
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
}

fn own(port: u16) -> Option<String> {
    Some(format!("http://127.0.0.1:{port}"))
}

async fn hello(ws: &mut Ws, token: &str) {
    ws.send(Message::Text(json!({"type": "hello", "protocol": 1, "token": token, "viewport": {"w": 900, "h": 700}, "locale": "fr"}).to_string().into()))
        .await
        .unwrap();
}

async fn next_json(ws: &mut Ws) -> Value {
    loop {
        match tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
        {
            Message::Text(t) => return serde_json::from_str(&t).unwrap(),
            Message::Ping(_) | Message::Pong(_) => continue,
            other => panic!("{other:?}"),
        }
    }
}

async fn close_code(ws: &mut Ws) -> Option<u16> {
    loop {
        match tokio::time::timeout(Duration::from_secs(8), ws.next())
            .await
            .ok()?
        {
            Some(Ok(Message::Close(Some(f)))) => return Some(f.code.into()),
            Some(Ok(Message::Close(None))) | None | Some(Err(_)) => return None,
            Some(Ok(_)) => continue,
        }
    }
}

#[tokio::test]
async fn websocket_hello_mirroring_and_resync() {
    let (stage, s) = server().await;
    let port = s.addr().port();
    let mut a = open(port, own(port), None).await.unwrap();
    hello(&mut a, TOKEN).await;
    let w = next_json(&mut a).await;
    assert_eq!(w["type"], "welcome");
    assert_eq!(w["protocol"], 1);
    assert_eq!(w["locale"], "fr");
    assert_eq!(next_json(&mut a).await["type"], "scene");
    assert_eq!(next_json(&mut a).await["type"], "cards");
    assert_eq!(next_json(&mut a).await["type"], "pending");
    assert_eq!(next_json(&mut a).await["type"], "presence");
    assert_eq!(
        next_json(&mut a).await,
        json!({"type": "models", "stt": null, "tts": null})
    );
    assert_eq!(
        next_json(&mut a).await,
        json!({"type": "brain", "brain": null})
    );
    let mut b = open(
        port,
        Some(format!("http://localhost:{port}")),
        Some(format!("localhost:{port}")),
    )
    .await
    .unwrap();
    hello(&mut b, TOKEN).await;
    for _ in 0..7 {
        next_json(&mut b).await;
    }
    assert_eq!(stage.pages(), 2);
    stage
        .show(&ask_scene(), Some("Choix"), Allow::Blocks)
        .unwrap();
    for ws in [&mut a, &mut b] {
        let m = next_json(ws).await;
        assert_eq!(
            (m["type"].as_str(), m["rev"].as_u64()),
            (Some("scene"), Some(1))
        );
    }
    // A page's event reaches the session; a resync answers that page only.
    a.send(Message::Text(json!({"type": "resync"}).to_string().into()))
        .await
        .unwrap();
    let m = next_json(&mut a).await;
    assert_eq!(
        (m["type"].as_str(), m["rev"].as_u64()),
        (Some("scene"), Some(1))
    );
    // Oversize messages close the socket.
    a.send(Message::Text("x".repeat(70 * 1024).into()))
        .await
        .unwrap();
    assert!(close_code(&mut a).await.is_none_or(|c| c != 1000));
    drop(b);
    settle().await;
    s.stop().await;
}

#[tokio::test]
async fn websocket_refusals() {
    let (_stage, s) = server().await;
    let port = s.addr().port();
    // No Origin, another site's Origin, a rebinding Host: no upgrade.
    assert!(open(port, None, None).await.is_err());
    assert!(
        open(port, Some("https://evil.example".into()), None)
            .await
            .is_err()
    );
    assert!(
        open(port, own(port), Some(format!("evil.example:{port}")))
            .await
            .is_err()
    );
    // Wrong token, then not a hello.
    let mut ws = open(port, own(port), None).await.unwrap();
    hello(&mut ws, "nope").await;
    assert_eq!(close_code(&mut ws).await, Some(4401));
    let mut ws = open(port, own(port), None).await.unwrap();
    ws.send(Message::Text(json!({"type": "resync"}).to_string().into()))
        .await
        .unwrap();
    assert_eq!(close_code(&mut ws).await, Some(4400));
    let mut ws = open(port, own(port), None).await.unwrap();
    ws.send(Message::Text(
        json!({"type": "hello", "protocol": 2, "token": TOKEN})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    assert_eq!(close_code(&mut ws).await, Some(4400));
    // Too late.
    let mut ws = open(port, own(port), None).await.unwrap();
    assert_eq!(close_code(&mut ws).await, Some(4408));
    s.stop().await;
}

#[tokio::test]
async fn static_page_checks() {
    let (_stage, s) = server().await;
    let port = s.addr().port();
    let c = reqwest::Client::new();
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["cache-control"], "no-store");
    assert_eq!(r.headers()["x-frame-options"], "DENY");
    assert_eq!(
        r.headers()["content-security-policy"],
        "frame-ancestors 'none'"
    );
    assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    assert_eq!(r.headers()["referrer-policy"], "no-referrer");
    assert!(r.text().await.unwrap().contains("not built"));
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/app.js"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/"))
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/"))
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    s.stop().await;
}

/// Inside the app: the app's own origins may frame the page, no other;
/// the page's socket still needs the stage's own Origin and the token.
#[tokio::test]
async fn framing_by_the_app_only() {
    let framing = Framing::only(["tauri://localhost", "http://tauri.localhost"]).unwrap();
    let (stage, s) = server_framed(framing).await;
    let port = s.addr().port();
    let c = reqwest::Client::new();
    for path in ["/stage/", "/stage/app.js", "/nothing"] {
        let r = c
            .get(format!("http://127.0.0.1:{port}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(
            r.headers()["content-security-policy"],
            "frame-ancestors tauri://localhost http://tauri.localhost",
            "{path}"
        );
        // An X-Frame-Options: DENY would contradict the allow-list.
        assert!(r.headers().get("x-frame-options").is_none(), "{path}");
        assert_eq!(r.headers()["x-content-type-options"], "nosniff");
    }
    // A request from the app's page itself (a fetch, not a navigation) is
    // not the stage's origin: refused, as before.
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/"))
        .header("origin", "tauri://localhost")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    // The socket: the app's origin is refused, the framed page's own is not.
    assert!(
        open(port, Some("tauri://localhost".into()), None)
            .await
            .is_err()
    );
    let mut ws = open(port, own(port), None).await.unwrap();
    ws.send(Message::Text(json!({"type": "hello", "protocol": 1, "token": TOKEN, "viewport": {"w": 900, "h": 700}, "locale": "fr", "embedded": true}).to_string().into()))
        .await
        .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "welcome");
    // The page inside the app is not a browser window.
    assert_eq!((stage.pages(), stage.browser_pages()), (1, 0));
    let mut ws2 = open(port, own(port), None).await.unwrap();
    hello(&mut ws2, TOKEN).await;
    assert_eq!(next_json(&mut ws2).await["type"], "welcome");
    assert_eq!((stage.pages(), stage.browser_pages()), (2, 1));
    drop(ws);
    for _ in 0..50 {
        if stage.pages() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!((stage.pages(), stage.browser_pages()), (1, 1));
    s.stop().await;
}

// ---------------------------------------------------------------- ready-made voices

fn option_ids(e: &Env) -> Vec<String> {
    e.stage.scene().unwrap().find("answer").unwrap().props["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect()
}

/// What a spoken answer leads to. One that puts a step at work (a sample
/// prepared, then played) comes back as "started" when the work outlasts
/// the wait, nothing said over it: the step it reaches is read then
/// (`status` waits for the work).
async fn answered(e: &Env, text: &str) -> Value {
    let out = e.wf.spoken(text).await.unwrap();
    if out.view["working"] != true {
        return out.view;
    }
    assert_eq!(out.say, None, "a line said over the sample would cut it");
    e.wf.status().await.unwrap()
}

#[tokio::test]
async fn ready_made_voice_by_voice() {
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Voice)
        .await
        .unwrap();
    // Everything at once: the mode, a description, the name.
    let out =
        e.wf.spoken("une voix de femme toute prête, appelle-la Clara")
            .await
            .unwrap();
    assert_eq!(out.view["step"]["id"], "gallery", "{}", out.view);
    assert_eq!(
        option_ids(&e),
        [
            "woman-young",
            "woman-middle",
            "woman-elderly",
            "woman-high",
            "all"
        ],
        "the women first, and a way back to every voice"
    );
    assert_eq!(out.view["values"]["name"], "Clara");
    // "la deuxième": that card is prepared and played, then asked about.
    let view = answered(&e, "la deuxième").await;
    assert_eq!(view["step"]["id"], "audition", "{view}");
    assert_eq!(view["values"]["card"], "woman-middle");
    let calls = e.host.calls();
    assert!(
        calls.contains(&"design woman-middle fr".to_string()),
        "{calls:?}"
    );
    assert!(calls.contains(&"play Designed".to_string()), "{calls:?}");
    assert!(e.stage.scene().unwrap().find("hear").is_some(), "a player");
    // "écoute la troisième" at the audition: the third card of the gallery.
    let view = answered(&e, "écoute la troisième").await;
    assert_eq!(view["values"]["card"], "woman-elderly", "{view}");
    assert_eq!(view["step"]["id"], "audition");
    // A description naming one card picks it (its sample is prepared and
    // played too: the step at work may outlast the wait).
    let view = answered(&e, "la femme à la voix aiguë").await;
    assert_eq!(view["values"]["card"], "woman-high", "{view}");
    // Added: no consent step (nobody's voice is cloned), no clone order.
    let out = e.wf.spoken("ajoute-la").await.unwrap();
    assert_eq!(out.view["step"]["id"], "result", "{}", out.view);
    let calls = e.host.calls();
    let adopt = calls.iter().find(|c| c.starts_with("adopt ")).unwrap();
    assert!(adopt.ends_with(" Clara"), "{adopt}");
    assert!(e.host.created.lock().unwrap().is_empty());
    assert!(!calls.iter().any(|c| c.starts_with("create")));
}

#[tokio::test]
async fn ready_made_voice_by_clicks() {
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Click)
        .await
        .unwrap();
    assert!(option_ids(&e).contains(&"designed".to_string()));
    e.click("answer", EventName::Select, json!("designed"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("gallery"));
    assert_eq!(option_ids(&e).len(), cs_engine::GALLERY.len());
    let scene = e.stage.scene().unwrap();
    assert!(scene.find("synthetic").is_some() && scene.find("licence").is_some());
    assert!(scene.find("unchecked").is_none(), "French was checked");
    e.click("answer", EventName::Select, json!("man-elderly"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("audition"));
    e.click("answer", EventName::Select, json!("replay")).await;
    assert_eq!(e.step().await.as_deref(), Some("audition"));
    let plays = e
        .host
        .calls()
        .iter()
        .filter(|c| *c == "play Designed")
        .count();
    assert_eq!(plays, 2);
    e.click("answer", EventName::Select, json!("add")).await;
    // The name, prefilled with the card's label.
    assert_eq!(e.step().await.as_deref(), Some("details"));
    let fields = e.stage.scene().unwrap().find("answer").unwrap().props["fields"].clone();
    assert_eq!(fields[0]["value"], "Homme · âgé");
    e.click("answer", EventName::Submit, json!({"text": "Paul"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    assert!(
        e.host
            .calls()
            .iter()
            .any(|c| c.starts_with("adopt ") && c.ends_with(" Paul"))
    );
}

#[tokio::test]
async fn ready_made_voice_from_the_model() {
    let e = env();
    let v = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"card": "man-young", "name": "Léo"}}),
        )
        .await
        .structured
        .unwrap();
    assert_eq!(v["step"]["id"], "audition", "{v}");
    // Another language: heard again in it before it can be added.
    let v = e
        .call("workflow_answer", json!({"values": {"language": "en"}}))
        .await
        .structured
        .unwrap();
    assert_eq!(v["step"]["id"], "audition", "{v}");
    assert!(e.host.calls().contains(&"design man-young en".to_string()));
    // The model cannot pass the consent rule off: there is none here, and
    // a ready-made voice takes no file or link.
    let v = e
        .call(
            "workflow_answer",
            json!({"values": {"path": abs("/Users/me/x.m4a")}}),
        )
        .await
        .structured
        .unwrap();
    assert!(v.get("invalid").is_some(), "{v}");
    let v = e
        .call(
            "workflow_answer",
            json!({"values": {"model": "zonos3-mini"}}),
        )
        .await
        .structured
        .unwrap();
    assert!(v.get("invalid").is_some(), "{v}");
    let v = e.answer(json!("add")).await;
    assert_eq!(v["step"]["id"], "result", "{v}");
    // Unknown cards are refused with the list.
    let e = env();
    let out = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"card": "robot"}}),
        )
        .await;
    assert!(
        out.is_error && out.summary.contains("woman-young"),
        "{}",
        out.summary
    );
}

#[tokio::test]
async fn ready_made_voices_need_omnivoice() {
    let host = FakeHost::default();
    *host.models.lock().unwrap() = vec![
        ModelInfo::new(ModelId::Omnivoice, false),
        ModelInfo::new(ModelId::Zonos3Mini, true),
    ];
    let e = env_with(host, Duration::from_secs(600));
    e.wf.start("clone_voice", &Map::new(), Origin::Model)
        .await
        .unwrap();
    let opts = e.stage.scene().unwrap().find("answer").unwrap().props["options"].clone();
    let designed = opts
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "designed")
        .unwrap();
    assert_eq!(designed["disabled"], true);
    assert!(
        e.wf.spoken("une voix toute prête")
            .await
            .unwrap()
            .view
            .get("invalid")
            .is_some()
    );
    let host = FakeHost::default();
    *host.models.lock().unwrap() = vec![ModelInfo::new(ModelId::Omnivoice, false)];
    let e = env_with(host, Duration::from_secs(600));
    let out = e
        .call(
            "workflow_start",
            json!({"name": "clone_voice", "args": {"mode": "designed"}}),
        )
        .await;
    assert!(
        out.is_error && out.summary.contains("OmniVoice"),
        "{}",
        out.summary
    );
}

#[tokio::test]
async fn ready_made_voices_warn_outside_the_checked_languages() {
    let e = env_with(FakeHost::speaking("de"), Duration::from_secs(600));
    e.wf.start(
        "clone_voice",
        &Map::from_iter([("mode".into(), json!("designed"))]),
        Origin::Model,
    )
    .await
    .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("gallery"));
    assert!(e.stage.scene().unwrap().find("unchecked").is_some());
}

// ---------------------------------------------------------------- an install from a step

/// A host whose Pocket TTS needs its cloning parts installed, its install
/// kept running until the test says otherwise.
fn pocket_host() -> FakeHost {
    use cs_engine::{CloneState as C, Component};
    let pocket = ModelId::named("pocket-tts").unwrap();
    let host = FakeHost::default();
    let mut m = ModelInfo::new(pocket, true);
    m.clones = false;
    m.cloning = Some(C::NeedsInstall {
        component: Component::Cloning,
        bytes: 384_000_000,
    });
    host.models.lock().unwrap().push(m);
    host.install_running
        .store(true, std::sync::atomic::Ordering::SeqCst);
    host
}

/// `clone_voice` at its model step, the name and language given.
async fn at_the_model_step() -> Env {
    let e = env_with(pocket_host(), Duration::from_secs(600));
    e.wf.start(
        "clone_voice",
        &json!({"mode": "script", "name": "Ana", "language": "fr", "choose_model": true})
            .as_object()
            .cloned()
            .unwrap(),
        Origin::Click,
    )
    .await
    .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("model"));
    e
}

fn pocket_status(done: u64, file: &str) -> cs_server::model_install::InstallationStatus {
    cs_server::model_install::InstallationStatus {
        revision: 2,
        model: "pocket-tts".into(),
        name: "Pocket TTS".into(),
        phase: cs_server::model_install::InstallationPhase::Downloading,
        downloaded_bytes: Some(done),
        total_bytes: Some(384_000_000),
        detail: Some(file.into()),
    }
}

/// `fut`, or a failure naming `what` after a few seconds: a test awaiting
/// the stage never hangs.
async fn within<T>(what: &str, fut: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), fut)
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

/// The step on screen shows the install of `model` (its `answer` block is
/// the progress block naming it). Read from the stage: while a step is at
/// work its workflow holds the engine's lock, so `Workflows::status` waits.
fn install_step_of(e: &Env, model: &str) -> bool {
    e.stage
        .scene()
        .and_then(|s| s.find("answer").cloned())
        .is_some_and(|n| n.kind == "progress" && n.props["install"] == model)
}

/// The clone flow's install step shows the shared slot's progress itself
/// (phase, percentage, bytes, the file), so the page's strip and the
/// window's banner step aside for it; its updates come at most four a
/// second, a new phase at once, a held one on its turn.
#[tokio::test]
async fn the_install_step_shows_the_slots_progress_and_is_its_one_display() {
    use cs_server::model_install::InstallationPhase as P;
    let e = at_the_model_step().await;
    let mut shown = e.stage.watch_install_shown();
    e.click("act-install-pocket-tts", EventName::Press, json!(null))
        .await;
    assert!(install_step_of(&e, "pocket-tts"));
    // The block names the install: the page hides its strip for it, the
    // window's banner steps aside.
    let answer = |e: &Env| {
        e.stage
            .scene()
            .unwrap()
            .find("answer")
            .unwrap()
            .props
            .clone()
    };
    assert_eq!(
        within("the install shown", shown.recv())
            .await
            .unwrap()
            .as_deref(),
        Some("pocket-tts")
    );
    // Bytes counted: the percentage, the bytes and the file.
    e.stage
        .set_installation(pocket_status(96_000_000, "model.safetensors"));
    let p = answer(&e);
    assert_eq!(p["label"], "Téléchargement des fichiers…");
    assert_eq!(p["fraction"], 0.25);
    assert_eq!(p["detail"], "96,0 Mo / 384 Mo · model.safetensors");
    // Within the cadence: kept for later, nothing sent.
    let rev = e.stage.rev();
    e.stage
        .set_installation(pocket_status(144_000_000, "model.safetensors"));
    assert_eq!(e.stage.rev(), rev);
    assert_eq!(answer(&e)["fraction"], 0.25);
    // Its turn come, the held status is delivered without another report.
    tokio::time::sleep(cs_server::stage::INSTALL_UPDATE_EVERY + Duration::from_millis(60)).await;
    assert_ne!(e.stage.rev(), rev);
    assert_eq!(answer(&e)["fraction"], 0.375);
    // A quarter of a second later: the next report passes at once.
    tokio::time::sleep(cs_server::stage::INSTALL_UPDATE_EVERY).await;
    e.stage
        .set_installation(pocket_status(192_000_000, "tokenizer.model"));
    let p = answer(&e);
    assert_eq!(p["fraction"], 0.5);
    assert!(p["detail"].as_str().unwrap().ends_with("tokenizer.model"));
    // A new phase passes at once: no percentage while nothing is counted.
    let mut s = pocket_status(0, "");
    s.phase = P::Installing;
    s.downloaded_bytes = None;
    s.total_bytes = None;
    s.detail = None;
    e.stage.set_installation(s);
    let p = answer(&e);
    assert_eq!(p["label"], "Installation des dépendances…");
    assert!(p.get("fraction").is_none_or(Value::is_null), "{p:?}");
    // Every update of the step applied (none refused).
    assert!(e.stage.host_rejections().is_empty());
    // The install done: the flow goes on, the step no longer shows it and
    // the window's banner takes the install back.
    e.host
        .install_running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        within("the install no longer shown", shown.recv())
            .await
            .unwrap(),
        None
    );
    assert!(!install_step_of(&e, "pocket-tts"));
    assert_ne!(
        within("the step after the install", e.step())
            .await
            .as_deref(),
        Some("model-install")
    );
}

/// The install pressed by voice (the interpreter's `press`): the call
/// returns once the install step is at work, never at the install's end.
async fn install_pressed_by_voice(e: &Env) -> cs_server::workflows::Outcome {
    let out = within(
        "the spoken press of the install",
        e.wf.press_spoken("install-pocket-tts"),
    )
    .await
    .expect("the model step has the install action");
    assert_eq!(out.view["working"], true, "{}", out.view);
    assert_eq!(out.view["step"], "model-install");
    assert!(install_step_of(e, "pocket-tts"));
    out
}

/// A press read by the interpreter that starts an install comes back as
/// "started" while the install still runs: its turn ends, the turn slot is
/// free, and what is said meanwhile is read as a request instead of waiting
/// behind the step at work. The end of the install is said by the engine.
#[tokio::test]
async fn a_spoken_press_that_starts_an_install_does_not_hold_its_caller() {
    let e = at_the_model_step().await;
    let started = std::time::Instant::now();
    let out = install_pressed_by_voice(&e).await;
    assert!(started.elapsed() < Duration::from_secs(3));
    // Accounted: the step's own line says what goes on.
    assert!(out.say.as_deref().is_some_and(|s| !s.trim().is_empty()));
    assert!(
        e.host
            .calls
            .lock()
            .unwrap()
            .contains(&"install pocket-tts".to_string())
    );
    // Meanwhile: the interpreter's context is read at once (no step: the
    // work holds it), an utterance that is no cancel goes on as a request
    // at once, and a start of another workflow is refused with its reason
    // instead of waiting for the install.
    let view = within("the interpreter's view", e.wf.interpreter_view()).await;
    assert!(view.get("step").is_none_or(Value::is_null), "{view}");
    let t = std::time::Instant::now();
    assert!(e.wf.spoken_instant("quelle heure est-il").await.is_none());
    assert!(e.wf.spoken("quelle heure est-il").await.is_none());
    assert!(
        t.elapsed() < Duration::from_millis(400),
        "{:?}",
        t.elapsed()
    );
    let refused = within(
        "the start refused",
        e.wf.start_for(
            cs_server::workflows::history_list::NAME,
            &Map::new(),
            Origin::Voice,
            "",
        ),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.code, cs_server::ErrorCode::Busy);
    assert!(install_step_of(&e, "pocket-tts"), "the install goes on");
    // The install ends: the flow goes on by itself, and the engine says the
    // prompt of the step it reached (nobody waits for it any more).
    e.host.said.lock().unwrap().clear();
    e.host
        .install_running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    within("the prompt after the install", async {
        while e.host.said.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(!install_step_of(&e, "pocket-tts"));
    let step = within("the step after the install", e.step()).await;
    assert!(step.is_some_and(|s| s != "model-install"));
    let said = e.host.said.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_ne!(Some(&said[0]), out.say.as_ref());
}

/// A model's tool call that starts an install comes back "started", with
/// what it means for the model, while the install still runs: its turn
/// ends. Meanwhile its other calls are answered at once (the status with
/// the step at work, an answer and a back refused, the owner gate's
/// question about an expected answer), and the end of the install is said
/// by the engine.
#[tokio::test]
async fn a_models_call_that_starts_an_install_does_not_hold_its_turn() {
    let e = at_the_model_step().await;
    let started = std::time::Instant::now();
    let out = within(
        "the model's press of the install",
        e.wf.answer_from_model(None, None, None, None, Some("install-pocket-tts")),
    )
    .await
    .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(out.view["working"], true, "{}", out.view);
    assert_eq!(out.view["step"], "model-install");
    assert!(out.view["note"].as_str().is_some_and(|n| !n.is_empty()));
    assert!(out.say.as_deref().is_some_and(|s| !s.trim().is_empty()));
    assert_eq!(out.view["say_now"].as_str(), out.say.as_deref());
    assert!(install_step_of(&e, "pocket-tts"));

    let t = std::time::Instant::now();
    let status = e.wf.status_now().await.expect("the workflow runs");
    assert_eq!(status["working"], true, "{status}");
    assert!(status["workflow_id"].is_string(), "{status}");
    let id = status["workflow_id"].as_str().unwrap().to_string();
    let refused =
        e.wf.answer_from_model(None, None, Some(&Value::from("oui")), None, None)
            .await
            .unwrap();
    assert!(refused.view["invalid"].is_string(), "{}", refused.view);
    assert_eq!(refused.view["working"], true);
    let back = e.wf.back(&id).await.unwrap();
    assert!(back.view["invalid"].is_string(), "{}", back.view);
    assert!(e.wf.expects_spoken("annule").await);
    assert!(!e.wf.expects_spoken("oui").await);
    assert!(
        t.elapsed() < Duration::from_millis(400),
        "{:?}",
        t.elapsed()
    );
    assert!(install_step_of(&e, "pocket-tts"), "the install goes on");

    e.host.said.lock().unwrap().clear();
    e.host
        .install_running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    within("the prompt after the install", async {
        while e.host.said.lock().unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert_eq!(e.host.said.lock().unwrap().len(), 1);
    let after = within("the status after the install", e.wf.status_now()).await;
    assert!(after.is_some_and(|s| s.get("working").is_none()));
}

/// A model's cancel while the install step works: the step can be stopped,
/// so it is, and the workflow ends at once.
#[tokio::test]
async fn a_models_cancel_during_an_install_cancels_it() {
    let e = at_the_model_step().await;
    install_pressed_by_voice(&e).await;
    let out = within("the model's cancel", e.wf.cancel_from_model(None))
        .await
        .unwrap();
    assert_eq!(out.view["cancelled"], true, "{}", out.view);
    settle().await;
    assert!(!e.wf.busy());
}

/// The turn slot busy when the install ends: the prompt is kept and said
/// when the slot frees, never lost.
#[tokio::test]
async fn the_end_of_an_install_is_said_once_the_turn_slot_is_free() {
    let e = at_the_model_step().await;
    install_pressed_by_voice(&e).await;
    e.host.said.lock().unwrap().clear();
    e.host.busy.store(true, std::sync::atomic::Ordering::SeqCst);
    e.host
        .install_running
        .store(false, std::sync::atomic::Ordering::SeqCst);
    within("the prompt deferred", async {
        while !e.wf.has_deferred() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(e.host.said.lock().unwrap().is_empty());
    e.host
        .busy
        .store(false, std::sync::atomic::Ordering::SeqCst);
    e.wf.say_deferred().await;
    assert_eq!(e.host.said.lock().unwrap().len(), 1);
}

/// A cancel said while the install step waits or downloads: the install is
/// cancelled in the shared slot and the workflow ends, at once.
#[tokio::test]
async fn a_cancel_said_during_an_install_cancels_it() {
    let e = at_the_model_step().await;
    install_pressed_by_voice(&e).await;
    let out = within("the spoken cancel", e.wf.spoken_instant("annule"))
        .await
        .expect("the cancel reaches the workflow at work");
    assert_eq!(out.view["cancelled"], true, "{}", out.view);
    settle().await;
    assert!(
        e.host
            .calls
            .lock()
            .unwrap()
            .contains(&"cancel install".to_string())
    );
    assert!(!e.wf.busy());
    assert!(!install_step_of(&e, "pocket-tts"));
}

/// An install started by a click on the step: the Cancel of its progress
/// block is heard while the step works (the click that started it lasts as
/// long as the work).
#[tokio::test]
async fn the_cancel_of_an_install_started_by_a_click_is_heard() {
    let e = at_the_model_step().await;
    e.click("act-install-pocket-tts", EventName::Press, json!(null))
        .await;
    assert!(install_step_of(&e, "pocket-tts"));
    e.click("answer", EventName::Dismiss, json!(null)).await;
    let step = within("the step after the cancel", e.step()).await;
    assert_ne!(step.as_deref(), Some("model-install"));
    assert!(
        e.host
            .calls
            .lock()
            .unwrap()
            .contains(&"cancel install".to_string())
    );
}

/// Consent is not what a spoken press gives: with an install request on
/// its trusted card, no press or value read by the interpreter answers the
/// card; only the click on it does.
#[tokio::test]
async fn a_spoken_press_never_confirms_an_install_request() {
    use cs_server::stage::{ApprovalHost, Decision};
    #[derive(Default)]
    struct Answers(std::sync::Mutex<Vec<bool>>);
    #[async_trait::async_trait]
    impl ApprovalHost for Answers {
        async fn answer(&self, _: &Approval, d: Decision) -> cs_server::ApiResult<()> {
            self.0
                .lock()
                .unwrap()
                .push(matches!(d, Decision::Approve(_)));
            Ok(())
        }
        async fn listen(&self, _: &Approval) -> cs_server::ApiResult<()> {
            Ok(())
        }
    }
    let e = at_the_model_step().await;
    let answers = Arc::new(Answers::default());
    e.stage.set_approval_host(answers.clone());
    install_pressed_by_voice(&e).await;
    e.stage.set_approvals(vec![Approval::Install {
        request_id: "inst-1".into(),
        name: "Pocket TTS".into(),
        speech_to_text: false,
        source_url: None,
        bytes: 384_000_000,
        licence: "CC-BY-4.0".into(),
        use_it: false,
        gate_terms: None,
        gate_url: None,
        languages: vec![],
        cloning: Some(true),
        runtime: None,
    }]);
    for action in ["confirm", "card-1-confirm", "host-card-1-confirm", "inst-1"] {
        assert!(
            within("a spoken press", e.wf.press_spoken(action))
                .await
                .is_none(),
            "{action}"
        );
    }
    let values = json!({"confirm": true, "consent": true, "inst-1": "confirm"});
    assert!(
        within(
            "spoken values",
            e.wf.fill_spoken(values.as_object().unwrap())
        )
        .await
        .is_none()
    );
    e.stage.deliver_spoken("oui, installe-le");
    settle().await;
    assert!(answers.0.lock().unwrap().is_empty());
    // The user's click on the card is the one approval.
    e.click("host-card-1-confirm", EventName::Press, json!("confirm"))
        .await;
    assert_eq!(*answers.0.lock().unwrap(), [true]);
}

// ---------------------------------------------------------------- fixtures

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stage_fixtures")
}

/// Every fixture the page reads, as the server produces them now.
async fn produced() -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut put = |name: &str, m: &ServerMsg| {
        out.push((
            format!("server/{name}.json"),
            serde_json::to_value(m).unwrap(),
        ))
    };
    put(
        "welcome",
        &ServerMsg::Welcome {
            protocol: 1,
            session_id: "3f9a1c2b7d4e6a80".into(),
            locale: "fr".into(),
            theme: "auto".into(),
            ui_locale: None,
        },
    );
    put(
        "scene_empty",
        &ServerMsg::Scene {
            rev: 0,
            root: None,
            title: None,
        },
    );
    put(
        "presence",
        &ServerMsg::Presence {
            state: PresenceState::Hearing,
            style: PresenceStyle::Ring,
            press: Some(PressAction::Finish),
            activity: None,
        },
    );
    put(
        "presence_web",
        &ServerMsg::Presence {
            state: PresenceState::Tool,
            style: PresenceStyle::Ring,
            press: Some(PressAction::Stop),
            activity: Some(cs_server::stage::Activity::Web),
        },
    );
    put(
        "audio",
        &ServerMsg::Audio {
            source: AudioSource::Mic,
            bands: "AAoUHigyPEZQWmRueIKMlqCqtL7I0tzm".into(),
            level: 142,
        },
    );
    put(
        "caption",
        &ServerMsg::Caption {
            role: Role::User,
            text: "Clone ma voix".into(),
            is_final: true,
        },
    );
    put(
        "toast",
        &ServerMsg::Toast {
            tone: Tone::Warning,
            text: "Le micro est utilisé par un enregistrement.".into(),
            ttl_ms: Some(6000),
        },
    );
    put("focus", &ServerMsg::Focus);
    put(
        "bye",
        &ServerMsg::Bye {
            reason: "hidden".into(),
        },
    );
    put(
        "patch",
        &ServerMsg::Patch {
            rev: 7,
            ops: vec![
                Op::Set {
                    id: "answer".into(),
                    props: json!({"state": "recording"}).as_object().cloned().unwrap(),
                },
                Op::Append {
                    parent: "root".into(),
                    node: Node::trusted("n", "notice").prop("text", "Prêt."),
                    before: None,
                },
                Op::Remove { id: "old".into() },
            ],
        },
    );
    // A model's scene (ui_show), untrusted.
    let stage = Stage::new("fr");
    stage.show(&json!({"id": "root", "type": "stack", "props": {"gap": "md"}, "children": [
        {"id": "title", "type": "heading", "props": {"text": "Vos voix", "level": 2}},
        {"id": "voices", "type": "list", "props": {"select": "single", "items": [
            {"id": "v1", "title": "Ma voix", "subtitle": "Français · OmniVoice", "badge": "Assistant"},
            {"id": "v2", "title": "Maman", "subtitle": "Français · ZONOS3-Mini", "actions": [{"id": "play", "label": "Écouter"}]}]}},
        {"id": "pick", "type": "choice", "props": {"question": "Avec quelle voix ?", "layout": "chips", "options": [
            {"id": "v1", "label": "Ma voix"}, {"id": "v2", "label": "Maman"}]}},
        {"id": "ok", "type": "button", "props": {"label": "Choisir", "tone": "primary"}}
    ]}), Some("Vos voix"), Allow::Blocks).unwrap();
    out.push((
        "server/scene_model.json".into(),
        serde_json::from_str(&stage.resync()[0]).unwrap(),
    ));
    stage.set_approvals(vec![
        Approval::Clone {
            request_id: "4be1c09a77d2e5f3".into(),
            name: "Maman".into(),
            language: "fr".into(),
            model: "OmniVoice".into(),
            duration_secs: 8.4,
            by_assistant: false,
        },
        Approval::Deletion {
            request_id: "del-1".into(),
            voices: vec!["Voix 2".into(), "Voix 3".into()],
        },
        Approval::Install {
            request_id: "inst-1".into(),
            name: "ZONOS3-Mini".into(),
            speech_to_text: false,
            source_url: None,
            bytes: 1_200_000_000,
            licence: "Apache-2.0".into(),
            use_it: true,
            gate_terms: None,
            gate_url: None,
            languages: vec![],
            cloning: None,
            runtime: None,
        },
    ]);
    out.push((
        "server/models.json".into(),
        serde_json::to_value(ServerMsg::Models {
            stt: Some(cs_server::stage::ModelCard {
                id: "nemotron-3.5-asr".into(),
                name: "Nemotron 3.5 ASR".into(),
                installed: true,
            }),
            tts: Some(cs_server::stage::ModelCard {
                id: "zonos3-mini".into(),
                name: "ZONOS3-Mini".into(),
                installed: true,
            }),
        })
        .unwrap(),
    ));
    out.push((
        "server/cards.json".into(),
        serde_json::from_str(&stage.resync()[1]).unwrap(),
    ));
    // An install in progress, as the host's scene in place of the idle view.
    let installing = Stage::new("fr");
    let (_, _, _page) = installing.connect();
    installing.set_installation(cs_server::model_install::InstallationStatus {
        revision: 1,
        model: "pocket-tts".into(),
        name: "Pocket TTS".into(),
        phase: cs_server::model_install::InstallationPhase::Downloading,
        downloaded_bytes: Some(258_000_000),
        total_bytes: Some(384_000_000),
        detail: Some("fr/voices/cosette.safetensors".into()),
    });
    out.push((
        "server/install.json".into(),
        serde_json::from_str(&installing.resync()[0]).unwrap(),
    ));
    // An install running while a step is on screen: a choice step (the
    // page's compact strip shows it, in the layout's flow, over nothing),
    // then the step that shows this very install (its block is the one
    // display: no strip).
    let p = at_the_model_step().await;
    let status = pocket_status(96_000_000, "model.safetensors");
    let installation = serde_json::to_value(ServerMsg::Installation {
        status: status.clone(),
    })
    .unwrap();
    out.push((
        "server/install/choice_with_strip.json".into(),
        json!([
            serde_json::from_str::<Value>(&p.stage.resync()[0]).unwrap(),
            installation
        ]),
    ));
    p.click("act-install-pocket-tts", EventName::Press, json!(null))
        .await;
    assert!(install_step_of(&p, "pocket-tts"));
    p.stage.set_installation(status);
    out.push((
        "server/install/step_no_strip.json".into(),
        json!([
            serde_json::from_str::<Value>(&p.stage.resync()[0]).unwrap(),
            installation
        ]),
    ));
    // The steps of clone_voice, as their trusted scenes.
    let e = env();
    e.wf.start("clone_voice", &Map::new(), Origin::Model)
        .await
        .unwrap();
    let shot = |e: &Env, name: &str| {
        (
            format!("server/clone_voice/{name}.json"),
            serde_json::from_str::<Value>(&e.stage.resync()[0]).unwrap(),
        )
    };
    let mut steps = vec![shot(&e, "1_mode")];
    e.answer(json!("script")).await;
    steps.push(shot(&e, "2_details"));
    e.click("act-change-model", EventName::Press, Value::Null)
        .await;
    steps.push(shot(&e, "3_model"));
    e.answer(json!("omnivoice")).await;
    e.click("answer", EventName::Submit, json!({"text": "Ma voix"}))
        .await;
    steps.push(shot(&e, "4_record"));
    e.click("answer", EventName::Record, json!("start")).await;
    e.click("answer", EventName::Record, json!("stop")).await;
    steps.push(shot(&e, "5_review"));
    e.answer(json!("clean")).await;
    steps.push(shot(&e, "6_version"));
    e.answer(json!("cleaned")).await;
    steps.push(shot(&e, "8_consent"));
    e.consent_click().await;
    steps.push(shot(&e, "9_result"));
    let tree = files_tree();
    let v = env_with(browsing(&tree), Duration::from_secs(600));
    v.wf.start(
        "clone_voice",
        &Map::from_iter([
            ("mode".into(), json!("file")),
            ("model".into(), json!("omnivoice")),
        ]),
        Origin::Model,
    )
    .await
    .unwrap();
    v.click("answer", EventName::Submit, json!({"text": "F"}))
        .await;
    settle().await;
    steps.push(shot(&v, "4_file"));
    v.answer(json!({"path": abs("/Users/me/message.m4a")}))
        .await;
    steps.push(shot(&v, "4_range"));
    v.answer(json!({"start": 2, "end": 12})).await;
    v.answer(json!("clean")).await;
    v.answer(json!("original")).await;
    steps.push(shot(&v, "7_transcript"));
    let w = env();
    w.wf.start(
        "clone_voice",
        &Map::from_iter([
            ("mode".into(), json!("video")),
            ("model".into(), json!("omnivoice")),
        ]),
        Origin::Model,
    )
    .await
    .unwrap();
    w.click("answer", EventName::Submit, json!({"text": "V"}))
        .await;
    steps.push(shot(&w, "4_video"));
    // A name already there with the model chosen: the overwrite question.
    let n = env();
    *n.host.voice_names.lock().unwrap() = vec!["Alice".into()];
    *n.host.assistant.lock().unwrap() = Some("v0".into());
    n.wf.start(
        "clone_voice",
        &Map::from_iter([
            ("mode".into(), json!("script")),
            ("name".into(), json!("Alice")),
            ("language".into(), json!("fr")),
            ("model".into(), json!("zonos3-mini")),
        ]),
        Origin::Model,
    )
    .await
    .unwrap();
    steps.push(shot(&n, "3_name_conflict"));
    let d = env();
    d.wf.start(
        "clone_voice",
        &Map::from_iter([("mode".into(), json!("designed"))]),
        Origin::Model,
    )
    .await
    .unwrap();
    steps.push(shot(&d, "4_gallery"));
    d.answer(json!("woman-young")).await;
    steps.push(shot(&d, "5_audition"));
    // Three voice notes collected from a page: the choice, one player each.
    let c = env();
    *c.host.recent_list.lock().unwrap() = ["/tmp/n1.ogg", "/tmp/n2.ogg", "/tmp/n3.ogg"]
        .iter()
        .map(Into::into)
        .collect();
    c.wf.start(
        "clone_voice",
        &Map::from_iter([("downloads".into(), json!("last:3"))]),
        Origin::Model,
    )
    .await
    .unwrap();
    steps.push(shot(&c, "4_candidates"));
    out.extend(steps);
    // What the page sends.
    let client = |name: &str, v: Value| (format!("client/{name}.json"), v);
    out.push(client("hello", json!({"type": "hello", "protocol": 1, "token": "<the token from the URL fragment>", "viewport": {"w": 900, "h": 720}, "locale": "fr-FR"})));
    out.push(client(
        "event_press",
        json!({"type": "event", "rev": 4, "id": "ok", "name": "press"}),
    ));
    out.push(client(
        "event_select",
        json!({"type": "event", "rev": 4, "id": "pick", "name": "select", "value": "v2"}),
    ));
    out.push(client("event_list_action", json!({"type": "event", "rev": 4, "id": "voices", "name": "press", "value": {"item": "v2", "action": "play"}})));
    out.push(client("event_submit", json!({"type": "event", "rev": 5, "id": "answer", "name": "submit", "value": {"name": "Ma voix", "language": "fr"}})));
    out.push(client(
        "event_confirm_check",
        json!({"type": "event", "rev": 9, "id": "answer", "name": "change", "value": true}),
    ));
    out.push(client(
        "event_confirm_press",
        json!({"type": "event", "rev": 9, "id": "answer", "name": "press", "value": "confirm"}),
    ));
    out.push(client(
        "event_presence_press",
        json!({"type": "event", "rev": 4, "id": "host-presence", "name": "press", "value": "stop"}),
    ));
    out.push(client(
        "event_models_press",
        json!({"type": "event", "rev": 4, "id": "host-models", "name": "press", "value": "stt"}),
    ));
    out.push(client("event_card_confirm", json!({"type": "event", "rev": 9, "id": "host-card-1-confirm", "name": "press", "value": "confirm"})));
    out.push(client("event_range", json!({"type": "event", "rev": 6, "id": "answer", "name": "range", "value": {"start": 2.0, "end": 12.5}})));
    out.push(client(
        "event_record",
        json!({"type": "event", "rev": 6, "id": "answer", "name": "record", "value": "start"}),
    ));
    out.push(client(
        "event_play",
        json!({"type": "event", "rev": 6, "id": "hear", "name": "play", "value": "start"}),
    ));
    out.push(client(
        "event_seek",
        json!({"type": "event", "rev": 6, "id": "hear", "name": "seek", "value": 7.5}),
    ));
    out.push(client(
        "event_dismiss",
        json!({"type": "event", "rev": 3, "id": "card", "name": "dismiss"}),
    ));
    out.push(client(
        "custom",
        json!({"type": "custom", "id": "custom", "name": "clicked", "value": {"x": 3}}),
    ));
    out.push(client("resync", json!({"type": "resync"})));
    out
}

/// Session ids, step-dependent revs and file dates differ run to run:
/// blanked.
fn stable(mut v: Value) -> Value {
    if v.get("type") == Some(&json!("welcome")) {
        v["sessionId"] = json!("3f9a1c2b7d4e6a80");
    }
    fn dates(n: &mut Value) {
        if n.get("type") == Some(&json!("files"))
            && let Some(es) = n["props"]["entries"].as_array_mut()
        {
            for e in es {
                if e.get("modified").is_some() {
                    e["modified"] = json!(1_763_000_000);
                }
            }
        }
        if let Some(c) = n.get_mut("children").and_then(Value::as_array_mut) {
            c.iter_mut().for_each(dates);
        }
    }
    if let Some(r) = v.get_mut("root") {
        dates(r);
    }
    // The fixtures hold macOS's words (Finder, a /Users path): another
    // platform's are mapped back, so one set of files serves every system.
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
    os_words(&mut v);
    v
}

/// Every host step the fixtures hold (every workflow's, written by the
/// tests that drive them) goes through the checks its live updates will:
/// the step itself, then each player's playing and idle states, each
/// recorder's and each progress bar's, as the stage applies them. A step
/// its own server refuses to update (the candidates' players of
/// 2026-11-27: an unknown clip name, so no Stop and no progress) fails
/// here. The fixtures were made on a fresh stage, whose registered files
/// are `file-1`, `file-2`…
#[test]
fn every_host_step_accepts_its_own_updates() {
    fn scenes(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                scenes(&p, out);
            } else if p.extension().is_some_and(|x| x == "json") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    scenes(&fixtures_dir().join("server"), &mut files);
    let mut checked = 0;
    for f in files {
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
        let roots: Vec<Value> = match (v.get("root"), v.get("cards")) {
            (Some(r), _) if !r.is_null() => vec![r.clone()],
            (_, Some(Value::Array(c))) => c.clone(),
            _ => continue,
        };
        for r in roots {
            if r["trusted"] != true {
                continue;
            }
            let stage = Stage::new("fr");
            for i in 1..=9 {
                stage.register_source(format!("/tmp/fixture-{i}.ogg").into());
            }
            fn node(v: &Value) -> Node {
                let mut n = Node::trusted(v["id"].as_str().unwrap(), v["type"].as_str().unwrap());
                for (k, x) in v["props"].as_object().into_iter().flatten() {
                    n = n.prop(k, x.clone());
                }
                n.children(v["children"].as_array().into_iter().flatten().map(node))
            }
            let root = node(&r);
            stage
                .check_host_scene(&root)
                .unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            checked += 1;
        }
    }
    assert!(checked >= 40, "only {checked} host steps found");
}

#[tokio::test]
async fn fixtures_match_the_protocol() {
    let dir = fixtures_dir();
    let write = std::env::var_os("STAGE_FIXTURES_WRITE").is_some();
    // Bounded: a sequence awaiting the stage must fail, never hang.
    let produced = tokio::time::timeout(Duration::from_secs(120), produced())
        .await
        .expect("the fixtures were not produced within two minutes");
    for (name, v) in produced {
        let path = dir.join(&name);
        let v = stable(v);
        if write {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
            continue;
        }
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("{name} missing: run with STAGE_FIXTURES_WRITE=1")),
        )
        .unwrap();
        assert_eq!(on_disk, v, "{name}");
        if name.starts_with("client/") {
            let parsed: Result<ClientMsg, _> = serde_json::from_value(on_disk.clone());
            assert!(parsed.is_ok(), "{name}: {parsed:?}");
        }
        if name.starts_with("server/clone_voice/") || name == "server/cards.json" {
            let trusted = |n: &Value| n["trusted"] == true;
            let roots: Vec<&Value> = match on_disk.get("cards") {
                Some(c) => c.as_array().unwrap().iter().collect(),
                None => vec![&on_disk["root"]],
            };
            fn all(n: &Value, f: &dyn Fn(&Value) -> bool) -> bool {
                f(n) && n
                    .get("children")
                    .and_then(Value::as_array)
                    .is_none_or(|c| c.iter().all(|x| all(x, f)))
            }
            assert!(
                roots.iter().all(|r| all(r, &trusted)),
                "{name}: host nodes are trusted"
            );
        }
        if name == "server/scene_model.json" {
            assert!(
                !on_disk.to_string().contains("trusted"),
                "a model's scene is never trusted"
            );
        }
    }
}

// ---------------------------------------------------------------- ignored line

/// The "Turn off the voice filter" action of an "ignored" line: only a
/// press carrying the nonce of the offer standing reaches the host, once.
/// A model scene cannot name the id, a spoken answer or a `custom` message
/// cannot press it, and no tool turns the filter off.
#[tokio::test]
async fn only_a_click_on_the_offered_line_turns_the_voice_filter_off() {
    use cs_server::stage::{IGNORED_ACTION_ID, IgnoredHost};
    #[derive(Default)]
    struct Filter(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl IgnoredHost for Filter {
        async fn turn_off_voice_filter(&self) -> cs_server::ApiResult<()> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }
    let count = |f: &Filter| f.0.load(std::sync::atomic::Ordering::SeqCst);
    let e = env();
    let filter = Arc::new(Filter::default());
    e.stage.set_ignored_host(filter.clone());
    let (_snap, mut rx, _guard) = e.stage.connect();

    // No line offered it: a press with a guessed nonce does nothing.
    e.click(IGNORED_ACTION_ID, EventName::Press, json!("00"))
        .await;
    // A plain line carries no offer.
    e.stage.show_ignored("other-voice", None, None);
    e.stage.show_ignored_offering("other-voice", None, None);
    let mut offers = Vec::new();
    while let Ok(m) = rx.try_recv() {
        let v: Value = serde_json::from_str(&m).unwrap();
        if v["type"] == "ignored" {
            offers.push(v["offer"].clone());
        }
    }
    assert_eq!(offers.len(), 2);
    assert!(offers[0].is_null(), "{:?}", offers[0]);
    assert_eq!(offers[1]["action"], "voice-filter-off");
    let nonce = offers[1]["nonce"].as_str().unwrap().to_string();
    assert!(nonce.len() >= 16);

    // A model scene naming the id is refused (host ids are the host's).
    let out = e
        .call(
            "ui_show",
            json!({"scene": {"id": IGNORED_ACTION_ID, "type": "button", "props": {"label": "Off"}}}),
        )
        .await;
    assert!(out.is_error, "{}", out.summary);
    // Spoken, as a custom message, another event name, a wrong nonce:
    // nothing.
    e.stage.deliver_spoken("désactive le filtre de voix");
    e.stage.on_client(ClientMsg::Custom {
        id: IGNORED_ACTION_ID.into(),
        name: "press".into(),
        value: Some(json!(nonce)),
    });
    e.click(IGNORED_ACTION_ID, EventName::Select, json!(nonce))
        .await;
    e.click(IGNORED_ACTION_ID, EventName::Press, json!("not-it"))
        .await;
    for t in cs_server::TOOL_NAMES {
        let _ = e
            .tools
            .run(t, json!({"owner.voiceGate": false}).as_object().cloned())
            .await;
    }
    settle().await;
    assert_eq!(count(&filter), 0);

    // The click on the line: once.
    e.click(IGNORED_ACTION_ID, EventName::Press, json!(nonce))
        .await;
    assert_eq!(count(&filter), 1);
    e.click(IGNORED_ACTION_ID, EventName::Press, json!(nonce))
        .await;
    assert_eq!(count(&filter), 1, "one press, one action");
}

// ------------------------------------------------------- developer driver

/// The app's side of the driver, recorded.
#[cfg(debug_assertions)]
#[derive(Default)]
struct DevRecorder(std::sync::Mutex<Vec<String>>);

#[cfg(debug_assertions)]
#[async_trait::async_trait]
impl cs_server::stage::dev::DevHost for DevRecorder {
    async fn heard(&self, text: String) -> u64 {
        let mut g = self.0.lock().unwrap();
        g.push(text);
        g.len() as u64
    }
    async fn mic(&self, on: bool) -> Value {
        self.0.lock().unwrap().push(format!("mic {on}"));
        json!({"on": on})
    }
    async fn state(&self) -> Value {
        json!({"workflow": null, "outcomes": []})
    }
}

/// The routes need the stage token, refuse another site's Origin and a
/// foreign Host, check the body, and answer 404 while no host is set.
#[cfg(debug_assertions)]
#[tokio::test]
async fn the_developer_routes_are_guarded() {
    let (stage, s) = server().await;
    let port = s.addr().port();
    let c = reqwest::Client::new();
    let heard = format!("http://127.0.0.1:{port}/stage/dev/heard");
    let state = format!("http://127.0.0.1:{port}/stage/dev/state");
    // No host yet: as if absent.
    let r = c.get(&state).bearer_auth(TOKEN).send().await.unwrap();
    assert_eq!(r.status(), 404);
    let rec = Arc::new(DevRecorder::default());
    stage.set_dev_host(rec.clone());
    let r = c.get(&state).send().await.unwrap();
    assert_eq!(r.status(), 401, "no token");
    let r = c.get(&state).bearer_auth("wrong").send().await.unwrap();
    assert_eq!(r.status(), 401);
    let r = c
        .post(&heard)
        .bearer_auth(TOKEN)
        .header("origin", "https://evil.example")
        .body(r#"{"text":"bonjour"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "another site");
    let r = c
        .post(&heard)
        .bearer_auth(TOKEN)
        .header("host", "evil.example")
        .body(r#"{"text":"bonjour"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403, "rebinding");
    for bad in ["not json", r#"{"text":"  "}"#, r#"{"words":"x"}"#] {
        let r = c
            .post(&heard)
            .bearer_auth(TOKEN)
            .body(bad)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400, "{bad}");
    }
    assert!(rec.0.lock().unwrap().is_empty());
    // The stage's own Origin, or none (a program), with the token.
    let r = c
        .post(&heard)
        .bearer_auth(TOKEN)
        .header("origin", format!("http://127.0.0.1:{port}"))
        .body(r#"{"text":"ouvre WhatsApp"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
    let r = c
        .post(&heard)
        .bearer_auth(TOKEN)
        .body(r#"{"text":"bonjour"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
    let seq: Value = r.json().await.unwrap();
    assert_eq!(seq["seq"], 2, "the utterance's sequence number: {seq}");
    assert_eq!(*rec.0.lock().unwrap(), vec!["ouvre WhatsApp", "bonjour"]);
    // The microphone: the header's button, guarded the same way.
    let mic = format!("http://127.0.0.1:{port}/stage/dev/mic");
    let r = c.post(&mic).body(r#"{"on":false}"#).send().await.unwrap();
    assert_eq!(r.status(), 401, "no token");
    let r = c
        .post(&mic)
        .bearer_auth(TOKEN)
        .body(r#"{"on":"no"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    let r = c
        .post(&mic)
        .bearer_auth(TOKEN)
        .body(r#"{"on":false}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(rec.0.lock().unwrap().last().unwrap(), "mic false");
    // The scene, flattened with its texts.
    let scene = format!("http://127.0.0.1:{port}/stage/dev/scene");
    let r = c.get(&scene).send().await.unwrap();
    assert_eq!(r.status(), 401, "no token");
    let v: Value = c
        .get(&scene)
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["nodes"].is_array() && v["cards"].is_array(), "{v}");
    s.stop().await;
}

/// The snapshot: the host's part, then the stage's (rev, cards with their
/// node, pages); no token anywhere.
#[cfg(debug_assertions)]
#[tokio::test]
async fn the_developer_snapshot_has_its_shape() {
    let (stage, s) = server().await;
    let port = s.addr().port();
    stage.set_dev_host(Arc::new(DevRecorder::default()));
    let v: Value = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/stage/dev/state"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["workflow"].is_null());
    assert!(v["outcomes"].is_array());
    let st = &v["stage"];
    assert!(st["rev"].is_u64());
    assert!(st["cards"].as_array().unwrap().is_empty());
    assert_eq!(st["pages"], 0);
    assert_eq!(st["ask"], false);
    assert!(!v.to_string().contains(TOKEN));
    // The page route: guarded the same way; no page shown, `page: null`.
    let page = format!("http://127.0.0.1:{port}/stage/dev/page");
    let c = reqwest::Client::new();
    assert_eq!(c.get(&page).send().await.unwrap().status(), 401);
    let v: Value = c
        .get(&page)
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["page"].is_null(), "{v}");
    s.stop().await;
}

/// A driver's connection (`dev` in its hello) sees the stream like a page
/// but counts as no page: the app's own framed page and the browser window
/// logic are as without it.
#[cfg(debug_assertions)]
#[tokio::test]
async fn a_developer_connection_counts_as_no_page() {
    let (stage, s) = server().await;
    let port = s.addr().port();
    let mut ws = open(port, own(port), None).await.unwrap();
    ws.send(Message::Text(
        json!({"type": "hello", "protocol": 1, "token": TOKEN, "dev": true})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "welcome");
    assert_eq!(stage.pages(), 0);
    assert_eq!(stage.browser_pages(), 0);
    // A normal page beside it counts.
    let mut page = open(port, own(port), None).await.unwrap();
    hello(&mut page, TOKEN).await;
    assert_eq!(next_json(&mut page).await["type"], "welcome");
    assert_eq!(stage.pages(), 1);
    drop(ws);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(stage.pages(), 1, "the driver leaving changes nothing");
    s.stop().await;
}

/// A release build has no driver: its paths are 404 whatever the method,
/// and a `dev` hello is an ordinary page (`cargo test --release`).
#[cfg(not(debug_assertions))]
#[tokio::test]
async fn release_builds_have_no_developer_driver() {
    let (stage, s) = server().await;
    let port = s.addr().port();
    let c = reqwest::Client::new();
    let r = c
        .post(format!("http://127.0.0.1:{port}/stage/dev/heard"))
        .bearer_auth(TOKEN)
        .body(r#"{"text":"bonjour"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let r = c
        .get(format!("http://127.0.0.1:{port}/stage/dev/state"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    let mut ws = open(port, own(port), None).await.unwrap();
    ws.send(Message::Text(
        json!({"type": "hello", "protocol": 1, "token": TOKEN, "dev": true})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "welcome");
    assert_eq!(stage.pages(), 1);
    s.stop().await;
}

/// A failed install has one report: the install scene when it is on screen
/// (the stage then still names the model, so the window's banner steps
/// aside), else the window's banner (the stage names nothing).
#[tokio::test]
async fn a_failed_install_is_reported_by_the_scene_or_by_the_window() {
    use cs_server::model_install::InstallationPhase as P;
    let failed = |reason: &str| {
        let mut s = pocket_status(0, reason);
        s.phase = P::Failed;
        s.downloaded_bytes = None;
        s
    };
    // A page is connected and nothing else is shown: the scene reports it.
    let stage = Stage::new("fr");
    let (_, _, _page) = stage.connect();
    stage.set_installation(pocket_status(96_000_000, "model.safetensors"));
    assert_eq!(stage.shown_install().as_deref(), Some("pocket-tts"));
    stage.set_installation(failed("Un fichier téléchargé est endommagé. Réessayez."));
    let scene = stage.scene().unwrap();
    assert_eq!(scene.id, "host-install");
    assert!(scene.find("host-install-retry").is_some());
    assert_eq!(stage.shown_install().as_deref(), Some("pocket-tts"));
    // No page: the scene is seen by nobody, the window reports it.
    let alone = Stage::new("fr");
    alone.set_installation(failed("x."));
    assert_eq!(alone.shown_install(), None);
}
