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
use crate::sidecar::DevicePreference;
use crate::tts::{CreateVoiceRequest, GenerateRequest, TtsEngine};
use std::sync::Arc;

#[test]
fn shipped_manifests_are_valid() {
    assert_eq!(
        manifests().count(),
        SHIPPED.len(),
        "a shipped manifest failed to parse"
    );
    for (s, m) in SHIPPED.iter().zip(manifests()) {
        assert_eq!(s.dir, m.id, "the folder is named after the id");
        // The project pins what the manifest says, and is locked.
        assert!(
            s.pyproject.contains(&format!(
                "requires-python = \"{}\"",
                m.python.as_ref().unwrap().range
            )),
            "{}: python.range must equal requires-python",
            m.id
        );
        assert!(s.lock.contains(&format!(
            "requires-python = \"{}\"",
            m.python.as_ref().unwrap().range
        )));
        assert!(
            s.lock.starts_with("version = 1\nrevision = 3"),
            "{}: uv.lock",
            m.id
        );
        for f in ["def load(", "def create_voice(", "def generate("] {
            assert!(s.adapter.contains(f), "{}: adapter lacks {f}", m.id);
        }
        // Nothing in an adapter may reach the network on its own.
        for bad in [
            "snapshot_download(",
            "from_pretrained(\"",
            "urllib",
            "requests.",
        ] {
            assert!(!s.adapter.contains(bad), "{}: adapter uses {bad}", m.id);
        }
        assert!(m.install_bytes() > m.download_bytes());
        if m.capabilities.clones {
            assert!(m.capabilities.reference_secs.is_some(), "{}", m.id);
        }
    }
    assert!(HOST_PY.contains("PROTOCOL_VERSION = 1"));
    assert!(HOST_PY.contains("socket.create_connection = _refuse"));
}

#[test]
fn the_three_models_are_what_the_user_asked_for() {
    let k = manifest("kokoro").unwrap();
    assert!(!k.capabilities.clones && k.speaks("fr"));
    let siwis = k.preset("ff_siwis").unwrap();
    assert_eq!(
        (siwis.language.as_str(), siwis.gender.as_deref()),
        ("fr", Some("female"))
    );
    // Chatterbox is run by its native server: an entry, not a manifest.
    assert!(manifest("chatterbox-mtl").is_none());
    let c = entry("chatterbox-mtl").unwrap();
    assert_eq!(c.engine, EngineKind::ChatterboxServer);
    assert!(c.capabilities.clones && !c.capabilities.watermark && c.speaks("fr"));
    // The languages the native tokenizer refuses are not offered; Japanese
    // is, since the release's runtime reads kanji through its dictionary.
    assert!(c.speaks("ja") && !c.speaks("he") && !c.speaks("ru"));
    assert_eq!(c.files.len(), 2);
    assert_eq!(c.residency, ResidencyClass::LikeOmnivoice);
    // Qwen3-TTS is run by audio.cpp's server: an entry, not a manifest.
    assert!(manifest("qwen3-tts-audiocpp").is_none());
    let q = entry("qwen3-tts-audiocpp").unwrap();
    assert!(q.capabilities.clones && q.capabilities.needs_transcript && q.speaks("fr"));
}

const BASE: &str = r#"
id = "test-model"
name = "Test"
description = "A test model."
upstream = ["https://example.com/model"]
engine_tag = "test-1"
profile_file = "voice.bin"
sample_rate = 24000
residency = "light"
devices = ["cpu"]
python = { range = ">=3.10", managed = "3.12" }
[license]
code = "MIT"
code_url = "https://example.com/LICENSE"
weights = "MIT"
weights_url = "https://example.com/card"
commercial_use = true
[capabilities]
clones = true
needs_transcript = false
reference_secs = [3.0, 10.0]
languages = ["fr"]
streaming = false
speed = false
[[files]]
path = "a.bin"
url = "https://example.com/a.bin"
size = 3
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
[memory]
source = "estimated"
max_bytes = 1000
note = "a rule long enough to say how it was estimated"
[environment]
estimate_bytes = 10
note = "about"
"#;

#[test]
fn validation_refuses_incomplete_manifests() {
    Manifest::parse(BASE).expect("the base is valid");
    let broken = [
        (
            "weights_url = \"https://example.com/card\"",
            "weights_url = \"\"",
        ),
        ("code = \"MIT\"\n", "code = \"\"\n"),
        ("size = 3", "size = 0"),
        (
            "sha256 = \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"",
            "sha256 = \"\"",
        ),
        ("source = \"estimated\"", "source = \"guess\""),
        (
            "note = \"a rule long enough to say how it was estimated\"",
            "note = \"x\"",
        ),
        (
            "url = \"https://example.com/a.bin\"",
            "url = \"http://example.com/a.bin\"",
        ),
        ("path = \"a.bin\"", "path = \"../a.bin\""),
        ("clones = true", "clones = false"),
        ("id = \"test-model\"", "id = \"omnivoice\""),
        ("devices = [\"cpu\"]", "devices = [\"gpu\"]"),
    ];
    for (from, to) in broken {
        let t = BASE.replacen(from, to, 1);
        assert_ne!(t, BASE, "{from}");
        assert!(Manifest::parse(&t).is_err(), "accepted with {to}");
    }
    // No unknown keys: a typo is an error, not a silent default.
    assert!(Manifest::parse(&format!("{BASE}\n[extra]\nx = 1")).is_err());
    let no_licence: String = BASE
        .lines()
        .filter(|l| !l.starts_with("weights"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(Manifest::parse(&no_licence).is_err());
}

#[test]
fn files_are_complete_only_with_their_marker_and_sizes() {
    let m: &'static Manifest = Box::leak(Box::new(Manifest::parse(BASE).unwrap()));
    let dir = tempfile::tempdir().unwrap();
    assert!(!engine::files_complete(m, dir.path()));
    std::fs::write(dir.path().join("a.bin"), b"abc").unwrap();
    assert!(!engine::files_complete(m, dir.path()), "no marker yet");
    std::fs::write(
        dir.path().join(".complete"),
        engine::files_hash(m, &m.full_selection()),
    )
    .unwrap();
    assert!(engine::files_complete(m, dir.path()));
    std::fs::write(dir.path().join("a.bin"), b"ab").unwrap();
    assert!(!engine::files_complete(m, dir.path()), "wrong size");
    std::fs::write(dir.path().join("a.bin"), b"abc").unwrap();
    std::fs::write(dir.path().join(".complete"), "other list").unwrap();
    assert!(
        !engine::files_complete(m, dir.path()),
        "marker of another file list"
    );
    assert_eq!(
        m.files[0].source_url("https://hf.example"),
        Some("https://example.com/a.bin".into())
    );
}

fn parts(root: &std::path::Path) -> PythonTtsParts {
    PythonTtsParts {
        root: root.to_path_buf(),
        uv_path: None,
        device: DevicePreference::Auto,
        log: Arc::new(|_| {}),
        registry: None,
        env: Vec::new(),
    }
}

/// The real host.py and a fake adapter, under a bare python3.
fn fake(root: &std::path::Path, extra_env: &[(&str, &str)]) -> PythonTts {
    let host = root.join("host.py");
    std::fs::write(&host, HOST_PY).unwrap();
    let adapter =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fake_tts_adapter.py");
    let mut p = parts(root);
    p.env = extra_env
        .iter()
        .map(|(k, v)| ((*k).into(), (*v).into()))
        .collect();
    let e = PythonTts::with_program(
        manifest("pocket-tts").unwrap(),
        &p,
        crate::testutil::PYTHON.into(),
        vec!["-I".into(), "-B".into(), host.into(), adapter.into()],
    )
    .unwrap();
    std::fs::create_dir_all(e.model_dir()).unwrap();
    e
}

#[tokio::test]
async fn protocol_voice_generate_unload_with_a_fake_adapter() {
    let tmp = tempfile::tempdir().unwrap();
    let e = fake(tmp.path(), &[]);
    let profile = tmp.path().join("v").join("voice.pt");
    std::fs::create_dir_all(profile.parent().unwrap()).unwrap();
    let info = e
        .create_voice(
            &CreateVoiceRequest {
                language: "fr".into(),
                ref_wav: tmp.path().join("ref.wav"),
                ref_text: "Bonjour".into(),
                profile_path: profile.clone(),
            },
            &|_| {},
        )
        .await
        .unwrap();
    assert_eq!(info.ref_text, "Bonjour");
    assert!(profile.is_file());
    let out = tmp.path().join("out.wav");
    let req = |text: &str, voice: std::path::PathBuf| GenerateRequest {
        text: text.into(),
        language: Some("fr".into()),
        profile_path: voice,
        output_wav: out.clone(),
        options: Default::default(),
        conditions: None,
        params: Default::default(),
    };
    let g = e
        .generate(&req("Salut", profile.clone()), &|_| {})
        .await
        .unwrap();
    assert_eq!(g.sample_rate, 24000);
    assert!((g.duration_secs - 0.5).abs() < 0.01);
    assert_eq!(g.model, crate::ModelId::from_static("pocket-tts"));
    // A declared parameter reaches the adapter as a keyword argument.
    let mut with = req("Salut", profile.clone());
    with.params = serde_json::json!({"exaggeration": 0.7, "cfg_weight": 0.5})
        .as_object()
        .cloned()
        .unwrap();
    let g2 = e.generate(&with, &|_| {}).await.unwrap();
    assert!(
        (g2.duration_secs - 1.0).abs() < 0.01,
        "{}",
        g2.duration_secs
    );
    let r = hound::WavReader::open(&out).unwrap();
    assert_eq!(r.spec().channels, 1);
    // Closed before the next generation replaces the file (Windows refuses
    // to replace a file that is open).
    drop(r);
    // A preset profile names the preset; a clip over full scale is limited.
    let preset = tmp.path().join("loud.preset");
    std::fs::write(&preset, br#"{"preset": "loud"}"#).unwrap();
    e.generate(&req("Fort", preset), &|_| {}).await.unwrap();
    let peak = hound::WavReader::open(&out)
        .unwrap()
        .samples::<i16>()
        .map(|s| s.unwrap().unsigned_abs())
        .max()
        .unwrap();
    assert!(
        peak <= (0.97 * 32767.0) as u16 + 1,
        "limited to 0.97: {peak}"
    );
    // Offline is enforced by the host, whatever the adapter does.
    let err = e
        .generate(&req("network", profile.clone()), &|_| {})
        .await
        .unwrap_err();
    assert!(
        matches!(err, EngineError::Sidecar { ref kind, .. } if kind == "network_refused"),
        "{err:?}"
    );
    let pid = e.pid().await.unwrap();
    // Unload kills the process: that is how torch's memory is given back.
    e.unload().await.unwrap();
    assert_eq!(e.pid().await, None);
    assert!(!alive(pid) || wait_dead(pid).await);
}

#[tokio::test]
async fn a_crashed_adapter_restarts_and_load_failures_are_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let e = fake(tmp.path(), &[]);
    let profile = tmp.path().join("voice.pt");
    std::fs::write(&profile, b"x").unwrap();
    let req = |text: &str| GenerateRequest {
        text: text.into(),
        language: Some("fr".into()),
        profile_path: profile.clone(),
        output_wav: tmp.path().join("o.wav"),
        options: Default::default(),
        conditions: None,
        params: Default::default(),
    };
    e.generate(&req("ok"), &|_| {}).await.unwrap();
    let err = e.generate(&req("crash"), &|_| {}).await.unwrap_err();
    assert!(matches!(err, EngineError::SidecarCrashed(_)), "{err:?}");
    e.generate(&req("again"), &|_| {}).await.unwrap();

    let tmp2 = tempfile::tempdir().unwrap();
    let bad = fake(tmp2.path(), &[("FAKE_FAIL_LOAD", "1")]);
    let err = bad.generate(&req("x"), &|_| {}).await.unwrap_err();
    assert!(
        matches!(err, EngineError::Sidecar { ref kind, ref message } if kind == "load_failed" && message.contains("simulated")),
        "{err:?}"
    );
}

#[tokio::test]
async fn a_model_that_does_not_clone_refuses_before_starting() {
    let tmp = tempfile::tempdir().unwrap();
    let e = PythonTts::new(manifest("kokoro").unwrap(), &parts(tmp.path())).unwrap();
    let err = e
        .create_voice(
            &CreateVoiceRequest {
                language: "fr".into(),
                ref_wav: "/x.wav".into(),
                ref_text: String::new(),
                profile_path: tmp.path().join("voice.preset"),
            },
            &|_| {},
        )
        .await
        .unwrap_err();
    assert!(matches!(err, EngineError::CloningUnsupported(_)), "{err:?}");
    assert_eq!(e.pid().await, None);
    assert!(!e.is_installed());
    assert!(e.env_dir().ends_with("python-envs/kokoro"));
    assert!(e.model_dir().ends_with("models/tts/kokoro"));
}

use crate::error::EngineError;

use crate::testutil::alive;

async fn wait_dead(pid: u32) -> bool {
    for _ in 0..100 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}

const SPLIT: &str = r#"
id = "split-model"
name = "Split"
description = "A model with one component per language."
upstream = ["https://example.com/model"]
engine_tag = "split-1"
profile_file = "voice.bin"
sample_rate = 24000
residency = "light"
devices = ["cpu"]
python = { range = ">=3.10", managed = "3.12" }
[license]
code = "MIT"
code_url = "https://example.com/LICENSE"
weights = "MIT"
weights_url = "https://example.com/card"
commercial_use = true
[gate]
terms = "Use it lawfully and never clone a voice without consent."
url = "https://huggingface.co/org/gated"
[capabilities]
clones = true
needs_transcript = false
continues_from_reference = true
reference_secs = [3.0, 10.0]
languages = ["en", "fr"]
streaming = false
speed = false
[[presets]]
id = "fr-a"
name = "A"
language = "fr"
licence = "CC0-1.0"
language_default = true
[[presets]]
id = "en-b"
name = "B"
language = "en"
[[files]]
path = "shared.bin"
url = "https://example.com/shared.bin"
size = 1
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
[[files]]
path = "fr/model.bin"
repo = "org/public"
revision = "0123456789012345678901234567890123456789"
size = 2
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
language = "fr"
variant = "presets"
[[files]]
path = "fr/model-cloning.bin"
repo = "org/gated"
revision = "0123456789012345678901234567890123456789"
size = 3
language = "fr"
variant = "cloning"
gated = true
[[files]]
path = "en/model.bin"
repo = "org/public"
revision = "0123456789012345678901234567890123456789"
size = 4
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
language = "en"
variant = "presets"
[[files]]
path = "en/model-cloning.bin"
repo = "org/gated"
revision = "0123456789012345678901234567890123456789"
size = 5
language = "en"
variant = "cloning"
gated = true
[memory]
source = "estimated"
max_bytes = 1000
note = "a rule long enough to say how it was estimated"
[environment]
estimate_bytes = 10
note = "about"
"#;

#[test]
fn a_split_model_installs_by_language_and_variant() {
    let m = Manifest::parse(SPLIT).expect("valid");
    assert!(m.split() && m.cloning_gated() && m.continues_from_reference());
    assert_eq!(m.component_languages(), ["en", "fr"]);
    let fr_presets = Selection::new(["fr".to_string()], false);
    let paths: Vec<&str> = m.files_for(&fr_presets).map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["shared.bin", "fr/model.bin"]);
    let fr_cloning = Selection::new(["fr".to_string()], true);
    let paths: Vec<&str> = m.files_for(&fr_cloning).map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["shared.bin", "fr/model-cloning.bin"]);
    assert_eq!(m.bytes_for(&m.full_selection()), 1 + 3 + 5);
    assert_eq!(m.default_preset("fr").unwrap().id, "fr-a");
    assert_eq!(m.default_preset("en").unwrap().id, "en-b");

    // The plan: the preferred languages it has, plus what is installed;
    // the cloning parts only with a token (they are gated) or already there.
    let plan = |inst: Option<&Selection>, pref: &[&str], extra: &[&str], token| {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        crate::engine::plan_selection(&m, inst, &s(pref), &s(extra), token)
    };
    assert_eq!(plan(None, &["fr-FR", "ja"], &[], false), fr_presets);
    assert_eq!(plan(None, &["fr"], &[], true), fr_cloning);
    assert_eq!(
        plan(None, &["ja"], &[], false),
        Selection::new(["en".to_string()], false),
        "a language it lacks: English"
    );
    assert_eq!(
        plan(Some(&fr_cloning), &[], &["en"], false),
        Selection::new(["en".to_string(), "fr".to_string()], true),
        "installed parts are kept, a language is added"
    );

    // The marker records the selection; the files decide.
    let dir = tempfile::tempdir().unwrap();
    for f in m.files_for(&fr_presets) {
        let p = dir.path().join(&f.path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![0u8; f.size as usize]).unwrap();
    }
    assert_eq!(engine::installed_selection(&m, dir.path()), None);
    let marker = serde_json::json!({
        "hash": engine::files_hash(&m, &fr_presets),
        "languages": ["fr"],
        "cloning": false,
    });
    std::fs::write(dir.path().join(".complete"), marker.to_string()).unwrap();
    assert_eq!(
        engine::installed_selection(&m, dir.path()),
        Some(fr_presets.clone())
    );
    std::fs::remove_file(dir.path().join("fr/model.bin")).unwrap();
    assert_eq!(engine::installed_selection(&m, dir.path()), None);
}

#[test]
fn split_manifests_are_checked() {
    Manifest::parse(SPLIT).expect("valid");
    for (from, to) in [
        // A gated file needs the gate.
        ("[gate]\nterms", "[unused]\nterms"),
        // A file for a language the model does not list.
        (
            "path = \"en/model.bin\"\nrepo = \"org/public\"\nrevision = \"0123456789012345678901234567890123456789\"\nsize = 4\nsha256 = \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"\nlanguage = \"en\"",
            "path = \"en/model.bin\"\nrepo = \"org/public\"\nrevision = \"0123456789012345678901234567890123456789\"\nsize = 4\nsha256 = \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"\nlanguage = \"de\"",
        ),
        // A file not gated without its hash.
        (
            "sha256 = \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"\nlanguage = \"fr\"",
            "language = \"fr\"",
        ),
        // Two default voices for one language.
        (
            "id = \"en-b\"\nname = \"B\"\nlanguage = \"en\"",
            "id = \"en-b\"\nname = \"B\"\nlanguage = \"fr\"\nlanguage_default = true",
        ),
    ] {
        assert!(SPLIT.contains(from), "{from}");
        let text = SPLIT.replacen(from, to, 1);
        assert!(Manifest::parse(&text).is_err(), "accepted: {to}");
    }
}

#[test]
fn pocket_tts_is_what_the_user_asked_for() {
    let p = manifest("pocket-tts").unwrap();
    assert!(p.capabilities.clones && !p.capabilities.needs_transcript);
    assert!(p.continues_from_reference() && p.cloning_gated() && p.first_run);
    assert_eq!(p.residency, ResidencyClass::Light);
    assert_eq!(
        p.component_languages(),
        ["en", "fr", "de", "es", "it", "pt", "nl"]
    );
    // 27 voices in each language, each with its licence; upstream's
    // default voice preselected.
    for l in &p.capabilities.languages {
        let v: Vec<&Preset> = p.presets.iter().filter(|x| &x.language == l).collect();
        assert_eq!(v.len(), 27, "{l}");
        assert!(v.iter().all(|x| x.licence.is_some() && x.credit.is_some()));
    }
    assert_eq!(p.default_preset("fr").unwrap().id, "fr-estelle");
    // French, presets only: no token needed, about 384 MB.
    let fr = Selection::new(["fr".to_string()], false);
    assert!(p.files_for(&fr).all(|f| !f.gated));
    let mb = p.bytes_for(&fr) / 1_000_000;
    assert!((380..390).contains(&mb), "{mb}");
    // Cloning: the gated model replaces the public one.
    let frc = Selection::new(["fr".to_string()], true);
    assert_eq!(p.files_for(&frc).filter(|f| f.gated).count(), 1);
    assert!(
        p.gate
            .as_ref()
            .unwrap()
            .terms
            .contains("without explicit and lawful consent")
    );
}

#[test]
fn built_in_entries_are_valid_and_say_what_the_code_said() {
    use crate::ModelId;
    let built_in: Vec<_> = entries()
        .into_iter()
        .filter(|m| m.engine != EngineKind::PythonHost)
        .collect();
    assert_eq!(built_in.len(), BUILT_IN.len(), "a built-in entry failed");
    // Display order: the built-in kinds first, then the shipped manifests.
    let order: Vec<&str> = entries().iter().map(|m| m.id.as_str()).collect();
    assert_eq!(&order[..2], &["omnivoice", "zonos3-mini"]);
    assert_eq!(order.len(), BUILT_IN.len() + SHIPPED.len());
    for m in &built_in {
        assert!(m.shipped().is_none() && m.adapter.is_none());
        // A kind may run several entries: `of_kind` names its first.
        let first = built_in.iter().find(|o| o.engine == m.engine).unwrap();
        assert_eq!(
            ModelId::of_kind(m.engine).map(|i| i.as_str()),
            Some(first.id.as_str())
        );
    }

    // The facts registry.rs, models.rs and facts.rs held before.
    let (o, z) = (ModelId::Omnivoice, ModelId::Zonos3Mini);
    assert_eq!(o.kind(), EngineKind::OmnivoiceSidecar);
    assert_eq!(z.kind(), EngineKind::ZonosServer);
    assert_eq!(
        (o.display_name(), z.display_name()),
        ("OmniVoice", "ZONOS3-Mini")
    );
    assert_eq!((o.license(), z.license()), ("CC-BY-NC-4.0", "Apache-2.0"));
    assert!(!o.commercial_use() && z.commercial_use());
    assert!(o.clones() && z.clones());
    assert!(o.heavy() && !z.heavy());
    assert!(o.needs_transcript() && !z.needs_transcript());
    assert!(o.continues_from_reference() && !z.continues_from_reference());
    assert!(o.designs_voices() && !z.designs_voices());
    assert_eq!(
        (o.profile_file(), z.profile_file()),
        ("voice.pt", "voice.npy")
    );
    assert_eq!(
        (o.engine_tag(), z.engine_tag()),
        ("omnivoice-0.2.1", "zonos3-mini-2921b88")
    );
    assert_eq!(o.install_bytes(), 3_267_467_171 + 1_300_000_000);
    assert_eq!(
        z.install_bytes(),
        663_150_624 + 452_325_440 + 45_385_728 + crate::zonos::RUNTIME_BYTES_ESTIMATE
    );
    assert!(o.speaks("ja") && o.speaks("sw") && !o.speaks(""));
    assert!(z.speaks("nl") && z.speaks("he") && !z.speaks("xx"));
    assert_eq!(o.languages().len(), 7);
    assert_eq!(o.entry().unwrap().sample_rate, 24_000);
    assert_eq!(z.entry().unwrap().sample_rate, crate::zonos::SAMPLE_RATE);
    assert!(matches!(
        o.memory(),
        crate::facts::MemoryNeed::Measured {
            min_bytes: 2_000_000_000,
            max_bytes: 4_000_000_000,
            ..
        }
    ));
    assert!(matches!(
        z.memory(),
        crate::facts::MemoryNeed::Measured {
            min_bytes: 1_300_000_000,
            max_bytes: 1_800_000_000,
            ..
        }
    ));
    // The download specs the engine pins.
    let os = &*crate::models::OMNIVOICE;
    assert_eq!(
        (os.repo, os.revision, os.dir),
        (
            "k2-fsa/OmniVoice",
            "c5fdb5ccb189668d56333f77ba2629f4cd7535f4",
            "omnivoice"
        )
    );
    assert!(os.pinned.is_empty() && os.recursive && !(os.select)(".gitattributes"));
    let zs = &*crate::models::ZONOS3_MINI;
    assert_eq!(
        (zs.repo, zs.revision, zs.dir),
        (
            "Zyphra/ZONOS3-Mini",
            "2921b8821772b0bd10a04456863d21abf9d2f283",
            "zonos3-mini"
        )
    );
    assert_eq!(zs.pinned.len(), 3);
    assert!((zs.select)("gguf/backbone-ptq.gguf") && !(zs.select)("README.md"));
    // OmniVoice's parameter, labelled in every interface language.
    let p = crate::model_params::declared(o);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].key, "profile");
    assert_eq!(p[0].labels.len(), 12);
    assert!(crate::model_params::declared(z).is_empty());
    // The speed tuning both declare.
    assert!(o.entry().unwrap().capabilities.speed && z.entry().unwrap().capabilities.speed);
}

#[test]
fn a_python_host_entry_cannot_take_a_built_in_id_or_lack_its_python() {
    assert!(
        Manifest::parse(&BASE.replacen("id = \"test-model\"", "id = \"zonos3-mini\"", 1)).is_err()
    );
    assert!(
        Manifest::parse(&BASE.replacen(
            "python = { range = \">=3.10\", managed = \"3.12\" }\n",
            "",
            1
        ))
        .is_err()
    );
    // A built-in kind's entry needs no Python project of its own.
    let native =
        BASE.replacen(
            "id = \"test-model\"",
            "id = \"native\"\nengine = \"zonos-server\"",
            1,
        )
        .replacen(
            "[environment]\nestimate_bytes = 10\nnote = \"about\"\n",
            "",
            1,
        ) + "[language_codes]\nfr = \"fr_fr\"\n";
    Manifest::parse(&native).expect("valid");
    assert!(Manifest::parse(&native.replacen("fr = \"fr_fr\"", "de = \"de\"", 1)).is_err());
    assert!(
        Manifest::parse(&BASE.replacen(
            "id = \"test-model\"",
            "id = \"x\"\nengine = \"quantum\"",
            1
        ))
        .is_err()
    );
}

/// A model removed from the catalogue is not one an id can name, and its
/// id stays known only as retired.
#[test]
fn a_retired_model_is_not_in_the_catalogue() {
    for id in RETIRED {
        assert!(entry(id).is_none(), "{id}");
        assert!(id.parse::<crate::ModelId>().is_err(), "{id}");
        assert_eq!(crate::ModelId::retired(id).map(|m| m.as_str()), Some(*id));
    }
    assert!(crate::ModelId::retired("omnivoice").is_none());
    assert!(crate::ModelId::retired("some-model").is_none());
}

/// Voice design is stated with its source; the app offers it only where it
/// is wired, and a design it does not offer was not tried (the Models
/// screen says "not tried" of it).
#[test]
fn voice_design_is_stated_and_offered_only_where_wired() {
    let stated: Vec<&str> = entries()
        .into_iter()
        .filter(|m| m.voice_design.is_some())
        .map(|m| m.id.as_str())
        .collect();
    assert_eq!(
        stated,
        ["omnivoice", "ming-3.0-tts-0.5b", "breeze-tts-2", "voxcpm2"]
    );
    for m in entries() {
        if let Some(d) = m.design() {
            assert_eq!(d.offered, m.designs_voices, "{}", m.id);
            assert!(d.offered || !d.verified, "{}", m.id);
            // Only OmniVoice's design is wired (`design.rs`).
            assert_eq!(
                d.offered,
                m.engine == EngineKind::OmnivoiceSidecar,
                "{}",
                m.id
            );
        }
    }
    let mut bad = manifest("kokoro").unwrap().clone();
    bad.designs_voices = true;
    assert!(bad.validate().unwrap_err().contains("voice_design"));
    bad.voice_design = Some(VoiceDesign {
        source: "short".into(),
        verified: false,
        offered: false,
    });
    assert!(bad.validate().unwrap_err().contains("voice_design"));
}

/// Every cloning entry with ready-made voices from the shipped recordings
/// has the pair of each language it speaks that has recordings, and the
/// presets an install creates are that pair, the woman first.
#[test]
fn reference_presets_cover_every_language_with_recordings() {
    let recorded: Vec<&str> = crate::reference_voices::all()
        .iter()
        .map(|r| r.language.as_str())
        .collect();
    for m in entries() {
        if !m.presets.iter().any(|p| p.reference.is_some()) {
            assert!(m.reference_presets("fr").is_empty(), "{}", m.id);
            continue;
        }
        for lang in &m.capabilities.languages {
            let pair = m.reference_presets(lang);
            if recorded.contains(&lang.as_str()) {
                let genders: Vec<_> = pair.iter().map(|p| p.gender.as_deref()).collect();
                assert_eq!(genders, [Some("female"), Some("male")], "{} {lang}", m.id);
            } else {
                assert!(pair.is_empty(), "{} {lang}", m.id);
            }
        }
    }
    let q = entry("qwen3-tts-audiocpp").unwrap();
    assert_eq!(q.reference_presets("pt-BR").len(), 2);
    assert!(q.reference_presets("ru").is_empty() && q.speaks("ru"));
    // A preset may name a recording only in a language the model lists.
    let mut bad = entry("breeze-tts-2").unwrap().clone();
    let mut p = bad.presets[0].clone();
    p.id = "fr_female".into();
    p.language = "fr".into();
    let r = crate::reference_voices::get("fr_f").unwrap();
    p.reference = Some("fr_f".into());
    p.licence = Some(r.source.licence.clone());
    p.credit = Some(r.source.attribution.clone());
    p.source = Some(r.source.url.clone());
    bad.presets.push(p);
    assert!(
        bad.validate()
            .unwrap_err()
            .contains("not one the model lists")
    );
}

#[test]
fn an_audiocpp_entry_passes_its_own_familys_session_options() {
    let qwen = entry("qwen3-tts-audiocpp").expect("shipped");
    assert_eq!(
        qwen.session_options(),
        vec![(
            "qwen3_tts.voice_prompt_cache_slots".to_string(),
            "4".to_string()
        )]
    );
    let mut m = qwen.clone();
    m.engine_options
        .insert("session.voxcpm2.prompt_cache_slots".into(), "4".into());
    assert!(m.validate().is_err(), "another family's option");
    let mut m = qwen.clone();
    m.engine_options.insert(
        "session.qwen3_tts.voice_prompt_cache_slots".into(),
        "".into(),
    );
    assert!(m.validate().is_err(), "an option without a value");
    let mut m = qwen.clone();
    m.engine_options.insert(
        "session.qwen3_tts.voice_prompt_cache_slots".into(),
        "4 --x".into(),
    );
    assert!(m.validate().is_err(), "a value that is not one word");
}
