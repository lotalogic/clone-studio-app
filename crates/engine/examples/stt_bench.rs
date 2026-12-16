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

//! Speech-to-text measurements through the app's code path (`Transcriber`,
//! the registry, transcribe.cpp), one model in memory at a time: load time,
//! median transcription time over N runs for a ~2 s, ~10 s and ~30 s clip,
//! and a rough WER on a spread of clips. Read only: model files are linked
//! from where they are, never copied.
//!
//! ```sh
//! cargo run -p cs-engine --release --features metal --example stt_bench -- \
//!     --audio ~/Dev/parakeet-trial/audio/16k \
//!     --model whisper-large-v3-turbo-q5_0=~/…/ggml-large-v3-turbo-q5_0.bin \
//!     --model parakeet-tdt-0.6b-v3-q8_0=~/…/parakeet-tdt-0.6b-v3-Q8_0.gguf \
//!     [--runs 5] [--wer-clips 20] [--baseline whisper-rs=~/…/results/whisper-fr.jsonl]
//! ```
//!
//! `--audio`: 16 kHz mono 16-bit WAVs, each with a `<id>.json` holding the
//! reference `text`. `--baseline NAME=FILE`: per-clip texts of another run
//! (JSON lines with `clip` and `text`), scored on the same clips with the same
//! normalisation. WER here is "strict": lowercase, apostrophes and hyphens
//! as spaces, every other non-alphanumeric character dropped, numbers as
//! written; pooled over the clips (total edits / total reference words).

use cs_engine::Transcriber;
use cs_engine::stt::stt_model;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct Clip {
    id: String,
    secs: f64,
    samples: Vec<f32>,
    reference: String,
}

fn main() {
    let mut audio = None;
    let mut models: Vec<(String, PathBuf)> = Vec::new();
    let mut baselines: Vec<(String, PathBuf)> = Vec::new();
    let mut runs = 5usize;
    let mut wer_clips = 20usize;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--audio" => audio = Some(PathBuf::from(v())),
            "--model" => models.push(split(&v())),
            "--baseline" => baselines.push(split(&v())),
            "--runs" => runs = v().parse().expect("--runs N"),
            "--wer-clips" => wer_clips = v().parse().expect("--wer-clips N"),
            other => panic!("unknown argument {other}"),
        }
    }
    let audio = audio.expect("--audio DIR");
    let clips = load_clips(&audio);
    println!("{} clips in {}", clips.len(), audio.display());

    // ~2, ~10, ~30 s: the clip closest to each.
    let timed: Vec<&Clip> = [2.0, 10.0, 30.0]
        .iter()
        .map(|target| {
            clips
                .iter()
                .min_by(|a, b| (a.secs - target).abs().total_cmp(&(b.secs - target).abs()))
                .expect("no clips")
        })
        .collect();
    // An even spread over the clips sorted by id (the trial mixes app TTS
    // and macOS voices).
    let n = wer_clips.min(clips.len());
    let wer_set: Vec<&Clip> = (0..n).map(|i| &clips[i * clips.len() / n]).collect();
    println!(
        "timed clips: {}",
        timed
            .iter()
            .map(|c| format!("{} ({:.2} s)", c.id, c.secs))
            .collect::<Vec<_>>()
            .join(", ")
    );

    // A models root of links to the real files, at the registry's paths, so
    // the `Transcriber` sees them installed.
    let root = std::env::temp_dir().join(format!("cs-stt-bench-{}", std::process::id()));
    for (id, file) in &models {
        let m = stt_model(id).unwrap_or_else(|| panic!("unknown model {id}"));
        let link = m.path_in(&root);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(file, &link).unwrap();
        // File symlinks need developer mode on Windows: a hard link, else a
        // copy.
        #[cfg(not(unix))]
        std::fs::hard_link(file, &link)
            .or_else(|_| std::fs::copy(file, &link).map(|_| ()))
            .unwrap();
    }
    let stt = Transcriber::new(&root);

    for (id, _) in &models {
        println!("\n== {id}");
        stt.select(id).expect("select");
        // First load of the process (may hit a cold page cache), then warm.
        let first = stt.load().unwrap().expect("loaded");
        let mut warm = Vec::new();
        for _ in 0..3 {
            stt.unload();
            warm.push(stt.load().unwrap().expect("loaded"));
        }
        println!(
            "load: first {:.0} ms, warm median {:.0} ms",
            first * 1e3,
            median(&mut warm) * 1e3
        );
        for c in &timed {
            let warmup = stt.transcribe(&c.samples, Some("fr")).unwrap();
            let mut times = Vec::new();
            let mut texts = Vec::new();
            for _ in 0..runs {
                let t = stt.transcribe(&c.samples, Some("fr")).unwrap();
                times.push(t.transcribe_secs);
                texts.push(t.text);
            }
            let stable = texts.iter().all(|t| *t == warmup.text);
            println!(
                "{:>5.2} s clip {}: median {:.0} ms (runs {:?}, first {:.0} ms){}",
                c.secs,
                c.id,
                median(&mut times) * 1e3,
                times.iter().map(|t| (t * 1e3).round()).collect::<Vec<_>>(),
                warmup.transcribe_secs * 1e3,
                if stable { "" } else { ", texts differ" }
            );
        }
        let mut edits = 0;
        let mut words = 0;
        for c in &wer_set {
            let heard = stt.transcribe(&c.samples, Some("fr")).unwrap().text;
            let (e, w) = wer(&c.reference, &heard);
            edits += e;
            words += w;
            println!("  {:>5.2} s {} [{e}/{w}] {heard}", c.secs, c.id);
        }
        println!(
            "WER on {} clips: {:.1} % ({edits}/{words})",
            wer_set.len(),
            100.0 * edits as f64 / words as f64
        );
        stt.unload();
    }

    for (name, file) in &baselines {
        let texts = read_baseline(file);
        let (mut edits, mut words, mut missing) = (0, 0, 0);
        for c in &wer_set {
            match texts.get(&c.id) {
                Some(t) => {
                    let (e, w) = wer(&c.reference, t);
                    edits += e;
                    words += w;
                }
                None => missing += 1,
            }
        }
        println!(
            "\n== baseline {name}: WER on the same clips {:.1} % ({edits}/{words}, {missing} missing)",
            100.0 * edits as f64 / words.max(1) as f64
        );
        for c in &timed {
            if let Some(ms) = read_baseline_ms(file).get(&c.id) {
                println!("{:>5.2} s clip {}: median {ms:.0} ms", c.secs, c.id);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

fn split(arg: &str) -> (String, PathBuf) {
    let (a, b) = arg.split_once('=').expect("NAME=PATH");
    (a.to_string(), PathBuf::from(b))
}

fn load_clips(dir: &Path) -> Vec<Clip> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).expect("audio dir").flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "wav") {
            continue;
        }
        let id = p.file_stem().unwrap().to_string_lossy().into_owned();
        let Ok(json) = std::fs::read(p.with_extension("json")) else {
            continue;
        };
        let v: serde_json::Value = serde_json::from_slice(&json).expect("clip json");
        let mut r = hound::WavReader::open(&p).expect("wav");
        let spec = r.spec();
        assert_eq!((spec.channels, spec.sample_rate), (1, 16_000), "{id}");
        let samples: Vec<f32> = r
            .samples::<i16>()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect();
        out.push(Clip {
            id,
            secs: samples.len() as f64 / 16_000.0,
            samples,
            reference: v["text"].as_str().unwrap_or_default().to_string(),
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn baseline_lines(file: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(file)
        .expect("baseline")
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["clip"].is_string())
        .collect()
}

fn stem(clip: &serde_json::Value) -> String {
    Path::new(clip["clip"].as_str().unwrap())
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn read_baseline(file: &Path) -> HashMap<String, String> {
    baseline_lines(file)
        .into_iter()
        .map(|v| (stem(&v), v["text"].as_str().unwrap_or_default().to_string()))
        .collect()
}

fn read_baseline_ms(file: &Path) -> HashMap<String, f64> {
    baseline_lines(file)
        .into_iter()
        .filter_map(|v| Some((stem(&v), v["median_ms"].as_f64()?)))
        .collect()
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn normalise(s: &str) -> Vec<String> {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            '\'' | '’' | '-' => ' ',
            c if c.is_alphanumeric() || c.is_whitespace() => c,
            _ => ' ',
        })
        .collect::<String>()
        .split_whitespace()
        .map(String::from)
        .collect()
}

/// (word edits, reference words).
fn wer(reference: &str, heard: &str) -> (usize, usize) {
    let r = normalise(reference);
    let h = normalise(heard);
    let mut prev: Vec<usize> = (0..=h.len()).collect();
    for (i, rw) in r.iter().enumerate() {
        let mut cur = vec![i + 1; h.len() + 1];
        for (j, hw) in h.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(rw != hw))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    (prev[h.len()], r.len())
}
