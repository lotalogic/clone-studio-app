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

//! The in-process models through the engine's own install paths, on a data
//! root of your choice (never the app's): each speech-to-text model named
//! is installed from the registry (pinned file, resumable, hashed), made
//! the active one and run on the clips; then Sortformer diarises the clips
//! joined, and CAM++ embeds each clip (same speaker vs. different).
//!
//! ```sh
//! cargo run -p cs-engine --release --example models_smoke [--features vulkan] -- \
//!     <data root> <a.wav>[=<lang>] <b.wav>[=<lang>] [<stt model id>...]
//! ```
//!
//! `a.wav` and `b.wav`: two different speakers, mono WAV at any rate (16 kHz
//! is used as is), each with its language (default `en`). Without model ids: Parakeet TDT v3 and Whisper
//! large-v3-turbo q5_0. Models stay installed (remove them from Models).
//!
//! With `MODELS_SMOKE_STT_ONLY=1` the run stops after speech to text (no
//! Sortformer or CAM++ download), and any number of clips may be given:
//! every argument ending in `.wav` (with its optional `=<lang>`) is a clip,
//! the others are model ids.

use cs_engine::zonos::audio::{Mono, read_wav};
use cs_engine::{CancellationToken, Engine, EngineOptions};
use std::path::PathBuf;
use std::time::Instant;

fn to_16k(m: &Mono) -> Vec<f32> {
    if m.rate == 16_000 {
        return m.samples.clone();
    }
    resample_linear(&m.samples, m.rate)
}

/// Linear resampling: enough for a smoke run (the app resamples properly).
fn resample_linear(x: &[f32], rate: u32) -> Vec<f32> {
    let n = (x.len() as u64 * 16_000 / u64::from(rate)) as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * f64::from(rate) / 16_000.0;
            let (k, f) = (p as usize, (p - p.floor()) as f32);
            let a = x.get(k).copied().unwrap_or(0.0);
            let b = x.get(k + 1).copied().unwrap_or(a);
            a + (b - a) * f
        })
        .collect()
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 3 {
        eprintln!("usage: models_smoke <data root> <a.wav> <b.wav> [<stt model id>...]");
        std::process::exit(2);
    }
    let stt_only = std::env::var_os("MODELS_SMOKE_STT_ONLY").is_some();
    let root = PathBuf::from(&a[0]);
    let split = |s: &String| match s.rsplit_once('=') {
        Some((p, l)) if p.ends_with(".wav") => (p.to_string(), l.to_string()),
        _ => (s.clone(), "en".to_string()),
    };
    let is_clip = |s: &String| split(s).0.ends_with(".wav");
    let (clip_args, ids): (Vec<String>, Vec<String>) = if stt_only {
        a[1..].iter().cloned().partition(is_clip)
    } else {
        (a[1..3].to_vec(), a[3..].to_vec())
    };
    let (langs, clips): (Vec<String>, Vec<Mono>) = clip_args
        .iter()
        .map(|s| {
            let (p, l) = split(s);
            (l, read_wav(&PathBuf::from(p)).expect("a mono WAV"))
        })
        .unzip();
    let pcm: Vec<Vec<f32>> = clips.iter().map(to_16k).collect();
    let ids: Vec<String> = if !ids.is_empty() {
        ids
    } else {
        vec![
            "parakeet-tdt-0.6b-v3-q8_0".into(),
            "whisper-large-v3-turbo-q5_0".into(),
        ]
    };
    let engine = Engine::new(&root, EngineOptions::default());
    let cancel = CancellationToken::new();

    for id in &ids {
        let t = Instant::now();
        let last = std::sync::Mutex::new(0u64);
        engine
            .install_stt_model(
                id,
                &|p| {
                    if let (Some(d), Some(tot)) = (p.downloaded_bytes, p.total_bytes) {
                        let mut l = last.lock().unwrap();
                        if d >= *l + 100_000_000 || d == tot {
                            *l = d;
                            println!("  {id}: {:.0} / {:.0} MB", d as f64 / 1e6, tot as f64 / 1e6);
                        }
                    }
                },
                &cancel,
            )
            .await
            .expect("install");
        println!("{id}: installed in {:.1} s", t.elapsed().as_secs_f64());
        engine.select_stt_model(id).await.expect("select");
        for (i, p) in pcm.iter().enumerate() {
            let tr = engine
                .transcribe(p.clone(), Some(langs[i].clone()))
                .await
                .expect("transcribe");
            println!(
                "{id}: clip {i} [{}] ({:.2} s): {:?} (load {:?} s, inference {:.2} s)",
                langs[i], tr.audio_secs, tr.text, tr.load_secs, tr.transcribe_secs
            );
        }
        engine.unload_stt().await;
    }
    if stt_only {
        engine.shutdown().await;
        return;
    }

    // Sortformer on both clips joined, with a second of silence between.
    let t = Instant::now();
    engine
        .install_sortformer(&|_| {}, &cancel)
        .await
        .expect("Sortformer install");
    println!("Sortformer installed in {:.1} s", t.elapsed().as_secs_f64());
    let mut joined = pcm[0].clone();
    joined.extend(std::iter::repeat_n(0.0, 16_000));
    joined.extend_from_slice(&pcm[1]);
    let models = root.join("models");
    let t = Instant::now();
    let turns = tokio::task::spawn_blocking(move || {
        cs_engine::isolate::sortformer::diarise(&models, &joined)
    })
    .await
    .unwrap()
    .expect("diarise");
    println!(
        "Sortformer: {} turns, {} speakers (>= 1 s), in {:.2} s: {:?}",
        turns.len(),
        cs_engine::isolate::sortformer::speakers(&turns, 1.0),
        t.elapsed().as_secs_f64(),
        turns
            .iter()
            .map(|t| format!("{:.1}-{:.1}:{}", t.start, t.end, t.speaker))
            .collect::<Vec<_>>()
    );

    // CAM++: each clip, and each clip's halves.
    let speaker = engine.speaker().clone();
    let t = Instant::now();
    speaker
        .install(&|_| {}, &cancel)
        .await
        .expect("CAM++ install");
    println!("CAM++ installed in {:.1} s", t.elapsed().as_secs_f64());
    let mut embs = Vec::new();
    for (i, p) in pcm.iter().enumerate() {
        let half = p.len() / 2;
        for part in [&p[..half], &p[half..]] {
            let t = Instant::now();
            let e = speaker
                .embed(Mono {
                    samples: part.to_vec(),
                    rate: 16_000,
                })
                .await
                .expect("embed");
            println!(
                "CAM++: clip {i}, {:.2} s: {}-dim embedding in {:.2} s",
                part.len() as f64 / 16_000.0,
                e.len(),
                t.elapsed().as_secs_f64()
            );
            embs.push(e);
        }
    }
    let cos = cs_engine::speaker::cosine;
    println!(
        "CAM++ cosine: clip 0 halves {:.3}, clip 1 halves {:.3}, across clips {:.3} / {:.3}",
        cos(&embs[0], &embs[1]),
        cos(&embs[2], &embs[3]),
        cos(&embs[0], &embs[2]),
        cos(&embs[1], &embs[3]),
    );
    engine.shutdown().await;
}
