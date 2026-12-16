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

//! Proves a ZONOS3-Mini runtime (a bundle made by
//! `scripts/build-zonos-runtime.ps1`, or a raw build) works through the real
//! engine, in a scratch data root: install (the runtime copied and hashed,
//! the weights downloaded by the engine's own resumable downloader, about
//! 1.16 GB the first time), adopt a shipped default voice, generate French,
//! clone a voice from that output with `spk-encoder-cli`, generate with the
//! clone. Prints durations, RTF and the server's memory; plays nothing.
//!
//! ```sh
//! cargo run -p cs-engine --release --example zonos_runtime_smoke -- \
//!     --root D:\scratch\cs-zonos-test --runtime src-tauri\resources\zonos3-mini\x86_64-pc-windows-msvc \
//!     [--voice default-fr-f] [--text "..."] [--runs 2] [--whisper ggml-base.bin]
//! ```
//!
//! `--whisper` transcribes the outputs. On Windows the server's GPU memory
//! is read from the `GPU Process Memory` performance counters. With
//! `GGML_VK_VISIBLE_DEVICES=` (set, empty) ggml's Vulkan backend sees no
//! device and the server runs on the CPU: the fallback, and CPU timings.
//!
//! `--runtime` is passed as the app's bundled runtime folder; without it the
//! engine falls back to `CLONE_STUDIO_ZONOS3_BUILD`. Running it again with
//! another bundle (CPU, then Vulkan) exercises the refresh-on-update path.
//! Never point `--root` at the app's data directory.

use cs_engine::{
    CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId, ModelProgress,
    VoiceProgress,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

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

/// The app's real data directories (`com.clonestudio.app` without the
/// first-run suffix) are refused: this writes models and voices.
fn refuse_real_root(root: &Path) {
    let s = root.to_string_lossy().replace('\\', "/").to_lowercase();
    let real = s.split('/').any(|c| c == "com.clonestudio.app");
    assert!(
        !real,
        "refusing the app's real data directory: {}",
        root.display()
    );
}

fn check_wav(path: &Path) -> (u32, f64, f64, f64) {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    assert_eq!(spec.channels, 1, "mono");
    let s: Vec<f64> = r
        .samples::<i16>()
        .map(|v| f64::from(v.expect("sample")) / 32768.0)
        .collect();
    let secs = s.len() as f64 / f64::from(spec.sample_rate);
    let rms = (s.iter().map(|x| x * x).sum::<f64>() / s.len().max(1) as f64).sqrt();
    // Share of 20 ms frames above -40 dBFS: speech has many, silence none.
    let frame = (spec.sample_rate / 50) as usize;
    let frames: Vec<f64> = s
        .chunks(frame)
        .map(|c| (c.iter().map(|x| x * x).sum::<f64>() / c.len() as f64).sqrt())
        .collect();
    let voiced = frames.iter().filter(|r| **r > 0.01).count() as f64 / frames.len().max(1) as f64;
    (spec.sample_rate, secs, rms, voiced)
}

/// Peak resident memory of the server while `f` runs, sampled every 100 ms.
struct Sampler {
    peak: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

impl Sampler {
    fn start(engine: &Arc<Engine>) -> Self {
        let (peak, stop) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (p, s, e) = (peak.clone(), stop.clone(), engine.clone());
        tokio::spawn(async move {
            while !s.load(Ordering::Relaxed) {
                if let Some(pid) = e.zonos().pid().await {
                    let rss = tokio::task::spawn_blocking(move || {
                        cs_engine::llm::memory::resident_bytes(pid)
                    })
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or(0);
                    p.fetch_max(rss, Ordering::Relaxed);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        Self { peak, stop }
    }

    fn finish(self) -> f64 {
        self.stop.store(true, Ordering::Relaxed);
        self.peak.load(Ordering::Relaxed) as f64 / 1e6
    }
}

async fn run() {
    let root = PathBuf::from(arg("--root").expect("--root DIR (a scratch directory)"));
    refuse_real_root(&root);
    let voice_id = arg("--voice").unwrap_or_else(|| "default-fr-f".into());
    let text = arg("--text").unwrap_or_else(|| sentences::one("zonos_runtime_smoke"));
    let runs: usize = arg("--runs").and_then(|r| r.parse().ok()).unwrap_or(2);
    let out = root.join("smoke-out");
    std::fs::create_dir_all(&out).expect("out dir");
    let engine = Arc::new(Engine::new(
        &root,
        EngineOptions {
            log: Some(Arc::new(|l| println!("  [engine] {l}"))),
            zonos3_runtime_dir: arg("--runtime").map(PathBuf::from),
            ..Default::default()
        },
    ));

    let t = Instant::now();
    let last_pct = std::sync::Mutex::new(-1i64);
    let cb = |p: ModelProgress| {
        if let (Some(d), Some(t)) = (p.downloaded_bytes, p.total_bytes) {
            let pct = (d * 100 / t.max(1)) as i64;
            let mut l = last_pct.lock().expect("lock");
            if pct / 5 != *l / 5 {
                println!(
                    "  [install] {pct}% {} ({d}/{t})",
                    p.message.unwrap_or_default()
                );
                *l = pct;
            }
        }
    };
    engine
        .install_model(ModelId::Zonos3Mini, &cb, &CancellationToken::new())
        .await
        .expect("install");
    println!(
        "install: {:.1}s; runtime at {} (backend {:?}, {:?} bytes)",
        t.elapsed().as_secs_f64(),
        engine.zonos_runtime().dir().display(),
        engine.zonos_runtime().backend(),
        engine.zonos_runtime().installed_bytes()
    );
    assert!(engine.model_installed(ModelId::Zonos3Mini).await);

    let stages =
        |p: VoiceProgress| println!("  [voice] {:?} {}", p.stage, p.message.unwrap_or_default());
    let t = Instant::now();
    engine.zonos().start(&stages).await.expect("server start");
    let pid = engine.zonos().pid().await;
    let rss = pid.and_then(cs_engine::llm::memory::resident_bytes);
    println!(
        "server start (health answered): {:.2}s, pid {pid:?}, working set {:.0} MB",
        t.elapsed().as_secs_f64(),
        rss.unwrap_or(0) as f64 / 1e6
    );

    let voice = engine
        .add_default_voice(&voice_id, None)
        .await
        .expect("default voice");
    println!("default voice {} -> {}", voice_id, voice.id);

    let mut first = None;
    for i in 1..=runs {
        let wav = out.join(format!("default_{i}.wav"));
        let sampler = Sampler::start(&engine);
        let t = Instant::now();
        let info = engine
            .generate_speech(&voice.id, &text, &wav, GenerateOptions::default(), &stages)
            .await
            .expect("generate");
        let wall = t.elapsed().as_secs_f64();
        let peak = sampler.finish();
        let (rate, secs, rms, voiced) = check_wav(&wav);
        println!(
            "generate #{i}: wall {wall:.2}s, engine {:.2}s, audio {secs:.2}s at {rate} Hz, RTF {:.3}, \
             rms {rms:.3}, voiced frames {:.0}%, server peak working set {peak:.0} MB -> {}",
            info.elapsed_secs,
            info.rtf.unwrap_or(0.0),
            voiced * 100.0,
            wav.display()
        );
        assert_eq!(rate, cs_engine::zonos::SAMPLE_RATE);
        assert!(secs > 3.0 && secs < 30.0, "implausible length: {secs}");
        assert!(
            rms > 0.01 && voiced > 0.3,
            "not speech: rms {rms}, voiced {voiced}"
        );
        first.get_or_insert(wav);
    }

    // spk-encoder-cli through the clone path, on the first output.
    let reference = first.expect("one output");
    let t = Instant::now();
    let clone = engine
        .clone_voice(
            "Smoke clone",
            "fr",
            ModelId::Zonos3Mini,
            &reference,
            None,
            &stages,
        )
        .await
        .expect("clone");
    println!(
        "clone (spk-encoder-cli): {:.2}s -> {}",
        t.elapsed().as_secs_f64(),
        clone.id
    );
    let wav = out.join("clone.wav");
    let t = Instant::now();
    let info = engine
        .generate_speech(&clone.id, &text, &wav, GenerateOptions::default(), &stages)
        .await
        .expect("generate with the clone");
    let (_, secs, rms, voiced) = check_wav(&wav);
    println!(
        "generate (clone): wall {:.2}s, audio {secs:.2}s, RTF {:.3}, rms {rms:.3}, voiced {:.0}%",
        t.elapsed().as_secs_f64(),
        info.rtf.unwrap_or(0.0),
        voiced * 100.0
    );
    if let Some(model) = arg("--whisper") {
        for name in ["default_1.wav", "clone.wav"] {
            println!(
                "  Whisper heard ({name}): {}",
                transcribe(&out.join(name), &model).await
            );
        }
    }
    if let Some(p) = engine.zonos().pid().await {
        println!("server GPU memory: {}", gpu_memory(p));
    }
    let t = Instant::now();
    engine.shutdown().await;
    println!("shutdown: {:.2}s", t.elapsed().as_secs_f64());
}

/// What a Whisper ggml file hears in `wav`, in French (read-only use).
async fn transcribe(wav: &Path, model: &str) -> String {
    let mono = cs_engine::zonos::audio::read_wav(wav).expect("read wav");
    let s16 =
        cs_engine::zonos::audio::resample(&mono, cs_engine::WHISPER_SAMPLE_RATE).expect("resample");
    let model = PathBuf::from(model);
    tokio::task::spawn_blocking(move || {
        use cs_engine::SttEngine;
        cs_engine::stt::native::NativeModel::load(&model, cs_engine::stt::SttFamily::Whisper)?
            .transcribe(&s16.samples, Some("fr"), None)
    })
    .await
    .expect("whisper task")
    .map_or_else(|e| format!("(failed: {e})"), |t| t.trim().to_string())
}

/// Dedicated and shared GPU memory of `pid` from Windows' performance
/// counters (`GPU Process Memory`); elsewhere nothing.
fn gpu_memory(pid: u32) -> String {
    if !cfg!(windows) {
        return "not measured on this OS".into();
    }
    let script = format!(
        r"$c = Get-Counter -ErrorAction SilentlyContinue '\GPU Process Memory(pid_{pid}_*)\Dedicated Usage','\GPU Process Memory(pid_{pid}_*)\Shared Usage';
          $d = ($c.CounterSamples | Where-Object Path -like '*dedicated usage' | Measure-Object CookedValue -Sum).Sum;
          $s = ($c.CounterSamples | Where-Object Path -like '*shared usage' | Measure-Object CookedValue -Sum).Sum;
          '{{0:N0}} MB dedicated, {{1:N0}} MB shared' -f ($d/1e6), ($s/1e6)"
    );
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map_or_else(|| "unavailable".into(), |s| s.trim().to_string())
}
