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

//! The voice-model tools over manifest models (Kokoro, Chatterbox,
//! Qwen3-TTS): what outside agents and the in-app assistant each get, the
//! removal rules, preset voices. A fake engine: no model, no device.

use async_trait::async_trait;
use cs_engine::facts::{ReportInputs, build};
use cs_engine::{ModelId, ModelInfo, ModelPaths, SttModelInfo, Transcription, VoiceMeta};
use cs_server::clone_queue::{CloneQueue, Notify};
use cs_server::model_install::{RecordedInstalls, RecordedRemovals};
use cs_server::voice_deletion::RecordedDeletions;
use cs_server::{AgentCloneQueue, ApiError, ApiResult, Generated, ModelFacts, Studio, Tools};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const KOKORO: ModelId = ModelId::from_static("kokoro");
const CHATTERBOX: ModelId = ModelId::from_static("chatterbox-mtl");
const QWEN: ModelId = ModelId::from_static("qwen3-tts-audiocpp");

fn voice(id: &str, name: &str, model: ModelId) -> VoiceMeta {
    VoiceMeta {
        id: id.into(),
        name: name.into(),
        language: "fr".into(),
        model,
        ref_text: String::new(),
        ref_text_source: cs_engine::RefTextSource::None,
        created_unix: 0,
        engine: String::new(),
        source: None,
        cleaning: None,
        conditions: None,
        tuning: None,
        reference_level: None,
        output_level: None,
        original: None,
        clone_secs: None,
        original_dropped: false,
    }
}

struct Fake {
    root: PathBuf,
    added: Mutex<Vec<(String, String)>>,
    /// The voice the assistant speaks with.
    assistant: Mutex<Option<String>>,
}

#[async_trait]
impl Studio for Fake {
    async fn voices(&self) -> Vec<VoiceMeta> {
        let mut siwis = voice("siwis", "Siwis", KOKORO);
        siwis.source = Some(cs_engine::ReferenceSource::Preset(
            cs_engine::PresetSource {
                model: "kokoro".into(),
                preset: "ff_siwis".into(),
                preset_name: "Siwis".into(),
            },
        ));
        let mut heart = voice("heart", "Heart", KOKORO);
        heart.source = Some(cs_engine::ReferenceSource::Preset(
            cs_engine::PresetSource {
                model: "kokoro".into(),
                preset: "af_heart".into(),
                preset_name: "Heart".into(),
            },
        ));
        vec![siwis, voice("john", "John", ModelId::Omnivoice), heart]
    }
    async fn models(&self) -> Vec<ModelInfo> {
        ModelId::all()
            .into_iter()
            .map(|m| ModelInfo::new(m, m != QWEN && m != ModelId::Zonos3Mini))
            .collect()
    }
    async fn stt_models(&self) -> Vec<SttModelInfo> {
        vec![]
    }
    async fn last_voice_id(&self) -> Option<String> {
        None
    }
    async fn assistant_voice_id(&self) -> Option<String> {
        self.assistant.lock().unwrap().clone()
    }
    async fn generate(&self, _v: &str, _t: &str) -> ApiResult<Generated> {
        Err(ApiError::unavailable("no"))
    }
    async fn timing_records(&self) -> Vec<cs_engine::stats::TimingRecord> {
        use cs_engine::stats::{TimingKind, TimingRecord};
        let r = |kind, model: &str, voice: &str, secs, audio, unix| TimingRecord {
            kind,
            model: model.into(),
            voice: voice.into(),
            group: None,
            secs,
            infer_secs: None,
            audio_secs: audio,
            chars: Some(20),
            unix,
        };
        vec![
            r(
                TimingKind::Clone,
                "omnivoice",
                "john",
                12.0,
                Some(8.0),
                1_700_000_000,
            ),
            r(
                TimingKind::Generate,
                "omnivoice",
                "john",
                6.0,
                Some(3.0),
                1_700_000_100,
            ),
            r(
                TimingKind::Generate,
                "omnivoice",
                "john",
                4.0,
                Some(3.0),
                1_800_000_000,
            ),
            r(
                TimingKind::Generate,
                "kokoro",
                "siwis",
                0.5,
                Some(2.0),
                1_800_000_100,
            ),
        ]
    }
    async fn user_lang(&self) -> cs_lang::Lang {
        cs_lang::Lang::French
    }
    async fn transcribe(&self, _s: Vec<f32>, _l: Option<String>) -> ApiResult<Transcription> {
        Err(ApiError::unavailable("no"))
    }
    async fn model_facts(&self) -> ApiResult<ModelFacts> {
        let paths = ModelPaths {
            model_dir: self.root.join("models/tts/kokoro"),
            env_dir: self.root.join("python-envs/kokoro"),
            model_bytes: 353_719_767,
            env_bytes: 200_000_000,
        };
        let inputs = ReportInputs {
            models_root: self.root.join("models"),
            voice_installed: self
                .models()
                .await
                .iter()
                .map(|m| (m.id, m.installed))
                .collect(),
            voice_active: Some(KOKORO),
            voice_paths: vec![(KOKORO, paths)],
            processes: vec![("tts:kokoro".into(), 42)],
            ..Default::default()
        };
        Ok(ModelFacts {
            report: build(&inputs, &|_| Some(500_000_000)),
            brain: None,
        })
    }
    async fn add_preset_voice(
        &self,
        model: ModelId,
        preset: &str,
        name: Option<String>,
        language: Option<String>,
    ) -> ApiResult<VoiceMeta> {
        self.added
            .lock()
            .unwrap()
            .push((model.to_string(), preset.to_string()));
        let mut v = voice("new", name.as_deref().unwrap_or("Siwis"), model);
        v.language = language.unwrap_or_else(|| "fr".into());
        Ok(v)
    }
}

struct Fx {
    _dir: tempfile::TempDir,
    studio: Arc<Fake>,
    outside: Tools,
    in_app: Tools,
    removals: Arc<RecordedRemovals>,
    deletions: Arc<RecordedDeletions>,
}

fn fx() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let studio = Arc::new(Fake {
        root: dir.path().to_path_buf(),
        added: Mutex::default(),
        assistant: Mutex::default(),
    });
    let notify: Notify = Arc::new(|_| {});
    let queue = Arc::new(CloneQueue::new(dir.path().join("q"), notify));
    let outside = Tools::new(studio.clone(), None, AgentCloneQueue::new(queue.clone()));
    let removals = Arc::new(RecordedRemovals::default());
    let deletions = Arc::new(RecordedDeletions::default());
    let in_app = outside
        .clone()
        .with_voice_deletion(deletions.clone())
        .with_model_install(Arc::new(RecordedInstalls::default()))
        .with_model_removal(removals.clone());
    Fx {
        _dir: dir,
        studio,
        outside,
        in_app,
        removals,
        deletions,
    }
}

async fn call(tools: &Tools, name: &str, args: Value) -> (bool, Value, String) {
    let r = tools
        .call(name, args.as_object().cloned())
        .await
        .expect("a known tool");
    let v = serde_json::to_value(&r).unwrap();
    let text = v["content"][0]["text"].as_str().unwrap_or("").to_string();
    (
        v["isError"].as_bool().unwrap_or(false),
        v["structuredContent"].clone(),
        text,
    )
}

#[tokio::test]
async fn qwen_install_by_family_waits_for_approval_of_the_exact_checkpoint() {
    let f = fx();
    for name in ["Qwen3-TTS", "Qwen 3 TTS", "Qwen/Qwen3-TTS-12Hz-0.6B-Base"] {
        let (err, v, text) =
            call(&f.in_app, "request_model_install", json!({"model_id":name})).await;
        assert!(!err, "{text}");
        assert_eq!(v["model_id"], QWEN.as_str());
        assert_eq!(v["state"], "pending");
        assert_eq!(v["already_installed"], false);
        assert_eq!(v["use_it"], true);
    }
    let (err, _, _) = call(
        &f.in_app,
        "request_model_install",
        json!({"model_id":"Qwen3-TTS-1.7B-CustomVoice"}),
    )
    .await;
    assert!(err);
}

#[tokio::test]
async fn every_manifest_model_is_listed_with_its_capabilities() {
    let f = fx();
    let (err, v, text) = call(&f.outside, "list_models", json!({})).await;
    assert!(!err, "{text}");
    let ids: Vec<&str> = v["voice_models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "omnivoice",
            "zonos3-mini",
            "chatterbox-mtl",
            "voxtral-tts",
            "ming-3.0-tts-0.5b",
            "breeze-tts-2",
            "fish-audio-s2-pro",
            "magpie-tts-357m",
            "phonon-31m-en",
            "voxcpm2",
            "qwen3-tts-audiocpp",
            "kokoro",
            "pocket-tts"
        ]
    );
    let x = &v["voice_models"][3];
    assert_eq!(
        (x["clones"].as_bool(), x["preset_voices"].as_u64()),
        (Some(false), Some(20))
    );
    // The same engine kind runs entries that clone, with or without the
    // reference's text.
    let (ming, breeze) = (&v["voice_models"][4], &v["voice_models"][5]);
    assert_eq!(
        (ming["clones"].as_bool(), breeze["clones"].as_bool()),
        (Some(true), Some(true))
    );
    // Entries with ready-made voices only, run by the same kind.
    assert_eq!(v["voice_models"][6]["clones"].as_bool(), Some(true));
    let (magpie, phonon) = (&v["voice_models"][7], &v["voice_models"][8]);
    assert_eq!(
        (magpie["clones"].as_bool(), magpie["preset_voices"].as_u64()),
        (Some(false), Some(21))
    );
    assert_eq!(
        (phonon["clones"].as_bool(), phonon["preset_voices"].as_u64()),
        (Some(false), Some(1))
    );
    // Cloning entries whose ready-made voices are the shipped recordings:
    // a woman and a man per language that has them.
    let vox = &v["voice_models"][9];
    assert_eq!(
        (vox["id"].as_str(), vox["clones"].as_bool()),
        (Some("voxcpm2"), Some(true))
    );
    assert_eq!(vox["preset_voices"].as_u64(), Some(20));
    let qwen = &v["voice_models"][10];
    assert_eq!(
        (qwen["id"].as_str(), qwen["preset_voices"].as_u64()),
        (Some("qwen3-tts-audiocpp"), Some(18))
    );
    let k = &v["voice_models"][11];
    assert_eq!(
        (k["clones"].as_bool(), k["preset_voices"].as_u64()),
        (Some(false), Some(54))
    );
    let (err, v, text) = call(
        &f.outside,
        "describe_models",
        json!({"family": "voice", "include_available": true}),
    )
    .await;
    assert!(!err, "{text}");
    let q = v["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "qwen3-tts-audiocpp")
        .unwrap();
    assert_eq!(q["voice"]["needs_transcript"], true);
    assert_eq!(q["voice"]["licence_code"], "Apache-2.0");
    assert!(q["voice"]["family"].as_array().unwrap().len() >= 3);
    assert_eq!(q["installed"], false);
    // Voice design is stated with its source, offered or not.
    assert!(q["voice"].get("voice_design").is_none());
    let design = |id: &str| {
        v["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id)
            .unwrap()["voice"]["voice_design"]
            .clone()
    };
    assert_eq!(design("omnivoice")["offered"], true);
    let ming = design("ming-3.0-tts-0.5b");
    assert_eq!(
        (ming["offered"].as_bool(), ming["verified"].as_bool()),
        (Some(false), Some(false))
    );
    assert!(ming["source"].as_str().unwrap().contains("audio.cpp"));
}

/// Install paths: for the in-app assistant (the user's own machine), never
/// for outside agents.
#[tokio::test]
async fn install_paths_only_in_app() {
    let f = fx();
    let (err, v, text) = call(&f.outside, "describe_models", json!({"model_id": "kokoro"})).await;
    assert!(!err, "{text}");
    assert_eq!(v["paths_included"], false);
    assert!(v["models"][0].get("paths").is_none());
    assert!(!text.contains("python-envs"), "{text}");
    assert!(
        text.contains("does not clone") && text.contains("1 in French (Siwis)"),
        "{text}"
    );

    let (err, v, text) = call(&f.in_app, "describe_models", json!({"model_id": "kokoro"})).await;
    assert!(!err, "{text}");
    assert_eq!(v["paths_included"], true);
    let dir = v["models"][0]["paths"]["modelDir"].as_str().unwrap();
    assert!(dir.ends_with("models/tts/kokoro"), "{dir}");
    assert!(
        text.contains("installed in") && text.contains("python-envs/kokoro"),
        "{text}"
    );
    assert!(text.contains("Apache-2.0"), "{text}");
}

/// "Which one is in use?": the assistant's own voice and its model.
#[tokio::test]
async fn describe_models_says_which_voice_model_the_assistant_uses() {
    let f = fx();
    *f.deletions.protected.lock().unwrap() = Some("siwis".into());
    let (err, v, text) = call(&f.in_app, "describe_models", json!({"family": "voice"})).await;
    assert!(!err, "{text}");
    assert_eq!(v["assistant_voice"]["model_id"], "kokoro");
    assert_eq!(v["assistant_voice"]["model_loaded"], true);
    assert!(text.contains("\"Siwis\" of Kokoro, loaded now"), "{text}");
}

#[tokio::test]
async fn the_tools_that_change_things_are_in_app_only() {
    let f = fx();
    let outside: Vec<String> = f.outside.specs().into_iter().map(|s| s.name).collect();
    for n in [
        "request_model_removal",
        "add_preset_voice",
        "preview_preset_voice",
        "load_tts_model",
    ] {
        assert!(!outside.iter().any(|o| o == n), "{n} offered outside");
        assert!(
            f.outside
                .call(n, json!({}).as_object().cloned())
                .await
                .is_err(),
            "{n} dispatched outside"
        );
    }
    assert!(outside.iter().any(|o| o == "list_preset_voices"));
    let inside: Vec<String> = f.in_app.specs().into_iter().map(|s| s.name).collect();
    for n in [
        "request_model_removal",
        "add_preset_voice",
        "load_tts_model",
    ] {
        assert!(inside.iter().any(|o| o == n), "{n}");
    }
}

#[tokio::test]
async fn presets_are_listed_and_added_without_consent() {
    let f = fx();
    let (err, v, text) = call(
        &f.outside,
        "list_preset_voices",
        json!({"model_id": "kokoro", "language": "fr"}),
    )
    .await;
    assert!(!err, "{text}");
    assert_eq!(v["presets"].as_array().unwrap().len(), 1);
    assert_eq!(v["presets"][0]["id"], "ff_siwis");
    assert_eq!(v["presets"][0]["voice_id"], "siwis", "already added");
    assert_eq!(v["scene"]["type"], "list");
    let stage = cs_server::stage::Stage::new("fr");
    stage
        .show(
            &v["scene"],
            Some("Voix"),
            cs_server::stage::scene::Allow::Blocks,
        )
        .expect("a valid scene");
    // Every language: the preset the assistant speaks with first (it is not
    // first in the manifest), marked; the others in the manifest's order.
    *f.studio.assistant.lock().unwrap() = Some("heart".into());
    let (err, v, text) = call(
        &f.outside,
        "list_preset_voices",
        json!({"model_id": "kokoro"}),
    )
    .await;
    assert!(!err, "{text}");
    assert!(text.contains("the one in use first"), "{text}");
    let presets = v["presets"].as_array().unwrap();
    assert!(presets.len() > 2);
    assert_eq!(presets[0]["id"], "af_heart");
    assert_eq!(presets[0]["is_assistant_voice"], true);
    let manifest: Vec<&str> = cs_engine::tts_models::manifest("kokoro")
        .unwrap()
        .presets
        .iter()
        .map(|p| p.id.as_str())
        .filter(|id| *id != "af_heart")
        .collect();
    let rest: Vec<&str> = presets[1..]
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(rest, manifest);
    assert_ne!(
        cs_engine::tts_models::manifest("kokoro").unwrap().presets[0].id,
        "af_heart"
    );
    assert_eq!(v["scene"]["props"]["items"][0]["current"], "assistant");
    // A model without presets, an unknown preset, a model not installed.
    let (err, _, text) = call(
        &f.outside,
        "list_preset_voices",
        json!({"model_id": "omnivoice"}),
    )
    .await;
    assert!(err && text.contains("no preset voices"), "{text}");
    let (err, _, text) = call(
        &f.in_app,
        "add_preset_voice",
        json!({"model_id": "kokoro", "preset_id": "zz_nobody"}),
    )
    .await;
    assert!(err && text.contains("No such preset"), "{text}");
    let (err, v, text) = call(
        &f.in_app,
        "add_preset_voice",
        json!({"model_id": "kokoro", "preset_id": "af_heart", "name": "Heart"}),
    )
    .await;
    assert!(!err, "{text}");
    assert_eq!(v["model"], "kokoro");
    assert!(text.contains("assistant.voice"), "{text}");
    assert_eq!(
        f.studio.added.lock().unwrap().clone(),
        vec![("kokoro".to_string(), "af_heart".to_string())]
    );
    // Chatterbox clones and has ready-made voices as presets: the built-in
    // one and a woman and a man in ten languages.
    let (err, v, _) = call(
        &f.outside,
        "list_preset_voices",
        json!({"model_id": "chatterbox-mtl"}),
    )
    .await;
    assert!(!err && v["clones"] == true && v["total"] == 21, "{v}");
}

/// Removal: only a request; never a built-in model, never the model of the
/// assistant's own voice; the voices that use it are listed and kept.
#[tokio::test]
async fn model_removal_is_only_a_request_with_its_rules() {
    let f = fx();
    let (err, _, text) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": "omnivoice"}),
    )
    .await;
    assert!(err && text.contains("built into"), "{text}");
    let (err, _, text) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": "qwen3-tts-base-0.6b"}),
    )
    .await;
    // A model removed from the catalogue (`RETIRED`) is one no tool names.
    assert!(err && text.contains("No voice model"), "{text}");
    let (err, _, text) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": "https://example.com/x"}),
    )
    .await;
    assert!(err && text.contains("No voice model"), "{text}");
    *f.removals.protected.lock().unwrap() = Some("siwis".into());
    let (err, _, text) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": "kokoro"}),
    )
    .await;
    assert!(
        err && text.contains("forbidden") && text.contains("Siwis"),
        "{text}"
    );
    assert!(f.removals.filed.lock().unwrap().is_empty());

    *f.removals.protected.lock().unwrap() = Some("john".into());
    let (err, v, text) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": "kokoro"}),
    )
    .await;
    assert!(!err, "{text}");
    assert_eq!(v["state"], "pending");
    assert_eq!(v["voices_kept"], json!(["Siwis", "Heart"]));
    assert_eq!(
        v["bytes"], 553_719_767u64,
        "files and environment on disk now"
    );
    let filed = f.removals.filed.lock().unwrap().clone();
    assert_eq!(filed.len(), 1);
    assert_eq!(filed[0].id, "kokoro");
    let (err, _, _) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": "pocket-tts"}),
    )
    .await;
    assert!(
        !err,
        "no voice uses it: filed too (the recorder has no busy rule)"
    );
    // Chatterbox is run by a native server kind: not removable this way.
    let (err, _, _) = call(
        &f.in_app,
        "request_model_removal",
        json!({"model_id": CHATTERBOX.as_str()}),
    )
    .await;
    assert!(err);
}

/// Cloning with a model that does not clone is refused before anything is
/// queued.
#[tokio::test]
async fn kokoro_cannot_be_asked_to_clone() {
    let f = fx();
    let (err, _, text) = call(
        &f.outside,
        "request_voice_clone",
        json!({"audio_path": "/tmp/x.wav", "name": "A", "language": "fr", "model": "kokoro"}),
    )
    .await;
    assert!(err && text.contains("does not clone"), "{text}");
}

// ------------------------------------------------- propose_model_entry

const ENTRY_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn fake_hub() -> cs_engine::entry_proposal::FakeResolver {
    cs_engine::entry_proposal::FakeResolver::default().with_repo(
        "someone/pocket-tts-fr",
        "cc-by-4.0",
        &[("fr/model.safetensors", 219_000_000, Some(ENTRY_SHA))],
    )
}

fn proposal() -> Value {
    json!({
        "id": "pocket-tts-fr-community",
        "name": "Pocket TTS French (community)",
        "description": "A community fine-tune of Pocket TTS's French model.",
        "engine": "python-host",
        "adapter": "pocket-tts",
        "languages": ["fr"],
        "presets": [{"id": "fr-a", "name": "A", "language": "fr"}],
        "files": [{"repo": "someone/pocket-tts-fr", "repo_path": "fr/model.safetensors",
                   "language": "fr", "size": 5, "sha256": "00"}]
    })
}

/// The in-app assistant may propose an entry: it becomes a pending request
/// built from the Hub's facts (the model's size and hash ignored), saved
/// nowhere. Outside agents never get the tool.
#[tokio::test]
async fn a_proposed_entry_is_only_a_pending_request_built_from_the_hub() {
    use cs_server::model_entry::RecordedEntries;
    let f = fx();
    let host = Arc::new(RecordedEntries::new(fake_hub()));
    let outside = f.outside.clone().with_model_entries(host.clone());
    assert!(
        !outside
            .specs()
            .iter()
            .any(|s| s.name == "propose_model_entry")
    );
    assert!(
        outside
            .call("propose_model_entry", proposal().as_object().cloned())
            .await
            .is_err()
    );
    assert!(
        !f.in_app
            .specs()
            .iter()
            .any(|s| s.name == "propose_model_entry")
    );
    let in_app = f.in_app.clone().with_model_entries(host.clone());
    assert!(
        in_app
            .specs()
            .iter()
            .any(|s| s.name == "propose_model_entry")
    );

    let (err, v, text) = call(&in_app, "propose_model_entry", proposal()).await;
    assert!(!err, "{text}");
    assert_eq!(v["state"], "pending");
    assert_eq!(v["download_bytes"], 219_000_000);
    assert_eq!(v["weights_licence"], "cc-by-4.0");
    assert!(text.contains("nothing is saved"), "{text}");
    let filed = host.filed.lock().unwrap().clone();
    assert_eq!(filed.len(), 1);
    assert!(filed[0].text.contains(ENTRY_SHA));
    assert!(!filed[0].text.contains("\"00\""));
    // Nothing joined the catalogue: only the user's click does that.
    assert!("pocket-tts-fr-community".parse::<ModelId>().is_err());
}

/// Anything that is not configuration of a shipped adapter is refused
/// plainly, as an architecture this version cannot run.
#[tokio::test]
async fn a_new_architecture_or_code_is_refused_plainly() {
    use cs_server::model_entry::RecordedEntries;
    let f = fx();
    let host = Arc::new(RecordedEntries::new(fake_hub()));
    let in_app = f.in_app.clone().with_model_entries(host.clone());
    let with = |key: &str, value: Value| {
        let mut p = proposal();
        p[key] = value;
        p
    };
    for p in [
        with("engine", json!("vllm")),
        with("engine", json!("omnivoice-sidecar")),
        with("adapter", json!("vibevoice")),
        with("requirements", json!(["torch==2.9"])),
        with("script", json!("pip install x")),
    ]
    .into_iter()
    .enumerate()
    {
        // One request each: the per-request limit is not what is tested.
        *host.turn.lock().unwrap() = Some(format!("t{}", p.0));
        let (err, _, text) = call(&in_app, "propose_model_entry", p.1).await;
        assert!(err && text.contains("cannot run"), "{text}");
        assert!(text.contains("not supported by this version"), "{text}");
    }
    *host.turn.lock().unwrap() = Some("last".into());
    let mut p = proposal();
    p["files"][0]["repo_path"] = json!("fr/model.pt");
    let (err, _, text) = call(&in_app, "propose_model_entry", p).await;
    assert!(err && text.contains("not a plain data file"), "{text}");
    assert!(host.filed.lock().unwrap().is_empty());
}

/// Only in a user's request, and a few times.
#[tokio::test]
async fn proposals_need_a_turn_and_are_limited() {
    use cs_server::model_entry::{PER_TURN, RecordedEntries};
    let f = fx();
    let host = Arc::new(RecordedEntries::new(fake_hub()));
    let in_app = f.in_app.clone().with_model_entries(host.clone());
    *host.turn.lock().unwrap() = None;
    let (err, _, text) = call(&in_app, "propose_model_entry", proposal()).await;
    assert!(err && text.contains("user's own request"), "{text}");
    *host.turn.lock().unwrap() = Some("t".into());
    for _ in 0..PER_TURN {
        call(&in_app, "propose_model_entry", proposal()).await;
    }
    let (err, _, text) = call(&in_app, "propose_model_entry", proposal()).await;
    assert!(err && text.contains("per request"), "{text}");
}

/// What clones and generations took, per model: in-app only, filtered by
/// model, voice, kind and date, a scene in the user's language, nothing
/// of the text.
#[tokio::test]
async fn timing_stats_are_read_only_and_in_app_only() {
    let f = fx();
    let outside: Vec<String> = f.outside.specs().into_iter().map(|s| s.name).collect();
    assert!(!outside.iter().any(|o| o == "timing_stats"));
    assert!(f.outside.call("timing_stats", None).await.is_err());

    let (err, v, text) = call(&f.in_app, "timing_stats", json!({})).await;
    assert!(!err, "{text}");
    assert_eq!(v["records"], 4);
    let rows = v["rows"].as_array().unwrap();
    // The most recently used first.
    assert_eq!(
        rows.iter()
            .map(|r| format!(
                "{}/{}",
                r["model"].as_str().unwrap(),
                r["kind"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        ["kokoro/generate", "omnivoice/generate", "omnivoice/clone"]
    );
    assert_eq!(rows[1]["count"], 2);
    assert_eq!(rows[1]["mean_secs"], 5.0);
    assert_eq!(rows[1]["rtf"], 1.67);
    assert_eq!(rows[2]["rtf"], Value::Null);
    let scene = v["scene"].to_string();
    assert!(scene.contains("OmniVoice · générations"), "{scene}");
    assert!(scene.contains("médiane 4,0 s"), "{scene}");

    // Filters: a voice by name, a kind, a date.
    let (_, v, _) = call(
        &f.in_app,
        "timing_stats",
        json!({"voice": "John", "kind": "generate", "since": "2026-01-01"}),
    )
    .await;
    assert_eq!(v["records"], 1, "{v}");
    let (_, v, _) = call(&f.in_app, "timing_stats", json!({"model": "Kokoro"})).await;
    assert_eq!(v["rows"].as_array().unwrap().len(), 1);
    for bad in [
        json!({"kind": "speak"}),
        json!({"since": "last week"}),
        json!({"model": "nothing"}),
        json!({"voice": "Nobody"}),
    ] {
        let (err, _, text) = call(&f.in_app, "timing_stats", bad.clone()).await;
        assert!(err, "{bad}: {text}");
    }
    // Nothing matches: said, with an empty scene.
    let (err, v, text) = call(&f.in_app, "timing_stats", json!({"since": "2030-01-01"})).await;
    assert!(!err && v["records"] == 0, "{text}");
    assert!(v["scene"].to_string().contains("Rien n"), "{v}");
}
