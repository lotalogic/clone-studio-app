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
use crate::zonos::conditions::{RATE_SEND_MAX, RATE_SEND_MAX_SHORT};

fn script(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name)
}

pub(crate) fn fake_config(dir: &Path) -> ZonosConfig {
    let rt = super::super::Runtime::new(dir.join("runtime"));
    let mut c = ZonosConfig::new(&rt, &dir.join("model"));
    c.server_program = crate::testutil::fake_program(&script("fake_zonos_server.py"));
    c.encoder_program = crate::testutil::fake_program(&script("fake_spk_encoder.py"));
    c.start_timeout = Duration::from_secs(20);
    c.log = Arc::new(|_| {});
    // Windows: the fake runs under a batch file; tracking gives the server
    // its job, so Python dies with it.
    if cfg!(windows) {
        c.registry = Some(Arc::new(crate::children::ChildRegistry::in_data_dir(dir)));
    }
    c
}

fn write_wav(path: &Path, rate: u32, secs: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..(rate as f32 * secs) as usize {
        w.write_sample(((i as f32 * 0.05).sin() * 10000.0) as i16)
            .unwrap();
    }
    w.finalize().unwrap();
}

use crate::testutil::alive;

async fn wait_dead(pid: u32) -> bool {
    for _ in 0..100 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

struct Voice {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    profile: PathBuf,
}

async fn cloned(s: &ZonosServer) -> Voice {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().to_path_buf();
    let wav = dir.join("ref.wav");
    write_wav(&wav, 24_000, 2.0);
    let profile = dir.join("voice.npy");
    let req = CreateVoiceRequest {
        language: "fr".into(),
        ref_wav: wav,
        ref_text: String::new(),
        profile_path: profile.clone(),
    };
    let info = s.create_voice(&req, &|_| {}).await.unwrap();
    assert!((info.ref_secs - 2.0).abs() < 1e-3);
    Voice {
        _tmp: tmp,
        dir,
        profile,
    }
}

fn gen_req(v: &Voice, text: &str) -> GenerateRequest {
    GenerateRequest {
        text: text.into(),
        language: Some("fr".into()),
        profile_path: v.profile.clone(),
        output_wav: v.dir.join("out.wav"),
        options: Default::default(),
        conditions: None,
        params: Default::default(),
    }
}

#[test]
fn request_body() {
    let b = generate_body("Il est 18 h.", Some("fr_fr"), b"\x93NUMPY", None);
    assert_eq!(
        b,
        json!({
            "text": "Il est 18 h.",
            "language": "fr_fr",
            "speaker_mode": "embedding",
            "speaker_embedding_base64": "k05VTVBZ",
            "speaker_cfg_scale": 2.0,
            "temperature": 0.9,
            "stream": false,
            "format": "wav",
        })
    );
    assert!(
        generate_body("x", None, b"", None)
            .get("language")
            .is_none()
    );
    // Measured conditions: only the speaking rate is sent, clamped.
    let measured = ReferenceConditions {
        speaking_rate: Some(17.389),
        fmax_hz: Some(15_924.0),
        loudness_lufs: Some(-16.25),
    };
    let long = "Je lance le téléchargement, cela prendra quelques minutes.";
    let with = generate_body(long, Some("fr_fr"), b"", Some(&measured));
    assert_eq!(with["condition_values"], json!({"speaking_rate": 17.389}));
    // A short text is asked slower (ZONOS ends it early otherwise).
    assert_eq!(
        generate_body("C'est fait.", Some("fr_fr"), b"", Some(&measured))["condition_values"],
        json!({"speaking_rate": RATE_SEND_MAX_SHORT})
    );
    assert_eq!(with["speaker_cfg_scale"], json!(2.0));
    let fast = ReferenceConditions {
        speaking_rate: Some(31.0),
        ..measured
    };
    assert_eq!(
        generate_body(long, None, b"", Some(&fast))["condition_values"],
        json!({"speaking_rate": RATE_SEND_MAX})
    );
    // Nothing trusted: the request of a voice without measurements.
    let unknown = ReferenceConditions {
        speaking_rate: None,
        ..measured
    };
    assert_eq!(
        generate_body("x", None, b"", Some(&unknown)),
        generate_body("x", None, b"", None)
    );
}

#[test]
fn http_errors_are_mapped() {
    let kind_msg = |e: EngineError| match e {
        EngineError::Sidecar { kind, message } => (kind, message),
        e => panic!("{e:?}"),
    };
    assert_eq!(
        kind_msg(http_error(
            400,
            br#"{"detail":"TTS input len 3000 exceeds 2000"}"#
        )),
        (
            "bad_request".into(),
            "TTS input len 3000 exceeds 2000".into()
        )
    );
    let (k, m) = kind_msg(http_error(
        422,
        br#"{"detail":[{"loc":["body","seed"],"msg":"too big","type":"x"},{"msg":"other"}]}"#,
    ));
    assert_eq!(k, "invalid_request");
    assert_eq!(m, "Invalid request: body.seed: too big; other");
    assert_eq!(
        kind_msg(http_error(403, b"Access denied")).0,
        "access_denied"
    );
    let (k, m) = kind_msg(http_error(500, b"boom"));
    assert_eq!(
        (k.as_str(), m.as_str()),
        ("server_error", "The voice engine failed: boom")
    );
    assert_eq!(kind_msg(http_error(404, b"")).0, "http_error");
}

#[test]
fn tokens_differ() {
    let (a, b) = (random_token(), random_token());
    assert_eq!(a.len(), 32);
    assert_ne!(a, b);
}

#[tokio::test]
async fn clones_starts_lazily_generates_and_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let s = ZonosServer::new(fake_config(tmp.path()));
    let v = cloned(&s).await;
    // Cloning runs the encoder only.
    assert_eq!(s.pid().await, None);
    assert!(audio::check_embedding(&std::fs::read(&v.profile).unwrap()).is_ok());
    let leftovers: Vec<_> = std::fs::read_dir(&v.dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("reference"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let stages = Mutex::new(Vec::new());
    let cb = |p: VoiceProgress| stages.lock().unwrap().push(p.stage);
    let info = s.generate(&gen_req(&v, "Bonjour"), &cb).await.unwrap();
    assert_eq!(info.sample_rate, 44_100);
    assert!((info.duration_secs - 0.5).abs() < 1e-3);
    assert_eq!(info.model, ModelId::Zonos3Mini);
    let out = audio::read_wav(&v.dir.join("out.wav")).unwrap();
    assert_eq!(out.rate, 44_100);
    s.generate(&gen_req(&v, "Encore"), &cb).await.unwrap();
    assert_eq!(s.starts().await, 1);
    assert_eq!(
        stages.lock().unwrap().clone(),
        vec![
            VoiceStage::StartingEngine,
            VoiceStage::Generating,
            VoiceStage::Generating
        ]
    );

    // The request the server got.
    let pid = s.pid().await.unwrap();
    let last: Value = {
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
    };
    assert_eq!(last["language"], "fr_fr");
    assert_eq!(last["speaker_mode"], "embedding");
    let emb = base64::engine::general_purpose::STANDARD
        .decode(last["speaker_embedding_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(emb, std::fs::read(&v.profile).unwrap());

    s.unload().await.unwrap();
    assert!(wait_dead(pid).await);
    assert_eq!(s.pid().await, None);
    // Next request starts it again.
    s.generate(&gen_req(&v, "x"), &|_| {}).await.unwrap();
    assert_eq!(s.starts().await, 2);
    let pid = s.pid().await.unwrap();
    drop(s);
    assert!(wait_dead(pid).await, "server {pid} survived drop");
}

#[tokio::test]
async fn server_errors_crashes_and_restarts() {
    let tmp = tempfile::tempdir().unwrap();
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let l2 = logs.clone();
    let mut c = fake_config(tmp.path());
    c.log = Arc::new(move |l| l2.lock().unwrap().push(l.to_string()));
    let s = ZonosServer::new(c);
    let v = cloned(&s).await;
    let err = s.generate(&gen_req(&v, "fail"), &|_| {}).await.unwrap_err();
    assert!(
        matches!(&err, EngineError::Sidecar { kind, message } if kind == "bad_request" && message == "requested failure"),
        "{err:?}"
    );
    let err = s
        .generate(&gen_req(&v, "invalid"), &|_| {})
        .await
        .unwrap_err();
    assert!(err.to_string().contains("speaker_mode"), "{err}");
    assert!(!v.dir.join("out.wav").exists(), "no output on error");
    let pid1 = s.pid().await.unwrap();
    assert_eq!(s.starts().await, 1);

    let err = s
        .generate(&gen_req(&v, "crash"), &|_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, EngineError::SidecarCrashed(_)), "{err:?}");
    assert!(err.to_string().contains("simulated crash"), "{err}");
    assert_eq!(s.pid().await, None);
    s.generate(&gen_req(&v, "ok"), &|_| {}).await.unwrap();
    assert_ne!(s.pid().await.unwrap(), pid1);
    assert_eq!(s.starts().await, 2);

    // Killed behind our back: noticed and restarted.
    let pid2 = s.pid().await.unwrap();
    crate::testutil::kill(pid2);
    // A zombie until reaped, so `kill -0` cannot tell; give it a moment.
    tokio::time::sleep(Duration::from_millis(300)).await;
    s.generate(&gen_req(&v, "ok"), &|_| {}).await.unwrap();
    assert_eq!(s.starts().await, 3);
    assert!(logs.lock().unwrap().iter().any(|l| l.contains("listening")));
    s.shutdown().await;
}

#[tokio::test]
async fn requests_are_serialised_and_time_out() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = fake_config(tmp.path());
    c.request_timeout = Duration::from_millis(1500);
    let s = Arc::new(ZonosServer::new(c));
    let v = Arc::new(cloned(&s).await);
    s.start(&|_| {}).await.unwrap();
    let t0 = Instant::now();
    let mut tasks = Vec::new();
    for _ in 0..3 {
        let (s, v) = (s.clone(), v.clone());
        tasks.push(tokio::spawn(async move {
            s.generate(&gen_req(&v, "quick"), &|_| {}).await
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert!(t0.elapsed() < Duration::from_secs(5));
    let pid = s.pid().await.unwrap();
    let err = s.generate(&gen_req(&v, "slow"), &|_| {}).await.unwrap_err();
    assert!(
        matches!(&err, EngineError::Sidecar { kind, .. } if kind == "timeout"),
        "{err:?}"
    );
    assert!(wait_dead(pid).await, "a stuck server is killed");
    s.generate(&gen_req(&v, "ok"), &|_| {}).await.unwrap();
}

#[tokio::test]
async fn start_and_clone_failures_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let mut c = fake_config(tmp.path());
    c.server_program = tmp.path().join("missing-server");
    let err = ZonosServer::new(c).start(&|_| {}).await.unwrap_err();
    assert!(matches!(err, EngineError::SidecarStart(_)), "{err:?}");

    let mut c = fake_config(tmp.path());
    c.env.push(("FAKE_DIE_AT_START".into(), "1".into()));
    let err = ZonosServer::new(c).start(&|_| {}).await.unwrap_err();
    assert!(err.to_string().contains("cannot open backbone"), "{err}");

    let mut c = fake_config(tmp.path());
    c.env.push(("FAKE_SLOW_START".into(), "5".into()));
    c.start_timeout = Duration::from_millis(500);
    let err = ZonosServer::new(c).start(&|_| {}).await.unwrap_err();
    assert!(err.to_string().contains("no answer"), "{err}");

    let wav = tmp.path().join("ref.wav");
    write_wav(&wav, 16_000, 1.0);
    let req = CreateVoiceRequest {
        language: "fr".into(),
        ref_wav: wav,
        ref_text: String::new(),
        profile_path: tmp.path().join("voice.npy"),
    };
    let mut c = fake_config(tmp.path());
    c.env.push(("FAKE_ENCODER_FAIL".into(), "1".into()));
    let err = ZonosServer::new(c)
        .create_voice(&req, &|_| {})
        .await
        .unwrap_err();
    assert!(
        matches!(&err, EngineError::Sidecar { kind, message } if kind == "clone_failed" && message.contains("cannot load model")),
        "{err:?}"
    );
    let mut c = fake_config(tmp.path());
    c.env.push(("FAKE_ENCODER_GARBAGE".into(), "1".into()));
    let err = ZonosServer::new(c)
        .create_voice(&req, &|_| {})
        .await
        .unwrap_err();
    assert!(matches!(err, EngineError::Protocol(_)), "{err:?}");
    assert!(!req.profile_path.exists());

    let mut c = fake_config(tmp.path());
    c.prepare = Some(Arc::new(|| {
        Box::pin(async { Err(EngineError::ModelNotInstalled(ModelId::Zonos3Mini)) })
    }));
    let s = ZonosServer::new(c);
    assert!(matches!(
        s.create_voice(&req, &|_| {}).await,
        Err(EngineError::ModelNotInstalled(_))
    ));
    assert!(matches!(
        s.start(&|_| {}).await,
        Err(EngineError::ModelNotInstalled(_))
    ));
}
