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

//! Does OmniVoice's voice design work in French? Generates candidate
//! ready-made voices (`design.rs`) in French and English and measures what
//! can be measured without ears: intelligibility (the active Whisper model
//! through the engine's `Transcriber`, word error rate against the
//! sentence), duration, clipping, pitch (median F0), and stability (the
//! same seed twice; another seed). Then adopts one preview as a voice and
//! generates with it, to check the voice stays the same.
//!
//! Uses an existing setup read-only: `--root` is a trial data directory
//! whose `sidecar/.venv` and `models/{omnivoice,whisper}` are symlinks to
//! an installed app's (see `--setup-from`). One generation at a time.
//!
//! ```sh
//! cargo run -p cs-engine --release --features metal --example voice_design_trial -- \
//!     --root ~/Dev/voice-design-trial/root --out ~/Dev/voice-design-trial/out \
//!     --setup-from "$HOME/Library/Application Support/com.clonestudio.app"
//! ```

use cs_engine::design::{Age, Gender, Pitch, VoiceSpec, design_text};
use cs_engine::tts::{DesignRequest, TtsEngine};
use cs_engine::zonos::audio::{Mono, read_wav, resample};
use cs_engine::{Engine, EngineOptions, GenerateOptions};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[path = "sentences/mod.rs"]
mod sentences;

struct Cand {
    id: &'static str,
    spec: VoiceSpec,
    seed: u32,
}

fn cands() -> Vec<Cand> {
    use Age::*;
    use Gender::*;
    let c = |id, g, a, p, seed| Cand {
        id,
        spec: VoiceSpec::new(g, Some(a), p),
        seed,
    };
    vec![
        c("woman-young", Female, YoungAdult, None, 11),
        c("woman-middle", Female, MiddleAged, None, 12),
        c("woman-low", Female, MiddleAged, Some(Pitch::Low), 13),
        c("woman-high", Female, YoungAdult, Some(Pitch::High), 15),
        c("woman-elderly", Female, Elderly, None, 14),
        c("man-young", Male, YoungAdult, None, 21),
        c("man-middle", Male, MiddleAged, None, 22),
        c("man-low", Male, MiddleAged, Some(Pitch::Low), 23),
        c("man-high", Male, YoungAdult, Some(Pitch::High), 25),
        c("man-elderly", Male, Elderly, None, 24),
        // Second chances for the low pitches, which failed above.
        c("woman-low2", Female, MiddleAged, Some(Pitch::Low), 33),
        c(
            "woman-verylow",
            Female,
            MiddleAged,
            Some(Pitch::VeryLow),
            34,
        ),
        c("man-low2", Male, MiddleAged, Some(Pitch::Low), 43),
        c("man-verylow", Male, MiddleAged, Some(Pitch::VeryLow), 44),
    ]
}

struct Row {
    lang: String,
    id: String,
    instruct: String,
    seed: u32,
    secs: f64,
    gen_secs: f64,
    peak: f32,
    clipped: f64,
    f0: Option<f32>,
    wer: f64,
    text: String,
    file: PathBuf,
    bands: Vec<f32>,
}

fn arg(name: &str) -> Option<String> {
    let mut it = std::env::args();
    while let Some(a) = it.next() {
        if a == name {
            return it.next();
        }
    }
    None
}

fn link(src: &Path, dst: &Path) {
    if dst.exists() || dst.symlink_metadata().is_ok() {
        return;
    }
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(src, dst).unwrap();
    // File symlinks need developer mode on Windows: a hard link, else a copy.
    #[cfg(not(unix))]
    std::fs::hard_link(src, dst)
        .or_else(|_| std::fs::copy(src, dst).map(|_| ()))
        .unwrap();
}

/// Free + inactive + speculative + purgeable pages (macOS `vm_stat`), GB.
fn available_gb() -> f64 {
    let out = std::process::Command::new("vm_stat").output().unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    let page = 16384.0;
    s.lines()
        .filter(|l| {
            [
                "Pages free",
                "Pages inactive",
                "Pages speculative",
                "Pages purgeable",
            ]
            .iter()
            .any(|k| l.starts_with(k))
        })
        .filter_map(|l| {
            l.rsplit(' ')
                .next()?
                .trim_end_matches('.')
                .parse::<f64>()
                .ok()
        })
        .sum::<f64>()
        * page
        / 1e9
}

fn wait_for_memory(gb: f64) {
    loop {
        let a = available_gb();
        if a >= gb {
            return;
        }
        eprintln!("only {a:.1} GB available, waiting for {gb:.1} GB…");
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}

fn words(s: &str) -> Vec<String> {
    cs_engine::stt::junk::normalise(s)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

fn wer(reference: &str, hyp: &str) -> f64 {
    let (r, h) = (words(reference), words(hyp));
    let mut d: Vec<usize> = (0..=h.len()).collect();
    for i in 1..=r.len() {
        let mut prev = d[0];
        d[0] = i;
        for j in 1..=h.len() {
            let cur = d[j];
            d[j] = if r[i - 1] == h[j - 1] {
                prev
            } else {
                1 + prev.min(d[j]).min(d[j - 1])
            };
            prev = cur;
        }
    }
    d[h.len()] as f64 / r.len().max(1) as f64
}

/// Median F0 of voiced 40 ms frames (normalised autocorrelation, 60 to
/// 500 Hz, voiced when the peak is over 0.6 and the frame is within 30 dB
/// of the loudest).
fn median_f0(m: &Mono) -> Option<f32> {
    let sr = m.rate as usize;
    let (win, hop) = (sr * 40 / 1000, sr / 100);
    let (lo, hi) = (sr / 500, sr / 60);
    let x = &m.samples;
    let energies: Vec<f32> = (0..x.len().saturating_sub(win))
        .step_by(hop)
        .map(|s| x[s..s + win].iter().map(|v| v * v).sum::<f32>() / win as f32)
        .collect();
    let max_e = energies.iter().cloned().fold(0.0, f32::max);
    let mut f0s = Vec::new();
    for (k, s) in (0..x.len().saturating_sub(win + hi))
        .step_by(hop)
        .enumerate()
    {
        if energies.get(k).is_none_or(|e| *e < max_e * 1e-3) {
            continue;
        }
        let f = &x[s..s + win];
        let e0: f32 = f.iter().map(|v| v * v).sum();
        let mut best = (0.0f32, 0usize);
        for lag in lo..=hi {
            let g = &x[s + lag..s + lag + win];
            let num: f32 = f.iter().zip(g).map(|(a, b)| a * b).sum();
            let el: f32 = g.iter().map(|v| v * v).sum();
            let r = num / (e0 * el).sqrt().max(1e-12);
            if r > best.0 {
                best = (r, lag);
            }
        }
        if best.0 > 0.6 {
            f0s.push(sr as f32 / best.1 as f32);
        }
    }
    if f0s.len() < 20 {
        return None;
    }
    f0s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    Some(f0s[f0s.len() / 2])
}

/// Long-term spectrum in 24 log bands (80 Hz to 8 kHz), dB, level-normalised:
/// a rough voice timbre to compare two samples.
fn bands(m: &Mono) -> Vec<f32> {
    use realfft::RealFftPlanner;
    let n = 2048;
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut acc = vec![0f64; n / 2 + 1];
    let hann: Vec<f32> = (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())
        .collect();
    let mut frames = 0;
    for s in (0..m.samples.len().saturating_sub(n)).step_by(n / 2) {
        let mut buf: Vec<f32> = m.samples[s..s + n]
            .iter()
            .zip(&hann)
            .map(|(a, w)| a * w)
            .collect();
        let mut out = fft.make_output_vec();
        fft.process(&mut buf, &mut out).unwrap();
        for (a, c) in acc.iter_mut().zip(&out) {
            *a += c.norm_sqr() as f64;
        }
        frames += 1;
    }
    let edges: Vec<f64> = (0..=24)
        .map(|i| 80.0 * (8000.0f64 / 80.0).powf(i as f64 / 24.0))
        .collect();
    let bin = |f: f64| ((f / m.rate as f64) * n as f64) as usize;
    let mut db: Vec<f32> = edges
        .windows(2)
        .map(|w| {
            let (a, b) = (bin(w[0]), bin(w[1]).max(bin(w[0]) + 1));
            let p: f64 = acc[a..b].iter().sum::<f64>() / ((b - a) as f64 * frames.max(1) as f64);
            (10.0 * (p + 1e-12).log10()) as f32
        })
        .collect();
    let mean = db.iter().sum::<f32>() / db.len() as f32;
    db.iter_mut().for_each(|v| *v -= mean);
    db
}

fn band_dist(a: &[f32], b: &[f32]) -> f32 {
    (a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() / a.len() as f32).sqrt()
}

async fn analyse(engine: &Engine, lang: &str, text: &str, path: &Path) -> (Mono, String, f64) {
    let m = read_wav(path).unwrap();
    let s16 = resample(&m, 16_000).unwrap();
    let t = engine
        .transcribe(s16.samples, Some(lang.to_string()))
        .await
        .unwrap()
        .text;
    let w = wer(text, &t);
    (m, t, w)
}

#[tokio::main]
async fn main() {
    let root = PathBuf::from(arg("--root").expect("--root"));
    let out = PathBuf::from(arg("--out").expect("--out"));
    if let Some(from) = arg("--setup-from").map(PathBuf::from) {
        link(&from.join("sidecar/.venv"), &root.join("sidecar/.venv"));
        let inst = root.join("sidecar/.installed");
        if !inst.exists() {
            std::fs::copy(from.join("sidecar/.installed"), &inst).unwrap();
        }
        link(
            &from.join("models/omnivoice"),
            &root.join("models/omnivoice"),
        );
        link(&from.join("models/whisper"), &root.join("models/whisper"));
    }
    let langs: Vec<String> = arg("--langs")
        .unwrap_or("fr,en".into())
        .split(',')
        .map(String::from)
        .collect();
    let only: Option<Vec<String>> = arg("--only").map(|s| s.split(',').map(String::from).collect());
    std::fs::create_dir_all(&out).unwrap();
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|l| eprintln!("  [sidecar] {l}"));
    let engine = Engine::new(
        &root,
        EngineOptions {
            log: Some(log),
            ..Default::default()
        },
    );
    wait_for_memory(4.5);
    let mut rows: Vec<Row> = Vec::new();
    let synth = |spec: VoiceSpec, seed: u32, lang: &str, file: PathBuf| {
        let tts = engine.tts().clone();
        let lang = lang.to_string();
        async move {
            let req = DesignRequest {
                text: design_text(&lang).unwrap().into(),
                language: lang,
                instruct: spec.instruct(),
                seed,
                output_wav: file,
            };
            let t = Instant::now();
            tts.design(&req, &|_| {}).await.unwrap();
            t.elapsed().as_secs_f64()
        }
    };
    let candidates = cands();
    for lang in &langs {
        let text = design_text(lang).unwrap();
        for c in &candidates {
            if only.as_ref().is_some_and(|o| !o.iter().any(|x| x == c.id)) {
                continue;
            }
            let file = out.join(format!("{lang}_{}_seed{}.wav", c.id, c.seed));
            let gen_secs = if file.exists() {
                0.0
            } else {
                synth(c.spec, c.seed, lang, file.clone()).await
            };
            let (m, t, w) = analyse(&engine, lang, text, &file).await;
            let peak = m.samples.iter().fold(0f32, |a, v| a.max(v.abs()));
            let clipped = m.samples.iter().filter(|v| v.abs() >= 0.999).count() as f64
                / m.samples.len() as f64;
            let row = Row {
                lang: lang.clone(),
                id: c.id.into(),
                instruct: c.spec.instruct(),
                seed: c.seed,
                secs: m.duration_secs(),
                gen_secs,
                peak,
                clipped,
                f0: median_f0(&m),
                wer: w,
                text: t,
                file,
                bands: bands(&m),
            };
            println!(
                "{lang} {:<14} {:>5.1}s gen {:>5.1}s peak {:.2} F0 {:>5} WER {:>4.0}%  {}",
                row.id,
                row.secs,
                row.gen_secs,
                row.peak,
                row.f0.map(|f| format!("{f:.0}")).unwrap_or("-".into()),
                row.wer * 100.0,
                row.text
            );
            rows.push(row);
        }
    }

    // Stability, French: the same seed again, then two other seeds.
    let mut stab = String::new();
    let fr_text = design_text("fr").unwrap();
    for c in candidates
        .iter()
        .filter(|c| ["woman-young", "man-middle", "woman-elderly"].contains(&c.id))
    {
        let Some(base) = rows.iter().find(|r| r.lang == "fr" && r.id == c.id) else {
            continue;
        };
        let again = out.join(format!("stability/fr_{}_seed{}_again.wav", c.id, c.seed));
        std::fs::create_dir_all(again.parent().unwrap()).unwrap();
        if !again.exists() {
            synth(c.spec, c.seed, "fr", again.clone()).await;
        }
        let (m, _, w) = analyse(&engine, "fr", fr_text, &again).await;
        let a = read_wav(&base.file).unwrap();
        let same = a.samples == m.samples;
        let maxdiff = if a.samples.len() == m.samples.len() {
            a.samples
                .iter()
                .zip(&m.samples)
                .fold(0f32, |x, (p, q)| x.max((p - q).abs()))
        } else {
            f32::NAN
        };
        let _ = writeln!(
            stab,
            "| {} | same seed {} again | {} | {:.1} s vs {:.1} s | {} vs {} | {:.1} | {:.0} % |",
            c.id,
            c.seed,
            if same {
                "identical samples".to_string()
            } else {
                format!("max sample difference {maxdiff:.3}")
            },
            a.duration_secs(),
            m.duration_secs(),
            base.f0.map(|f| format!("{f:.0}")).unwrap_or("-".into()),
            median_f0(&m)
                .map(|f| format!("{f:.0}"))
                .unwrap_or("-".into()),
            band_dist(&base.bands, &bands(&m)),
            w * 100.0
        );
        for s2 in [c.seed + 100, c.seed + 200] {
            let other = out.join(format!("stability/fr_{}_seed{s2}.wav", c.id));
            if !other.exists() {
                synth(c.spec, s2, "fr", other.clone()).await;
            }
            let (m, _, w) = analyse(&engine, "fr", fr_text, &other).await;
            let _ = writeln!(
                stab,
                "| {} | other seed {s2} | - | {:.1} s vs {:.1} s | {} vs {} | {:.1} | {:.0} % |",
                c.id,
                a.duration_secs(),
                m.duration_secs(),
                base.f0.map(|f| format!("{f:.0}")).unwrap_or("-".into()),
                median_f0(&m)
                    .map(|f| format!("{f:.0}"))
                    .unwrap_or("-".into()),
                band_dist(&base.bands, &bands(&m)),
                w * 100.0
            );
        }
    }

    // Adopt one preview as a voice and speak with it: the voice should
    // keep the preview's pitch and stay intelligible.
    let mut adopt = String::new();
    if langs.iter().any(|l| l == "fr") && std::env::args().all(|a| a != "--no-adopt") {
        for (id, spec, seed) in [
            (
                "woman-young",
                VoiceSpec::new(Gender::Female, Some(Age::YoungAdult), None),
                11,
            ),
            (
                "man-middle",
                VoiceSpec::new(Gender::Male, Some(Age::MiddleAged), None),
                22,
            ),
        ] {
            let p = engine
                .design_voice(spec, seed, "fr", &|_| {})
                .await
                .unwrap();
            let v = engine
                .adopt_designed_voice(&p.id, &format!("Essai {id}"), &|_| {})
                .await
                .unwrap();
            let line = sentences::one("design_news");
            let line = line.as_str();
            let mut f0s = Vec::new();
            let mut wers = Vec::new();
            for k in 0..2 {
                let f = out.join(format!("adopted/fr_{id}_voice_{k}.wav"));
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                engine
                    .generate_speech(&v.id, line, &f, GenerateOptions::default(), &|_| {})
                    .await
                    .unwrap();
                let (m, _, w) = analyse(&engine, "fr", line, &f).await;
                f0s.push(median_f0(&m));
                wers.push(w);
            }
            let base = rows.iter().find(|r| r.lang == "fr" && r.id == id);
            let _ = writeln!(
                adopt,
                "| {id} | {} | {} | {:.0} % / {:.0} % | `{}` |",
                base.and_then(|r| r.f0)
                    .map(|f| format!("{f:.0}"))
                    .unwrap_or("-".into()),
                f0s.iter()
                    .map(|f| f.map(|f| format!("{f:.0}")).unwrap_or("-".into()))
                    .collect::<Vec<_>>()
                    .join(" / "),
                wers[0] * 100.0,
                wers[1] * 100.0,
                serde_json::to_string(&v.source).unwrap(),
            );
        }
    }

    let mut md = String::from(
        "| lang | card | instruct | seed | length | peak | clipped | median F0 | WER | Whisper heard |\n|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for r in &rows {
        let _ = writeln!(
            md,
            "| {} | {} | {} | {} | {:.1} s | {:.2} | {:.4} % | {} | {:.0} % | {} |",
            r.lang,
            r.id,
            r.instruct,
            r.seed,
            r.secs,
            r.peak,
            r.clipped * 100.0,
            r.f0.map(|f| format!("{f:.0} Hz")).unwrap_or("-".into()),
            r.wer * 100.0,
            r.text.replace('|', "/")
        );
    }
    md.push_str("\n### Stability (French)\n\n| card | run | samples | length | F0 (Hz) | spectrum distance (dB) | WER |\n|---|---|---|---|---|---|---|\n");
    md.push_str(&stab);
    md.push_str("\n### Adopted as a voice (French)\n\n| card | preview F0 | voice F0 (2 runs) | voice WER | source in voice.json |\n|---|---|---|---|---|\n");
    md.push_str(&adopt);
    // Timbre distances between cards (French), to see which ones differ.
    md.push_str("\n### Spectrum distance between French cards (dB)\n\n|");
    let fr: Vec<&Row> = rows.iter().filter(|r| r.lang == "fr").collect();
    for r in &fr {
        let _ = write!(md, " {} |", r.id);
    }
    md.push_str("\n|");
    md.push_str(&"---|".repeat(fr.len() + 1));
    md.push('\n');
    for a in &fr {
        let _ = write!(md, "| {} |", a.id);
        for b in &fr {
            let _ = write!(md, " {:.1} |", band_dist(&a.bands, &b.bands));
        }
        md.push('\n');
    }
    std::fs::write(out.join("measurements.md"), &md).unwrap();
    println!("\n{md}");
    engine.shutdown().await;
}
