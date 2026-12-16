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

use super::*;

fn script(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name)
}

pub(crate) fn fake_config(dir: &Path) -> ChatterboxConfig {
    let rt = crate::zonos::Runtime::for_spec(&crate::chatterbox::RUNTIME, dir, None);
    let mut c = ChatterboxConfig::new(&rt, dir.join("t3.gguf"), dir.join("s3gen.gguf"));
    c.server_program = crate::testutil::fake_program(&script("fake_chatterbox_server.py"));
    c.start_timeout = Duration::from_secs(20);
    c.log = Arc::new(|_| {});
    // Windows: the fake runs under a batch file; tracking gives the server
    // its job, so Python dies with it.
    if cfg!(windows) {
        c.registry = Some(Arc::new(crate::children::ChildRegistry::in_data_dir(dir)));
    }
    c
}

fn write_wav(path: &Path, channels: u16, secs: f32) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..(16_000.0 * secs) as usize * channels as usize {
        w.write_sample(((i as f32 * 0.05).sin() * 10000.0) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
}

fn gen_req(dir: &Path, profile: &Path, text: &str) -> GenerateRequest {
    GenerateRequest {
        text: text.into(),
        language: Some("fr".into()),
        profile_path: profile.to_path_buf(),
        output_wav: dir.join("out.wav"),
        options: Default::default(),
        conditions: None,
        params: Default::default(),
    }
}

async fn last(s: &ChatterboxServer) -> Value {
    let st = s.inner.lock().await;
    let p = st.proc.as_ref().unwrap();
    s.client
        .get(format!("{}/last", p.base_url))
        .bearer_auth(&p.token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[test]
fn request_body() {
    let mut params = serde_json::Map::new();
    params.insert("exaggeration".into(), json!(0.7));
    assert_eq!(
        generate_body("Il est 18 h.", Some("fr"), Some("/v/voice.cbv"), &params),
        json!({
            "text": "Il est 18 h.",
            "language": "fr",
            "voice_file": "/v/voice.cbv",
            "exaggeration": 0.7,
        })
    );
    // The voice embedded in the model files: no voice at all.
    assert_eq!(
        generate_body("x", None, None, &Default::default()),
        json!({"text": "x"})
    );
}

#[tokio::test]
async fn clones_generates_and_restarts_after_a_crash() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let s = ChatterboxServer::new(fake_config(dir));
    // A stereo reference: the server is handed a mono 16-bit copy, removed
    // afterwards.
    let wav = dir.join("ref.wav");
    write_wav(&wav, 2, 6.0);
    let profile = dir.join("voice.cbv");
    let info = s
        .create_voice(
            &CreateVoiceRequest {
                language: "fr".into(),
                ref_wav: wav.clone(),
                ref_text: "kept".into(),
                profile_path: profile.clone(),
            },
            &|_| {},
        )
        .await
        .unwrap();
    assert!((info.ref_secs - 6.0).abs() < 1e-3 && info.ref_text == "kept");
    assert!(profile.is_file());
    assert!(!profile.with_extension("reference-mono.wav").exists());
    assert_eq!(s.starts().await, 1);

    let mut req = gen_req(dir, &profile, "Salut");
    req.params.insert("cfg_weight".into(), json!(0.4));
    let g = s.generate(&req, &|_| {}).await.unwrap();
    assert_eq!(g.sample_rate, 24_000);
    assert!((g.duration_secs - 0.5).abs() < 0.01);
    assert_eq!(g.model, crate::chatterbox::model());
    assert!(req.output_wav.is_file());
    let sent = last(&s).await;
    assert_eq!(sent["voice_file"], json!(profile.to_str().unwrap()));
    assert_eq!(
        (&sent["language"], &sent["cfg_weight"]),
        (&json!("fr"), &json!(0.4))
    );

    // A ready-made voice's profile names no baked voice.
    let preset = dir.join("preset.cbv");
    std::fs::write(&preset, br#"{"preset":"default"}"#).unwrap();
    s.generate(&gen_req(dir, &preset, "Salut"), &|_| {})
        .await
        .unwrap();
    assert!(last(&s).await.get("voice_file").is_none());

    // A refusal keeps the server; a crash restarts it on the next request.
    let err = s
        .generate(&gen_req(dir, &profile, "fail"), &|_| {})
        .await
        .unwrap_err();
    assert!(
        matches!(&err, EngineError::Sidecar { kind, message } if kind == "bad_request" && message.contains("requested failure")),
        "{err:?}"
    );
    let pid = s.pid().await.unwrap();
    let err = s
        .generate(&gen_req(dir, &profile, "crash"), &|_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, EngineError::SidecarCrashed(_)), "{err:?}");
    s.generate(&gen_req(dir, &profile, "Salut"), &|_| {})
        .await
        .unwrap();
    assert_eq!(s.starts().await, 2);
    assert_ne!(s.pid().await, Some(pid));

    s.shutdown().await;
    assert_eq!(s.pid().await, None);
}

#[tokio::test]
async fn a_short_reference_is_refused_before_the_server_is_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let s = ChatterboxServer::new(fake_config(dir));
    let wav = dir.join("ref.wav");
    write_wav(&wav, 1, 4.0);
    let profile = dir.join("voice.cbv");
    let err = s
        .create_voice(
            &CreateVoiceRequest {
                language: "en".into(),
                ref_wav: wav,
                ref_text: String::new(),
                profile_path: profile.clone(),
            },
            &|_| {},
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&err, EngineError::Sidecar { kind, .. } if kind == "reference_too_short"),
        "{err:?}"
    );
    assert!(!profile.exists() && s.starts().await == 0);
}

#[tokio::test]
async fn a_server_that_dies_at_start_reports_its_output() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = fake_config(tmp.path());
    c.env.push(("FAKE_DIE_AT_START".into(), "1".into()));
    let s = ChatterboxServer::new(c);
    let err = s.start(&|_| {}).await.unwrap_err();
    assert!(
        matches!(&err, EngineError::SidecarStart(m) if m.contains("failed to load T3")),
        "{err:?}"
    );
}

/// A server without its Japanese dictionary says so in the log, once per
/// start; one that has it says nothing.
#[tokio::test]
async fn a_missing_japanese_dictionary_is_logged() {
    assert_eq!(japanese_kanji(&json!({"japanese_kanji": true})), Some(true));
    assert_eq!(
        japanese_kanji(&json!({"japanese_kanji": false})),
        Some(false)
    );
    assert_eq!(japanese_kanji(&json!({"variant": "t3_mtl"})), None);
    for (no_dict, said) in [(true, 1), (false, 0)] {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = fake_config(tmp.path());
        if no_dict {
            c.env.push(("FAKE_NO_JA_DICT".into(), "1".into()));
        }
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = lines.clone();
        c.log = Arc::new(move |l| sink.lock().unwrap().push(l.to_string()));
        let s = ChatterboxServer::new(c);
        s.start(&|_| {}).await.unwrap();
        s.shutdown().await;
        let n = lines
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains("Japanese dictionary"))
            .count();
        assert_eq!(n, said, "no dictionary: {no_dict}");
    }
}
