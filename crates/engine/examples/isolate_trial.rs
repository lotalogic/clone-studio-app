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

//! Reproduces the voice isolation trial (`~/Dev/voice-isolation-trial`,
//! 2026-11-25) through the app's own pipeline (`Engine::isolate_voices`) and
//! prints the voices found. Nothing is played; nothing is written in the
//! real app data directory (models are linked read-only into a scratch
//! root).
//!
//! ```sh
//! CLONE_STUDIO_SEPARATOR_PYTHON="$HOME/Library/Application Support/com.clonestudio.app/sidecar/.venv/bin/python" \
//! CLONE_STUDIO_SEPARATOR_PYTHONPATH=<BS_RoFormer-0.3.10 wheel dir>:$HOME/Dev/denoise-trial/pydeps \
//! cargo run --release -p cs-engine --features metal --example isolate_trial -- \
//!     <scratch root> [--sortformer]
//! ```
//!
//! Reads: `voice-isolation-trial/downloads/yt/LtzgAqzXAM8.m4a` (the trial's
//! cached audio, so no yt-dlp run), the fp32 RoFormer and Sortformer in
//! `voice-isolation-trial/downloads/`, CAM++ in `speaker-trial`, Silero
//! and Qwen3-ASR from the app's data directory (linked, read only).

use cs_engine::isolate::{IsolationRequest, default_range};
use cs_engine::{CancellationToken, Engine, EngineOptions};
use std::path::{Path, PathBuf};

fn link(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(dst);
    #[cfg(unix)]
    std::os::unix::fs::symlink(src, dst).unwrap();
    // File symlinks need developer mode on Windows: a hard link, else a copy.
    #[cfg(not(unix))]
    std::fs::hard_link(src, dst)
        .or_else(|_| std::fs::copy(src, dst).map(|_| ()))
        .unwrap();
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(
        args.get(1)
            .expect("usage: isolate_trial <scratch root> [--sortformer]"),
    );
    let sortformer = args.iter().any(|a| a == "--sortformer");
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let dev = home.join("Dev");
    let trial = dev.join("voice-isolation-trial");
    let app = home.join("Library/Application Support/com.clonestudio.app/models");
    std::fs::create_dir_all(&root).unwrap();
    // The trial's cached audio, as the media cache keeps it.
    let media = root.join("cache/media");
    link(
        &trial.join("downloads/yt/LtzgAqzXAM8.m4a"),
        &media.join("LtzgAqzXAM8.m4a"),
    );
    std::fs::write(
        media.join("LtzgAqzXAM8.json"),
        r#"{"id":"LtzgAqzXAM8","title":"Iron Man (2008) - Le premier vol","durationSecs":222.0,"ext":"m4a","format":"140 m4a (trial cache)"}"#,
    )
    .unwrap();
    link(
        &dev.join(
            "speaker-trial/downloads/models/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx",
        ),
        &root.join(
            "models/speaker/campplus-voxceleb/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx",
        ),
    );
    link(
        &app.join("vad/ggml-silero-v6.2.0.bin"),
        &root.join("models/vad/ggml-silero-v6.2.0.bin"),
    );
    link(
        &app.join("qwen3-asr/Qwen3-ASR-0.6B-Q8_0.gguf"),
        &root.join("models/qwen3-asr/Qwen3-ASR-0.6B-Q8_0.gguf"),
    );
    let engine = Engine::new(
        &root,
        EngineOptions {
            separator_model_dir: Some(trial.join("downloads/melband-fp32")),
            ..EngineOptions::default()
        },
    );
    engine.restore_stt_model(None);
    let cancel = CancellationToken::new();
    engine
        .install_separator("melband-roformer-vocals", &|_, _, _| {}, &cancel)
        .await
        .expect("separator (set CLONE_STUDIO_SEPARATOR_PYTHON)");
    let sf = root.join("models/diarize");
    if sortformer {
        link(
            &trial.join("downloads/sortformer/diar_streaming_sortformer_4spk-v2.1-Q8_0.gguf"),
            &sf.join("diar_streaming_sortformer_4spk-v2.1-Q8_0.gguf"),
        );
    } else {
        let _ = std::fs::remove_dir_all(&sf);
    }
    let _ = cs_engine::isolate::sweep_cache(&root, None);
    let url = "https://youtu.be/LtzgAqzXAM8?t=47";
    let (start, end) = default_range(url, None, None);
    let t0 = std::time::Instant::now();
    let last = std::sync::Mutex::new(String::new());
    let r = engine
        .isolate_voices(
            &IsolationRequest {
                url: url.into(),
                start_secs: start,
                end_secs: end,
                language: Some("fr".into()),
                despite_memory: false,
            },
            &|p| {
                let line = format!("{:?}", p.stage);
                let mut l = last.lock().unwrap();
                if *l != line {
                    eprintln!("… {line} (about {:?} s left)", p.remaining_secs);
                    *l = line;
                }
            },
            &cancel,
        )
        .await
        .expect("isolation");
    println!(
        "{} voice(s), {} set aside, method {}, {:.0} s in all (download {:.1}, separation {:.1}, detection {:.1}, transcripts {:.1}){}",
        r.voices.len(),
        r.discarded.len(),
        r.method.diarisation,
        t0.elapsed().as_secs_f64(),
        r.timings.download_secs,
        r.timings.separate_secs,
        r.timings.detect_secs,
        r.timings.transcribe_secs,
        r.sortformer_speakers.map_or(String::new(), |n| format!(
            ", Sortformer: {n} speakers, {:.1} s overlapped",
            r.overlap_secs.unwrap_or(0.0)
        ))
    );
    let clock = |s: f64| format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0);
    for v in &r.voices {
        println!(
            "== Voix {}: {:.1} s of speech, {} words, pitch {:?} Hz ({})",
            v.number,
            v.speech_secs,
            v.words,
            v.pitch_hz,
            v.pitch_hint.as_deref().unwrap_or("?")
        );
        let rr = |rs: &[(f64, f64)]| {
            rs.iter()
                .map(|(a, b)| format!("{}-{}", clock(*a), clock(*b)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        println!("   ranges: {}", rr(&v.ranges));
        println!(
            "   excerpt {:.1} s: {}",
            v.excerpt.secs,
            rr(&v.excerpt.ranges)
        );
        println!(
            "   reference {:.1} s: {}",
            v.reference.secs,
            rr(&v.reference.ranges)
        );
        println!(
            "   transcript: {}",
            v.reference.transcript.as_deref().unwrap_or("-")
        );
    }
    for d in &r.discarded {
        println!(
            "-- set aside ({:?}): {:.1} s, pitch {}",
            d.reason,
            d.speech_secs,
            d.pitch_hint.as_deref().unwrap_or("?")
        );
    }
    println!(
        "files: {}",
        cs_engine::isolate::cache_dir(&root, &r.id).display()
    );
}
