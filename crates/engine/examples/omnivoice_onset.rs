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

//! The start of OmniVoice sentences (hypotheses c and d of the "bruits
//! parasites en début de phrase", 2026-11-26): the same short sentences,
//! twice each, with the normal profile (16 steps) and the fast one (10
//! steps, guidance 2.5), per voice; on each clip the first sample, the
//! level of its first 50 / 150 / 300 ms against its loud frames, the speech
//! onset, an early burst followed by a gap (junk before the first word),
//! and whether the speech-to-text model hears the sentence's first word
//! first.
//!
//! Needs OmniVoice in memory (2 to 4 GB): **run it with the app closed**.
//! The app's data is only read: voices are copied, models, environments and
//! runtimes linked into `--root`.
//!
//! ```sh
//! cargo run --release -p cs-engine --features metal --example omnivoice_onset -- \
//!   --app-data "$HOME/Library/Application Support/com.clonestudio.app.first-run" \
//!   --root /tmp/onset-root --out /tmp/onset-out \
//!   --voice 01a217fb5c7986d0257e --voice 01a2190c0c4c9af583c7 --reps 2
//! ```

use cs_engine::reference_edges::{FRAME_SECS, frame_db};
use cs_engine::zonos::audio::{read_wav, resample};
use cs_engine::{Engine, EngineOptions, GenerateOptions, Transcriber};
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

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace(['’', '\''], " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn link(from: &Path, to: &Path) {
    if to.exists() || !from.exists() {
        return;
    }
    std::fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
    #[cfg(unix)]
    std::os::unix::fs::symlink(from, to).expect("link");
    #[cfg(not(unix))]
    std::fs::hard_link(from, to)
        .or_else(|_| std::fs::copy(from, to).map(|_| ()))
        .expect("link");
}

/// (first sample, 0-50, 0-150, 0-300 ms in dB, onset s, burst then gap).
fn onset(samples: &[f32], rate: u32) -> (f32, f32, f32, f32, Option<f64>, bool) {
    let db = frame_db(samples, rate);
    let mean = |ms: f64| {
        let n = ((ms / 1000.0) / FRAME_SECS) as usize;
        let v: Vec<f32> = db.iter().take(n).copied().collect();
        10.0 * (v.iter().map(|d| 10f32.powf(d / 10.0)).sum::<f32>() / v.len().max(1) as f32).log10()
    };
    let on = db
        .iter()
        .position(|d| *d > -20.0)
        .map(|i| i as f64 * FRAME_SECS);
    let mut run = 0;
    let mut gap = false;
    for (i, d) in db.iter().enumerate().take((0.6 / FRAME_SECS) as usize) {
        if *d < -35.0 {
            run += 1;
            if run >= 3 && db[..i].iter().any(|x| *x > -25.0) {
                gap = true;
                break;
            }
        } else {
            run = 0;
        }
    }
    (
        samples.first().copied().unwrap_or(0.0),
        mean(50.0),
        mean(150.0),
        mean(300.0),
        on,
        gap,
    )
}

#[tokio::main]
async fn main() {
    let app = PathBuf::from(arg("--app-data").expect("--app-data DIR (read only)"));
    let root = PathBuf::from(arg("--root").expect("--root DIR"));
    let out = PathBuf::from(arg("--out").expect("--out DIR"));
    let voices = args("--voice");
    let reps: usize = arg("--reps").map_or(2, |r| r.parse().expect("--reps N"));
    let stt = arg("--stt").unwrap_or_else(|| "qwen3-asr-0.6b-q8_0".into());
    assert!(!root.starts_with(&app), "never use the app's data as root");
    std::fs::create_dir_all(&out).expect("out");
    for d in [
        "models",
        "sidecar",
        "python",
        "python-envs",
        "runtimes",
        "uv",
    ] {
        link(&app.join(d), &root.join(d));
    }
    for v in &voices {
        let to = root.join("voices").join(v);
        std::fs::create_dir_all(&to).expect("voice dir");
        for f in std::fs::read_dir(app.join("voices").join(v))
            .expect("voice")
            .flatten()
        {
            let _ = std::fs::copy(f.path(), to.join(f.file_name()));
        }
    }
    let transcriber = Transcriber::new(root.join("models"));
    let stt_ok = transcriber.select(&stt).is_ok();
    let engine = Engine::new(&root, EngineOptions::default());
    let profiles = [
        (
            "normal-16",
            GenerateOptions {
                num_step: Some(16),
                ..Default::default()
            },
        ),
        (
            "fast-10",
            GenerateOptions {
                num_step: Some(10),
                guidance_scale: Some(2.5),
                ..Default::default()
            },
        ),
    ];
    println!(
        "voice | profile | clips | first sample ≠ 0 | 0-50 ms | 0-150 ms | onset median | burst+gap | first word wrong"
    );
    let said = sentences::lines("assistant_onsets");
    for v in &voices {
        let voice = engine.voice(v).await.expect("voice");
        for (name, opts) in &profiles {
            let (mut n, mut nonzero, mut gaps, mut wrong) = (0, 0, 0, 0);
            let (mut a50, mut a150) = (0.0f32, 0.0f32);
            let mut onsets = Vec::new();
            for rep in 0..reps {
                for (i, text) in said.iter().enumerate() {
                    let wav = out.join(format!("{v}-{name}-{rep}-{i:02}.wav"));
                    engine
                        .generate_speech(v, text, &wav, *opts, &|_| {})
                        .await
                        .expect("generate");
                    let m = read_wav(&wav).expect("read");
                    let (first, d50, d150, _d300, on, gap) = onset(&m.samples, m.rate);
                    n += 1;
                    if first.abs() > 1e-3 {
                        nonzero += 1;
                    }
                    if gap {
                        gaps += 1;
                    }
                    a50 += d50;
                    a150 += d150;
                    if let Some(o) = on {
                        onsets.push(o);
                    }
                    if stt_ok {
                        let s16 = resample(&m, 16_000).expect("resample");
                        let heard = transcriber
                            .transcribe(&s16.samples, Some(&voice.language))
                            .map(|t| t.text)
                            .unwrap_or_default();
                        if words(&heard).first() != words(text).first() {
                            wrong += 1;
                        }
                        println!("  {name} {rep} {i:02} heard: {}", heard.trim());
                    }
                }
            }
            onsets.sort_by(f64::total_cmp);
            println!(
                "{} | {name} | {n} | {nonzero} | {:.1} dB | {:.1} dB | {:.2} s | {gaps} | {}",
                voice.name,
                a50 / n as f32,
                a150 / n as f32,
                onsets.get(onsets.len() / 2).copied().unwrap_or(0.0),
                if stt_ok {
                    wrong.to_string()
                } else {
                    "-".into()
                }
            );
        }
    }
}
