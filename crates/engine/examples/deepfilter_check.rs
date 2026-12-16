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

//! DeepFilterNet 3 through the app's code path (`clean::deepfilter`) on a
//! real clip, with the denoise trial's measurements (same definitions as its
//! `scripts/analyze.py`: 20 ms Hann frames every 10 ms at 44.1 kHz; speech
//! and gaps taken from a mask clip; bands under speech and in gaps).
//!
//! ```sh
//! cargo run -p cs-engine --release --features metal --example deepfilter_check -- \
//!     --model ~/Dev/denoise-trial/downloads/deepfilter-model/DeepFilterNet3_onnx.tar.gz \
//!     --listen ~/Dev/denoise-trial/listen \
//!     [--out ~/Dev/denoise-trial/listen/ref_C_app_deepfilter.wav]
//! ```
//!
//! `--listen` holds the trial's references: `ref_A_original.wav` (the
//! excerpt), `ref_E_musique_forte.wav` (its music raised by 20 dB),
//! `ref_D2_melroformer_deepfilter.wav` (the mask), and the trial's own
//! DeepFilterNet outputs `ref_C_deepfilter.wav` and
//! `ref_G_musique_forte_deepfilter_seul.wav`, measured first so that these
//! numbers can be checked against RESULTS.md. Reads only, except `--out`,
//! written as 32-bit float.

use cs_engine::clean::deepfilter::{DfSettings, FrameFilter, TractFilter, denoise};
use cs_engine::zonos::audio::{read_wav, resample};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

const SR: u32 = 44_100;
const FRAME: usize = 882; // 20 ms
const HOP: usize = 441; // 10 ms
const BANDS: [(f32, f32); 7] = [
    (0.0, 100.0),
    (100.0, 300.0),
    (300.0, 1000.0),
    (1000.0, 3000.0),
    (3000.0, 6000.0),
    (6000.0, 11000.0),
    (11000.0, 22050.0),
];

fn db(v: f64) -> f64 {
    10.0 * v.max(1e-20).log10()
}

struct Spec {
    /// Power per frame and bin.
    s: Vec<Vec<f64>>,
    /// Frame energy, dB.
    e: Vec<f64>,
}

fn stft(x: &[f32]) -> Spec {
    let mut planner = realfft::RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(FRAME);
    let w: Vec<f64> = (0..FRAME)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (FRAME - 1) as f64).cos())
        .collect();
    let w2: f64 = w.iter().map(|v| v * v).sum();
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let (mut s, mut e) = (Vec::new(), Vec::new());
    let mut start = 0;
    while start + FRAME <= x.len() {
        for i in 0..FRAME {
            input[i] = f64::from(x[start + i]) * w[i];
        }
        fft.process(&mut input, &mut output).unwrap();
        let p: Vec<f64> = output.iter().map(|c| c.norm_sqr() / w2).collect();
        e.push(db(p.iter().sum::<f64>() * 2.0 / FRAME as f64));
        s.push(p);
        start += HOP;
    }
    Spec { s, e }
}

fn percentile(v: &[f64], q: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    // numpy's linear interpolation
    let pos = q / 100.0 * (s.len() - 1) as f64;
    let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
    s[lo] + (s[hi] - s[lo]) * (pos - lo as f64)
}

/// The trial's `speech_mask`: speech within 35 dB of the 95th percentile;
/// gaps are runs of at least 60 ms of non-speech, 20 ms off each end.
fn speech_mask(e: &[f64]) -> (Vec<bool>, Vec<bool>) {
    let thr = percentile(e, 95.0) - 35.0;
    let sp: Vec<bool> = e.iter().map(|v| *v > thr).collect();
    let mut gap = vec![false; sp.len()];
    let mut i = 0;
    while i < sp.len() {
        if sp[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < sp.len() && !sp[j] {
            j += 1;
        }
        if j - i >= 6 {
            for g in gap.iter_mut().take(j - 2).skip(i + 2) {
                *g = true;
            }
        }
        i = j;
    }
    (sp, gap)
}

struct Measure {
    peak_dbfs: f64,
    rms_dbfs: f64,
    speech_db: f64,
    gap_db: f64,
    bands_speech: Vec<f64>,
}

fn measure(x: &[f32], mask: &(Vec<bool>, Vec<bool>)) -> Measure {
    let Spec { s, e } = stft(x);
    let n = s.len().min(mask.0.len());
    let mean_db = |sel: &[bool]| {
        let v: Vec<f64> = (0..n)
            .filter(|&i| sel[i])
            .map(|i| 10f64.powf(e[i] / 10.0))
            .collect();
        db(v.iter().sum::<f64>() / v.len().max(1) as f64)
    };
    let bin_hz = SR as f32 / FRAME as f32;
    let bands_speech = BANDS
        .iter()
        .map(|&(lo, hi)| {
            let v: Vec<f64> = (0..n)
                .filter(|&i| mask.0[i])
                .map(|i| {
                    s[i].iter()
                        .enumerate()
                        .filter(|(k, _)| {
                            let f = *k as f32 * bin_hz;
                            f >= lo && f < hi
                        })
                        .map(|(_, p)| p)
                        .sum::<f64>()
                })
                .collect();
            db(v.iter().sum::<f64>() / v.len().max(1) as f64)
        })
        .collect();
    let peak = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let ms = x.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / x.len() as f64;
    Measure {
        peak_dbfs: db(f64::from(peak).powi(2)),
        rms_dbfs: db(ms),
        speech_db: mean_db(&mask.0),
        gap_db: mean_db(&mask.1),
        bands_speech,
    }
}

/// Lag (samples) of the best cross-correlation of `b` against `a`.
fn lag(a: &[f32], b: &[f32]) -> i64 {
    let c = |l: i64| -> f64 {
        (500..a.len() - 500)
            .map(|i| f64::from(a[i]) * f64::from(b[(i as i64 + l) as usize]))
            .sum()
    };
    (-200i64..=200)
        .max_by(|&x, &y| c(x).total_cmp(&c(y)))
        .unwrap()
}

fn load(path: &Path) -> Vec<f32> {
    let m = read_wav(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if m.rate == SR {
        m.samples
    } else {
        resample(&m, SR).unwrap().samples
    }
}

fn row(label: &str, m: &Measure, reference: &Measure, extra: &str) {
    let removed: Vec<String> = m
        .bands_speech
        .iter()
        .zip(&reference.bands_speech)
        .map(|(v, r)| format!("{:5.2}", r - v))
        .collect();
    println!(
        "{label:<34} peak {:6.2}  rms {:6.2}  gaps {:6.1}  speech-gaps {:5.1}  removed under speech by band [{}] {extra}",
        m.peak_dbfs,
        m.rms_dbfs,
        m.gap_db,
        m.speech_db - m.gap_db,
        removed.join(" ")
    );
}

fn main() {
    let mut model = None;
    let mut listen = None;
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().map(PathBuf::from);
        match a.as_str() {
            "--model" => model = v,
            "--listen" => listen = v,
            "--out" => out = v,
            _ => panic!("unknown argument {a}"),
        }
    }
    let model = model.expect("--model");
    let listen = listen.expect("--listen");
    let a = load(&listen.join("ref_A_original.wav"));
    let e_loud = load(&listen.join("ref_E_musique_forte.wav"));
    let d2 = load(&listen.join("ref_D2_melroformer_deepfilter.wav"));
    let mask = speech_mask(&stft(&d2).e);
    println!(
        "bands {:?} Hz; speech {:.2} s, gaps {:.2} s",
        BANDS,
        mask.0.iter().filter(|v| **v).count() as f64 * 0.01,
        mask.1.iter().filter(|v| **v).count() as f64 * 0.01
    );
    let ma = measure(&a, &mask);
    println!("\n-- the trial's files (removed: against A)");
    row("A original", &ma, &ma, "");
    for (name, file) in [
        ("C trial deep-filter -D", "ref_C_deepfilter.wav"),
        ("E loud music", "ref_E_musique_forte.wav"),
        (
            "G trial E -> deep-filter -D",
            "ref_G_musique_forte_deepfilter_seul.wav",
        ),
    ] {
        row(name, &measure(&load(&listen.join(file)), &mask), &ma, "");
    }

    // The app's default first, then the attenuation limit swept on the
    // binary's thresholds, then libDF's own thresholds for comparison.
    let variants: Vec<(String, DfSettings)> = {
        let mut v = vec![("app default".to_string(), DfSettings::CONSERVATIVE)];
        for lim in [100.0, 30.0, 24.0, 18.0, 12.0] {
            v.push((
                format!("binary thresholds, limit {lim}"),
                DfSettings {
                    atten_lim_db: lim,
                    ..DfSettings::BINARY_DEFAULTS
                },
            ));
        }
        for lim in [100.0, 24.0] {
            v.push((
                format!("libDF thresholds, limit {lim}"),
                DfSettings {
                    atten_lim_db: lim,
                    min_db_thresh: -10.0,
                    max_db_erb_thresh: 30.0,
                    max_db_df_thresh: 20.0,
                    post_filter_beta: 0.0,
                },
            ));
        }
        v
    };
    let cancel = CancellationToken::new();
    for (clip_name, clip) in [("A", &a), ("E", &e_loud)] {
        println!("\n-- the app's pipeline on {clip_name} (removed: against A)");
        for (name, s) in &variants {
            let t0 = Instant::now();
            let mut f = TractFilter::load(&model, s).unwrap();
            let load_secs = t0.elapsed().as_secs_f64();
            let t1 = Instant::now();
            let y = denoise(&mut f, clip, SR, &|_| {}, &cancel).unwrap();
            let secs = t1.elapsed().as_secs_f64();
            assert_eq!(y.len(), clip.len());
            let m = measure(&y, &mask);
            let mc = measure(clip, &mask);
            row(
                &format!("{clip_name} {name}"),
                &m,
                &ma,
                &format!(
                    "| speech level vs input {:+.2} dB, lag {}, load {load_secs:.2} s, run {secs:.2} s",
                    m.speech_db - mc.speech_db,
                    lag(clip, &y)
                ),
            );
        }
    }

    // What the app does, through the cleaner itself, and the file for the
    // user's ear.
    let t0 = Instant::now();
    let mut f = TractFilter::load(&model, &DfSettings::CONSERVATIVE).unwrap();
    let (hop, delay) = (f.hop(), f.delay());
    let y = denoise(&mut f, &a, SR, &|_| {}, &cancel).unwrap();
    let total = t0.elapsed().as_secs_f64();
    let m = measure(&y, &mask);
    println!(
        "\napp default on A: {:.2} s for {:.2} s of audio (load included), hop {hop}, delay {delay}; \
         {} samples in, {} out; lag {}; peak {:.2} dBFS",
        total,
        a.len() as f64 / f64::from(SR),
        a.len(),
        y.len(),
        lag(&a, &y),
        m.peak_dbfs
    );
    // Hot input: A normalised to 0 dBFS.
    let peak = a.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let hot: Vec<f32> = a.iter().map(|s| s / peak).collect();
    let mut f = TractFilter::load(&model, &DfSettings::CONSERVATIVE).unwrap();
    let yh = denoise(&mut f, &hot, SR, &|_| {}, &cancel).unwrap();
    let ph = yh.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    let over = yh.iter().filter(|s| s.abs() >= 1.0).count();
    println!(
        "A normalised to 0 dBFS: output peak {:.3} dBFS, {over} samples at or over full scale",
        20.0 * ph.log10()
    );
    if let Some(path) = out {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: SR,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for s in &y {
            w.write_sample(*s).unwrap();
        }
        w.finalize().unwrap();
        println!("wrote {}", path.display());
    }
}
