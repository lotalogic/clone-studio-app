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

//! Does ZONOS3-Mini end its sentences, or are they cut? Generates sentences
//! of the kind the assistant says with installed voices, through the
//! engine as the app builds the request (`generate_speech`: the voice's
//! conditions and tuning), and, with `--unknown`, with every condition row
//! left unknown, and with `--patch NAME=JSON` (repeatable), the app's body
//! for the voice with JSON merged over it (e.g. `{"temperature":0.75}`),
//! sent to a server this example starts itself; then measures each WAV's tail (level of the last 50, 100
//! and 200 ms against the speech, trailing silence after the last voiced
//! frame) and transcribes it with an app speech-to-text model to see
//! whether the last word is there. One JSON line per WAV on stdout, a
//! summary at the end. Writes only under `--root` and `--out`.
//!
//! ```sh
//! CLONE_STUDIO_ZONOS3_BUILD=…/servers/ggml/build \
//! cargo run -p cs-engine --release --features metal --example zonos_tail -- \
//!     --root /tmp/scratch --app-data ~/Library/Application\ Support/com.clonestudio.app \
//!     --voice 01a1fdc7ad04c40812d4 [--voice …] [--unknown] [--reps 1] --out DIR \
//!     [--stt whisper-large-v3-turbo-q5_0] [--sentences file.txt]
//! ```
//!
//! `--app-data` is only read: the weights are cloned (`cp -c`) into the
//! root, the voices' folders copied, the speech-to-text model linked.

use cs_engine::stt::stt_model;
use cs_engine::tts::{GenerateRequest, TtsEngine};
use cs_engine::zonos::audio::{read_wav, resample};
use cs_engine::{CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId, Transcriber};
use serde_json::json;
use std::path::{Path, PathBuf};

#[path = "sentences/mod.rs"]
mod sentences;

fn args(name: &str) -> Vec<String> {
    let v: Vec<String> = std::env::args().skip(1).collect();
    v.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

fn arg(name: &str) -> Option<String> {
    args(name).into_iter().next()
}

fn flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

fn clone_file(src: &Path, dest: &Path) {
    if dest.exists() {
        return;
    }
    std::fs::create_dir_all(dest.parent().expect("parent")).expect("mkdir");
    let ok = std::process::Command::new("cp")
        .arg("-c")
        .arg(src)
        .arg(dest)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        std::fs::copy(src, dest).expect("copy");
    }
}

/// Tail measures of one clip, in dB against the speech level (the 90th
/// percentile of 10 ms frames).
fn tail(samples: &[f32], rate: u32) -> serde_json::Value {
    let frame = (rate / 100) as usize;
    let db = |s: &[f32]| {
        let e = s.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / s.len().max(1) as f64;
        10.0 * e.max(1e-12).log10()
    };
    let frames: Vec<f64> = samples.chunks(frame).map(db).collect();
    let mut sorted = frames.clone();
    sorted.sort_by(f64::total_cmp);
    let speech = sorted[(sorted.len() * 9 / 10).min(sorted.len() - 1)];
    let last = |ms: usize| {
        let n = (rate as usize * ms / 1000).min(samples.len());
        db(&samples[samples.len() - n..]) - speech
    };
    // Last frame within 30 dB of the speech: the end of the voice.
    let voiced_end = frames.iter().rposition(|&f| f > speech - 30.0).unwrap_or(0);
    let trailing_ms = (frames.len() - 1 - voiced_end) * 10;
    // Level of the final 10 ms frame.
    let final_frame = frames.last().copied().unwrap_or(-120.0) - speech;
    json!({
        "speech_db": speech,
        "last50": last(50),
        "last100": last(100),
        "last200": last(200),
        "final10": final_frame,
        "trailing_silence_ms": trailing_ms,
        // Speech-level energy in the very last frames: cut, not ended.
        "abrupt": last(50) > -25.0,
    })
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace(['’', '\''], " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

#[tokio::main]
async fn main() {
    let root = PathBuf::from(arg("--root").expect("--root DIR"));
    let app = PathBuf::from(arg("--app-data").expect("--app-data DIR (read only)"));
    let out = PathBuf::from(arg("--out").expect("--out DIR"));
    let voices = args("--voice");
    let reps: usize = arg("--reps").map_or(1, |r| r.parse().expect("--reps N"));
    let stt_id = arg("--stt").unwrap_or_else(|| "whisper-large-v3-turbo-q5_0".into());
    let sentences: Vec<String> = match arg("--sentences") {
        Some(f) => std::fs::read_to_string(f)
            .expect("sentences")
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(String::from)
            .collect(),
        None => sentences::lines("assistant_answers"),
    };
    assert!(!root.starts_with(&app), "never use the app's data as root");
    std::fs::create_dir_all(&out).expect("out");
    for f in ["backbone-ptq.gguf", "spk-encoder.gguf", "zac-keep2.gguf"] {
        clone_file(
            &app.join("models/zonos3-mini/gguf").join(f),
            &root.join("models/zonos3-mini/gguf").join(f),
        );
    }
    for v in &voices {
        for f in ["voice.json", "voice.npy"] {
            clone_file(
                &app.join("voices").join(v).join(f),
                &root.join("voices").join(v).join(f),
            );
        }
    }
    let m = stt_model(&stt_id).expect("speech-to-text model");
    let link = m.path_in(&root.join("models"));
    if !link.exists() {
        std::fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
        let src = m.path_in(&app.join("models"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&src, &link).expect("link");
        #[cfg(not(unix))]
        std::fs::hard_link(&src, &link)
            .or_else(|_| std::fs::copy(&src, &link).map(|_| ()))
            .expect("link");
    }
    let transcriber = Transcriber::new(root.join("models"));
    transcriber.select(&stt_id).expect("select");

    let engine = Engine::new(
        &root,
        EngineOptions {
            log: Some(std::sync::Arc::new(|l| eprintln!("  [engine] {l}"))),
            ..Default::default()
        },
    );
    engine
        .install_model(ModelId::Zonos3Mini, &|_| {}, &CancellationToken::new())
        .await
        .expect("install");

    let mut variants: Vec<String> = vec!["app".into()];
    if flag("--unknown") {
        variants.push("unknown".into());
    }
    let patches: Vec<(String, serde_json::Value)> = args("--patch")
        .iter()
        .map(|p| {
            let (n, j) = p.split_once('=').expect("--patch NAME=JSON");
            (n.to_string(), serde_json::from_str(j).expect("patch JSON"))
        })
        .collect();
    variants.extend(patches.iter().map(|(n, _)| n.clone()));
    let own = if patches.is_empty() {
        None
    } else {
        Some(OwnServer::start(&root).await)
    };
    let mut summary = Vec::new();
    for v in &voices {
        let voice = engine.voice(v).await.expect("voice");
        for variant in variants.iter().map(String::as_str) {
            let (mut n, mut abrupt, mut missing) = (0, 0, 0);
            for rep in 0..reps {
                for (i, text) in sentences.iter().enumerate() {
                    let wav = out.join(format!(
                        "{}-{variant}-{rep}-{i:02}.wav",
                        voice.name.replace(' ', "_")
                    ));
                    let patch = patches.iter().find(|(n, _)| n == variant).map(|(_, j)| j);
                    let info = if let (Some(patch), Some(own)) = (patch, own.as_ref()) {
                        let npy = std::fs::read(root.join("voices").join(v).join("voice.npy"))
                            .expect("npy");
                        let lang = cs_engine::zonos::server_language(&voice.language);
                        let conditions = cs_engine::tuning::zonos_conditions(
                            voice.conditions,
                            voice.tuning.as_ref(),
                        );
                        let mut body = cs_engine::zonos::server::generate_body(
                            text,
                            lang,
                            &npy,
                            conditions.as_ref(),
                        );
                        merge(&mut body, patch);
                        own.generate(&body, &wav).await
                    } else if variant == "app" {
                        engine
                            .generate_speech(v, text, &wav, GenerateOptions::default(), &|_| {})
                            .await
                    } else {
                        let req = GenerateRequest {
                            text: text.clone(),
                            language: Some(voice.language.clone()),
                            profile_path: root.join("voices").join(v).join("voice.npy"),
                            output_wav: wav.clone(),
                            options: GenerateOptions::default(),
                            conditions: None,
                            params: Default::default(),
                        };
                        engine.zonos().generate(&req, &|_| {}).await
                    }
                    .expect("generate");
                    let mono = read_wav(&wav).expect("read");
                    let t = tail(&mono.samples, mono.rate);
                    let s16 = resample(&mono, 16_000).expect("resample");
                    let heard = transcriber
                        .transcribe(&s16.samples, Some(&voice.language))
                        .expect("transcribe")
                        .text;
                    let want = words(text);
                    let got = words(&heard);
                    let last = want.last().cloned().unwrap_or_default();
                    // The last word, among the last two heard (Whisper may
                    // add a word; a cut loses the last one).
                    let last_ok = got.iter().rev().take(2).any(|w| *w == last);
                    n += 1;
                    if t["abrupt"].as_bool() == Some(true) {
                        abrupt += 1;
                    }
                    if !last_ok {
                        missing += 1;
                    }
                    println!(
                        "{}",
                        json!({
                            "voice": voice.name, "variant": variant, "rep": rep, "i": i,
                            "text": text, "heard": heard.trim(), "last_word_ok": last_ok,
                            "secs": info.duration_secs, "gen_secs": info.elapsed_secs,
                            "tail": t, "wav": wav,
                        })
                    );
                }
            }
            summary.push(format!(
                "{} / {variant}: {n} clips, abrupt {abrupt}, last word missing {missing}",
                voice.name
            ));
        }
    }
    engine.shutdown().await;
    if let Some(mut o) = own {
        let _ = o.child.kill().await;
    }
    for s in summary {
        println!("SUMMARY {s}");
    }
}

fn merge(body: &mut serde_json::Value, patch: &serde_json::Value) {
    match (body, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    b.remove(k);
                } else if let Some(slot) = b.get_mut(k).filter(|s| s.is_object()) {
                    merge(slot, v);
                } else {
                    b.insert(k.clone(), v.clone());
                }
            }
        }
        (b, p) => *b = p.clone(),
    }
}

/// A `zonos3-server` of the scratch root's runtime, for patched bodies.
struct OwnServer {
    child: tokio::process::Child,
    url: String,
    token: String,
    client: reqwest::Client,
}

impl OwnServer {
    async fn start(root: &Path) -> Self {
        let rt = cs_engine::zonos::Runtime::new(root.join("runtimes/zonos3-mini"));
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("port")
            .port();
        let token = format!("tail-trial-{}", std::process::id());
        let child = tokio::process::Command::new(rt.server_path())
            .arg(root.join("models/zonos3-mini/gguf/backbone-ptq.gguf"))
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--batch",
                "2",
            ])
            .envs(rt.library_env())
            .env("ZONOS3_ACCESS_TOKEN", &token)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("spawn server");
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("client");
        let url = format!("http://127.0.0.1:{port}");
        for _ in 0..600 {
            let ok = client
                .get(format!("{url}/v2/health"))
                .bearer_auth(&token)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success());
            if ok {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        Self {
            child,
            url,
            token,
            client,
        }
    }

    async fn generate(
        &self,
        body: &serde_json::Value,
        wav: &Path,
    ) -> cs_engine::Result<cs_engine::GenerateInfo> {
        let t = std::time::Instant::now();
        let r = self
            .client
            .post(format!("{}/v2/generate", self.url))
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .await
            .expect("post");
        let status = r.status();
        let bytes = r.bytes().await.expect("body");
        assert!(
            status.is_success(),
            "{status}: {}",
            String::from_utf8_lossy(&bytes)
        );
        std::fs::write(wav, &bytes).expect("write");
        let mono = read_wav(wav).expect("wav");
        Ok(cs_engine::GenerateInfo {
            total_secs: None,
            dispatched_at: Some(t),
            duration_secs: mono.duration_secs(),
            sample_rate: mono.rate,
            elapsed_secs: t.elapsed().as_secs_f64(),
            rtf: None,
            peak_rss_mb: None,
            gpu_mb: None,
            model: ModelId::Zonos3Mini,
        })
    }
}
