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

//! Simplified voice-cloning paths: sensible defaults (current voice model,
//! active language, pre-filled `ConfirmField` name), noise-aware cleaning
//! proposals, automatic end-of-clone test sentence, and strict click-only
//! consent across mic, file, and messaging voice-note scenarios.

use cs_engine::ModelId;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::{IDLE_TIMEOUT, Origin, Workflows, clone_voice, fake::FakeHost};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    wf: Arc<Workflows>,
}

fn env_lang(lang: &str) -> Env {
    let stage = Stage::new(lang);
    let host = Arc::new(FakeHost::speaking(lang));
    *host.current_model.lock().unwrap() = Some(ModelId::Zonos3Mini);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(clone_voice::Def)],
        IDLE_TIMEOUT,
    );
    Env { stage, host, wf }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

impl Env {
    async fn start(&self, a: Value) -> Value {
        self.wf
            .start("clone_voice", &args(a), Origin::Voice)
            .await
            .unwrap()
            .view
    }

    async fn step(&self) -> Option<String> {
        self.wf
            .status()
            .await
            .and_then(|v| v["step"]["id"].as_str().map(String::from))
    }

    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: (!value.is_null()).then_some(value),
        });
        tokio::time::sleep(Duration::from_millis(70)).await;
    }

    async fn consent_click(&self) {
        self.click("answer", EventName::Change, json!(true)).await;
        self.click("answer", EventName::Press, json!("confirm"))
            .await;
    }

    fn speaks(&self) -> usize {
        self.host
            .calls()
            .iter()
            .filter(|c| c.starts_with("speak_with v1"))
            .count()
    }
}

/// "Clone my voice": skips mode and model steps (uses current default model),
/// proposes "My voice" in a ConfirmField, skips cleaning when clean, enforces
/// click-only consent, clones, plays the automatic test sentence, and lands
/// on result with replay.
#[tokio::test]
async fn clone_my_voice_shortest_path_with_confirm_field_and_auto_test() {
    let e = env_lang("en");
    let v = e.start(json!({"source": "my voice"})).await;
    assert_eq!(v["step"]["id"], "details", "{v}");
    assert_eq!(v["step"]["expects"]["fields"][0]["value"], "My voice");
    assert_eq!(v["values"]["model"], "zonos3-mini");

    // Confirm proposed name by voice -> straight to recording (no model step).
    let out = e.wf.spoken("yes").await.unwrap();
    assert_eq!(out.view["step"]["id"], "record", "{}", out.view);

    // Record and stop.
    e.click("answer", EventName::Record, json!("start")).await;
    e.click("answer", EventName::Record, json!("stop")).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));

    // Clean take: "continue" skips cleaning straight to consent.
    let scene = e.stage.scene().unwrap();
    let opts = scene.find("answer").unwrap().props["options"]
        .as_array()
        .unwrap();
    assert_eq!(opts[0]["id"], "continue", "clean take puts continue first");
    e.click("answer", EventName::Select, json!("continue"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    assert!(
        !e.host.calls().iter().any(|c| c == "clean"),
        "clean take does not force cleaning"
    );

    // Consent stays strictly click-only: voice and untrusted press do nothing.
    assert!(e.wf.spoken("yes I consent").await.is_none());
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    assert!(e.host.created.lock().unwrap().is_empty());

    // Trusted click approves consent -> clones -> plays automatic test sentence -> result.
    e.consent_click().await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    assert_eq!(e.host.created.lock().unwrap().len(), 1);
    assert_eq!(e.host.created.lock().unwrap()[0].name, "My voice");
    assert_eq!(
        e.speaks(),
        1,
        "test sentence played automatically once at the end"
    );

    // Replay still works on result.
    e.click("answer", EventName::Select, json!("listen")).await;
    assert_eq!(e.speaks(), 2);
}

/// On ConfirmField, a spoken correction updates the name and stays for
/// confirmation, and the secondary buttons still allow changing model or language.
#[tokio::test]
async fn confirm_field_correction_and_optional_model_or_language_change() {
    let e = env_lang("fr");
    let v = e.start(json!({"source": "ma voix"})).await;
    assert_eq!(v["step"]["id"], "details");
    assert_eq!(v["step"]["expects"]["fields"][0]["value"], "Ma voix");

    // Spoken correction updates the field and stays on details for confirmation.
    let out = e.wf.spoken("non, c'est Alicia").await.unwrap();
    assert_eq!(out.view["step"]["id"], "details");
    assert_eq!(out.view["step"]["expects"]["fields"][0]["value"], "Alicia");

    // User can opt into choosing another model via the secondary action button.
    e.click("act-change-model", EventName::Press, Value::Null)
        .await;
    assert_eq!(e.step().await.as_deref(), Some("model"));
    e.click("answer", EventName::Select, json!("omnivoice"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("details"));

    // Confirming advances to record with OmniVoice selected.
    let out = e.wf.spoken("oui").await.unwrap();
    assert_eq!(out.view["step"]["id"], "record");
    assert_eq!(out.view["values"]["name"], "Alicia");
    assert_eq!(out.view["values"]["model"], "omnivoice");
}

/// When the measured reference is noisy (`NoteQuality::is_noisy`), review warns
/// with the measured SNR and puts noise removal first; picking it cleans and
/// shows the A/B comparison step.
#[tokio::test]
async fn noisy_reference_proposes_cleaning_first_and_runs_cleaner() {
    let e = env_lang("en");
    *e.host.noisy.lock().unwrap() = true;
    e.start(json!({"source": "my voice"})).await;
    e.wf.spoken("yes").await.unwrap();
    e.click("answer", EventName::Record, json!("start")).await;
    e.click("answer", EventName::Record, json!("stop")).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));

    let scene = e.stage.scene().unwrap();
    let json_scene = serde_json::to_string(&scene).unwrap();
    assert!(
        json_scene.contains("10 dB"),
        "noisy notice includes measured SNR: {json_scene}"
    );
    let opts = scene.find("answer").unwrap().props["options"]
        .as_array()
        .unwrap();
    assert_eq!(
        opts[0]["id"], "clean",
        "noisy reference proposes noise removal first: {opts:?}"
    );

    e.click("answer", EventName::Select, json!("clean")).await;
    assert_eq!(e.step().await.as_deref(), Some("version"));
    assert!(e.host.calls().iter().any(|c| c == "clean"));

    e.click("answer", EventName::Select, json!("cleaned")).await;
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    e.consent_click().await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    assert_eq!(e.speaks(), 1);
}

/// File shortcut ("clone the voice in this file") and messaging voice-note
/// shortcut skip mode and model selection and keep consent click-only.
#[tokio::test]
async fn file_and_voice_note_shortcuts_skip_mode_and_model_and_keep_consent() {
    let dir = tempfile::tempdir().unwrap();
    let audio = dir.path().join("sample.wav");
    std::fs::write(&audio, b"RIFF").unwrap();

    // 1) File path shortcut.
    let e = env_lang("en");
    let v = e.start(json!({"path": audio.to_string_lossy()})).await;
    assert_eq!(v["step"]["id"], "details", "{v}");
    assert_eq!(v["values"]["model"], "zonos3-mini");
    e.click("answer", EventName::Submit, json!({"text": "Alice"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("file"));

    // 2) Single voice note from a messaging page (person named -> skips straight to range!).
    let e = env_lang("en");
    *e.host.page_notes.lock().unwrap() = vec![audio];
    *e.host.chats.lock().unwrap() = Some(vec!["Alice".into()]);
    let v = e.start(json!({"from_page": true, "person": "Alice"})).await;
    assert_eq!(v["step"]["id"], "range", "{v}");
    assert_eq!(v["values"]["name"], "Alice");
    assert_eq!(v["values"]["model"], "zonos3-mini");
    // A note keeps its proposed name for confirmation before click-only consent.
    e.click("use", EventName::Press, Value::Null).await;
    assert_eq!(e.step().await.as_deref(), Some("review"));
    e.click("answer", EventName::Select, json!("continue"))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("details"));
    let v = e.wf.status().await.unwrap();
    assert_eq!(v["step"]["expects"]["fields"][0]["value"], "Alice");
    e.wf.spoken("yes").await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("consent"));
    assert!(e.wf.spoken("yes").await.is_none());
    e.consent_click().await;
    assert_eq!(e.step().await.as_deref(), Some("result"));
    assert_eq!(e.speaks(), 1);
}
