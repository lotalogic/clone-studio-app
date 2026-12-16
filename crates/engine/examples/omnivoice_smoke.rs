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

//! OmniVoice end to end through the engine's own path, on a data root of
//! your choice (never the app's): `install_model(omnivoice)` (uv, the
//! sidecar's environment with `uv sync --frozen`, the weights downloaded by
//! the engine's downloader), a voice cloned from a reference WAV with its
//! transcript, one French sentence with the default parameters (the `fast`
//! profile), the result transcribed by the active speech-to-text model,
//! then the sidecar stopped. Prints sizes, timings, the device the sidecar
//! reports and the sidecar's peak resident memory (sampled every 200 ms).
//!
//! ```sh
//! cargo run -p cs-engine --example omnivoice_smoke -- <data root> <ref.wav> "<transcript>"
//! cargo run -p cs-engine --example omnivoice_smoke -- <data root> --hold
//! ```
//!
//! `--hold` loads OmniVoice, prints `HOLDING pid <parent> sidecar <child>` and
//! waits: kill this process from outside and check the sidecar is gone (on
//! Windows, the Job Object's kill-on-close). The speech-to-text model must be
//! installed in the root (Qwen3-ASR by default).

use cs_engine::{CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[path = "sentences/mod.rs"]
mod sentences;

fn dir_bytes(p: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else {
        return 0;
    };
    rd.flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_bytes(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

/// Whether a process with that id runs now (the system's own listing, so a
/// handle this process still holds does not count).
fn running(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("tasklist")
            .args(["/FO", "CSV", "/NH", "/FI", &format!("PID eq {pid}")])
            .output();
        out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
    }
}

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let hold = a.iter().any(|x| x == "--hold");
    if a.is_empty() || (!hold && a.len() < 3) {
        eprintln!("usage: omnivoice_smoke <data root> (<ref.wav> <transcript> | --hold)");
        std::process::exit(2);
    }
    let root = PathBuf::from(&a[0]);
    let engine = Engine::new(&root, EngineOptions::default());

    let t = Instant::now();
    let last = std::sync::Mutex::new(0u64);
    engine
        .install_model(
            ModelId::Omnivoice,
            &|p| {
                if let Some(m) = &p.message
                    && p.downloaded_bytes.is_none()
                {
                    println!("  {m}");
                }
                if let (Some(d), Some(tot)) = (p.downloaded_bytes, p.total_bytes) {
                    let mut l = last.lock().unwrap();
                    if d >= *l + 250_000_000 || d == tot {
                        *l = d;
                        println!("  files {:.2} / {:.2} GB", d as f64 / 1e9, tot as f64 / 1e9);
                    }
                }
            },
            &CancellationToken::new(),
        )
        .await
        .expect("install");
    println!(
        "installed in {:.0} s: weights {:.2} GB (models/omnivoice), environment {:.2} GB (sidecar), \
         Python {:.2} GB (python)",
        t.elapsed().as_secs_f64(),
        dir_bytes(&root.join("models").join("omnivoice")) as f64 / 1e9,
        dir_bytes(&root.join("sidecar")) as f64 / 1e9,
        dir_bytes(&root.join("python")) as f64 / 1e9,
    );

    // The sidecar's resident memory (working set on Windows), sampled.
    let peak = Arc::new(AtomicU64::new(0));
    let watch = {
        let (tts, peak) = (engine.tts().clone(), peak.clone());
        tokio::spawn(async move {
            loop {
                if let Some(pid) = tts.pid().await
                    && let Some(r) = cs_engine::llm::memory::resident_bytes(pid)
                {
                    peak.fetch_max(r, Ordering::Relaxed);
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
    };

    let t = Instant::now();
    engine
        .preload_tts(ModelId::Omnivoice, &|p| println!("  {:?}", p.stage))
        .await
        .expect("load");
    let load = engine.load_info().expect("load info");
    let pid = engine.tts().pid().await.expect("sidecar pid");
    println!(
        "loaded in {:.1} s (imports {:.1} s, weights {:.1} s, warm-up {:.1} s) on {} ({}), torch {:?}, \
         fallbacks {:?}, sidecar pid {pid}",
        t.elapsed().as_secs_f64(),
        load.import_secs,
        load.load_secs,
        load.warmup_secs,
        load.device,
        load.dtype,
        load.torch,
        load.fallbacks
    );
    if hold {
        println!("HOLDING pid {} sidecar {pid}", std::process::id());
        tokio::time::sleep(Duration::from_secs(3600)).await;
        return;
    }

    let reference = PathBuf::from(&a[1]);
    let t = Instant::now();
    let voice = engine
        .clone_voice(
            "Smoke",
            "fr",
            ModelId::Omnivoice,
            &reference,
            Some(a[2].as_str()),
            &|p| println!("  {:?}", p.stage),
        )
        .await
        .expect("clone");
    println!(
        "voice {} cloned in {:.1} s, transcript kept {:?}",
        voice.id,
        t.elapsed().as_secs_f64(),
        voice.ref_text
    );

    let text = sentences::one("tts_smoke");
    let out = root.join("omnivoice-smoke.wav");
    let mut runs = Vec::new();
    for _ in 0..2 {
        let t = Instant::now();
        let info = engine
            .generate_speech(&voice.id, &text, &out, GenerateOptions::default(), &|_| {})
            .await
            .expect("generate");
        runs.push((info, t.elapsed().as_secs_f64()));
    }
    for (i, (info, call)) in runs.iter().enumerate() {
        println!(
            "generation {}: {:.2} s of audio at {} Hz in {:.1} s (call {call:.1} s), RTF {:?}, \
             sidecar-reported peak {:?} MB",
            i + 1,
            info.duration_secs,
            info.sample_rate,
            info.elapsed_secs,
            info.rtf,
            info.peak_rss_mb,
        );
    }

    let mono = cs_engine::zonos::audio::read_wav(&out).expect("read");
    let s16 = cs_engine::zonos::audio::resample(&mono, 16_000).expect("resample");
    let t = Instant::now();
    let heard = engine
        .transcribe(s16.samples, Some("fr".into()))
        .await
        .expect("transcribe");
    println!(
        "asked   {text:?}\nheard   {:?} ({} in {:.1} s)",
        heard.text,
        heard.model_id,
        t.elapsed().as_secs_f64()
    );

    let t = Instant::now();
    engine.shutdown().await;
    watch.abort();
    let mut gone = None;
    for _ in 0..100 {
        if !running(pid) {
            gone = Some(t.elapsed().as_secs_f64());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    println!(
        "sidecar peak working set {:.2} GB; stopped: process {pid} gone after {gone:?} s",
        peak.load(Ordering::Relaxed) as f64 / 1e9
    );
}
