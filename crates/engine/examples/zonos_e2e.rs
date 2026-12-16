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

//! End-to-end run of ZONOS3-Mini through the real engine, in a scratch data
//! root: install (runtime copied from a local build, weights from files put
//! in place beforehand so nothing is downloaded), clone a voice from a
//! reference WAV, generate French with digits twice, check the WAVs.
//!
//! ```sh
//! CLONE_STUDIO_ZONOS3_BUILD=/path/to/ZONOS3-Mini/servers/ggml/build \
//! cargo run -p cs-engine --release --example zonos_e2e -- --root /tmp/scratch-root \
//!     --weights-from /path/to/ZONOS3-Mini/servers/ggml/gguf --ref ref.wav [--out DIR] [--text "..."] \
//!     [--whisper ggml-large-v3-turbo-q5_0.bin]
//! ```
//!
//! With `--whisper`, each output is transcribed (read-only use of the model
//! file), to hear what the server's text normalisation made of the digits.
//!
//! `--weights-from` copies (APFS clones with `cp -c` on macOS) the three
//! GGUF files into the root when they are missing. Never point `--root` at
//! the app's data directory.

use cs_engine::{
    CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId, ModelProgress,
    VoiceProgress,
};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[path = "sentences/mod.rs"]
mod sentences;

fn main() {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    rt.block_on(run());
}

fn arg(name: &str) -> Option<String> {
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        if k == name {
            return it.next();
        }
    }
    None
}

fn place_weights(from: &Path, model_dir: &Path) {
    let gguf = model_dir.join("gguf");
    std::fs::create_dir_all(&gguf).expect("create gguf dir");
    for f in cs_engine::models::ZONOS3_MINI.pinned {
        let name = Path::new(f.path).file_name().expect("file name");
        let dest = gguf.join(name);
        if std::fs::metadata(&dest).is_ok_and(|m| m.len() == f.size) {
            continue;
        }
        let src = from.join(name);
        let cloned = cfg!(target_os = "macos")
            && std::process::Command::new("cp")
                .arg("-c")
                .arg(&src)
                .arg(&dest)
                .status()
                .is_ok_and(|s| s.success());
        if !cloned {
            std::fs::copy(&src, &dest).expect("copy weights");
        }
        println!("placed {}", dest.display());
    }
}

fn check_wav(path: &Path) -> (u32, f64, f64) {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    assert_eq!(spec.channels, 1, "mono");
    let s: Vec<f64> = r
        .samples::<i16>()
        .map(|v| f64::from(v.expect("sample")) / 32768.0)
        .collect();
    let secs = s.len() as f64 / f64::from(spec.sample_rate);
    let rms = (s.iter().map(|x| x * x).sum::<f64>() / s.len().max(1) as f64).sqrt();
    (spec.sample_rate, secs, rms)
}

async fn run() {
    let root = PathBuf::from(arg("--root").expect("--root DIR (a scratch directory)"));
    let reference = PathBuf::from(arg("--ref").expect("--ref reference.wav"));
    let out = arg("--out").map_or_else(|| root.join("out"), PathBuf::from);
    let text = arg("--text").unwrap_or_else(|| sentences::one("zonos_e2e"));
    std::fs::create_dir_all(&out).expect("out dir");
    if let Some(from) = arg("--weights-from") {
        place_weights(Path::new(&from), &root.join("models/zonos3-mini"));
    }
    let engine = Engine::new(
        &root,
        EngineOptions {
            log: Some(std::sync::Arc::new(|l| println!("  [engine] {l}"))),
            ..Default::default()
        },
    );

    let t = Instant::now();
    let last = std::sync::Mutex::new(None::<ModelProgress>);
    let cb = |p: ModelProgress| {
        if let Some(m) = &p.message {
            println!(
                "  [install] {m} {:?}/{:?}",
                p.downloaded_bytes, p.total_bytes
            );
        }
        *last.lock().expect("lock") = Some(p);
    };
    engine
        .install_model(ModelId::Zonos3Mini, &cb, &CancellationToken::new())
        .await
        .expect("install");
    println!(
        "install: {:.2}s, final progress {:?}",
        t.elapsed().as_secs_f64(),
        last.lock().expect("lock")
    );
    let models = engine.list_models().await;
    println!("models: {}", serde_json::to_string(&models).expect("json"));
    assert!(engine.model_installed(ModelId::Zonos3Mini).await);

    let stages =
        |p: VoiceProgress| println!("  [voice] {:?} {}", p.stage, p.message.unwrap_or_default());
    let t = Instant::now();
    let voice = engine
        .clone_voice(
            "Thomas",
            "fr",
            ModelId::Zonos3Mini,
            &reference,
            None,
            &stages,
        )
        .await
        .expect("clone");
    println!(
        "clone: {:.2}s -> voice {} ({:?}), voice.json model {:?}",
        t.elapsed().as_secs_f64(),
        voice.id,
        voice.name,
        voice.model
    );

    for i in 1..=2 {
        let wav = out.join(format!("zonos_{i}.wav"));
        let t = Instant::now();
        let info = engine
            .generate_speech(&voice.id, &text, &wav, GenerateOptions::default(), &stages)
            .await
            .expect("generate");
        let wall = t.elapsed().as_secs_f64();
        let (rate, secs, rms) = check_wav(&wav);
        println!(
            "generate #{i}: wall {wall:.2}s (engine {:.2}s, rtf {:.3}) -> {} at {rate} Hz, {secs:.2}s, rms {rms:.3}, model {}",
            info.elapsed_secs,
            info.rtf.unwrap_or(0.0),
            wav.display(),
            info.model
        );
        assert_eq!(rate, 44_100);
        assert!(secs > 2.0, "too short: {secs}");
        assert!(rms > 0.01, "silent: {rms}");
        if let Some(model) = arg("--whisper") {
            let mono = cs_engine::zonos::audio::read_wav(&wav).expect("read wav");
            let s16 = cs_engine::zonos::audio::resample(&mono, cs_engine::WHISPER_SAMPLE_RATE)
                .expect("resample");
            let heard = tokio::task::spawn_blocking(move || {
                use cs_engine::SttEngine;
                cs_engine::stt::native::NativeModel::load(
                    &PathBuf::from(model),
                    cs_engine::stt::SttFamily::Whisper,
                )?
                .transcribe(&s16.samples, Some("fr"), None)
            })
            .await
            .expect("whisper task")
            .expect("transcribe");
            println!("  Whisper heard: {}", heard.trim());
        }
        if let Some(pid) = engine.zonos().pid().await {
            let rss = std::process::Command::new("ps")
                .args(["-o", "rss=", "-p", &pid.to_string()])
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map_or(0.0, |kb| kb / 1024.0);
            println!("  server pid {pid}, RSS {rss:.0} MB");
        }
    }
    let t = Instant::now();
    engine.shutdown().await;
    println!("shutdown: {:.2}s", t.elapsed().as_secs_f64());
}
