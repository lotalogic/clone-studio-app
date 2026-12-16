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

//! End-to-end run of the real engine: setup (uv env, both models), voice
//! cloning from a reference WAV, generation at num_step 32 and 16, and a
//! Whisper transcription of the result checked against the input text.
//!
//! ```sh
//! cargo run -p cs-engine --release --features metal --example e2e -- \
//!     [--root DIR] [--out DIR] [--device auto|cuda|mps|cpu] [--lang fr] \
//!     [--ref ref.wav --ref-text "..."] [--text "..."] [--steps 32,16] [--restart]
//! ```
//!
//! Without `--ref`, two French references (macOS voices Thomas and Amélie)
//! are synthesised with `say` and cloned as two voices.
//! `--root` defaults to the app data directory, so the app reuses the setup.

use cs_engine::{
    CancellationToken, DevicePreference, Engine, EngineOptions, GenerateOptions, ModelId,
    SetupProgress, StepStatus, VoiceProgress,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[path = "sentences/mod.rs"]
mod sentences;

struct Args {
    root: PathBuf,
    out: PathBuf,
    device: DevicePreference,
    lang: String,
    reference: Option<PathBuf>,
    ref_text: String,
    text: String,
    steps: Vec<u32>,
    restart: bool,
}

fn parse_args() -> Args {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut a = Args {
        root: home.join("Library/Application Support/com.clonestudio.app"),
        out: std::env::temp_dir().join("cs-engine-e2e"),
        device: DevicePreference::Auto,
        lang: "fr".into(),
        reference: None,
        ref_text: sentences::one("e2e_reference"),
        text: sentences::one("e2e_text"),
        steps: vec![32, 16],
        restart: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().unwrap_or_else(|| panic!("{k} needs a value"));
        match k.as_str() {
            "--root" => a.root = v().into(),
            "--out" => a.out = v().into(),
            "--device" => {
                a.device = serde_json::from_value(serde_json::Value::String(v()))
                    .expect("auto|cuda|mps|cpu")
            }
            "--lang" => a.lang = v(),
            "--ref" => a.reference = Some(v().into()),
            "--ref-text" => a.ref_text = v(),
            "--text" => a.text = v(),
            "--steps" => a.steps = v().split(',').map(|s| s.parse().expect("number")).collect(),
            "--restart" => a.restart = true,
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

#[tokio::main]
async fn main() {
    let args = parse_args();
    std::fs::create_dir_all(&args.out).unwrap();
    println!("root: {}", args.root.display());
    println!("out:  {}", args.out.display());

    let verbose_log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|l| eprintln!("  [sidecar] {l}"));
    let engine = Engine::new(
        &args.root,
        EngineOptions {
            device: args.device,
            log: Some(verbose_log),
            ..Default::default()
        },
    );

    // ------------------------------------------------------------ setup
    let t = Instant::now();
    let last_print = Mutex::new(Instant::now() - Duration::from_secs(10));
    let on_setup = |p: SetupProgress| {
        let bytes = p.downloaded_bytes.zip(p.total_bytes);
        let mut lp = last_print.lock().unwrap();
        let force = p.status != StepStatus::Running || bytes.is_none();
        if force || lp.elapsed() > Duration::from_secs(2) {
            *lp = Instant::now();
            match bytes {
                Some((d, tot)) => println!(
                    "[setup {:>6.1}s] {:?} {:?} {:.0}/{:.0} MB",
                    t.elapsed().as_secs_f32(),
                    p.step,
                    p.status,
                    d as f64 / 1e6,
                    tot as f64 / 1e6
                ),
                None => println!(
                    "[setup {:>6.1}s] {:?} {:?} {}",
                    t.elapsed().as_secs_f32(),
                    p.step,
                    p.status,
                    p.message.unwrap_or_default()
                ),
            }
        }
    };
    engine
        .run_setup(&on_setup, &CancellationToken::new())
        .await
        .expect("setup failed");
    println!(
        "setup done in {:.1}s: {:?}",
        t.elapsed().as_secs_f32(),
        engine.setup_status().await
    );

    // This benchmark exercises OmniVoice specifically.
    engine
        .install_model(ModelId::Omnivoice, &|_| {}, &CancellationToken::new())
        .await
        .expect("OmniVoice installation failed");

    // ------------------------------------------------------------ reference
    // Two voices (two macOS speakers) unless a reference is given.
    let references: Vec<(String, PathBuf)> = match &args.reference {
        Some(p) => vec![("Reference".into(), p.clone())],
        None => sentences::lines("e2e_say_voices")
            .iter()
            .map(|v| (v.to_string(), synth_reference(&args.out, v, &args.ref_text)))
            .collect(),
    };
    let mut refs_16k = Vec::new();
    for (name, wav) in &references {
        let (samples, rate) = read_wav(wav);
        println!(
            "reference {name}: {} ({:.1}s at {} Hz)",
            wav.display(),
            samples.len() as f64 / rate as f64,
            rate
        );
        refs_16k.push(resample(&samples, rate, 16_000));
    }
    let ref_16k = refs_16k[0].clone();

    // ------------------------------------------------------------ whisper
    let stt = engine.transcriber().clone();
    let t = Instant::now();
    tokio::task::spawn_blocking(move || stt.load())
        .await
        .unwrap()
        .expect("whisper load");
    let whisper_load = t.elapsed();
    let t = Instant::now();
    let ref_transcript = engine
        .transcribe(ref_16k.clone(), Some(args.lang.clone()))
        .await
        .expect("transcribe")
        .text;
    let whisper_ref = t.elapsed();
    println!(
        "whisper: load {:.2}s, transcribe {:.1}s of audio in {:.2}s",
        whisper_load.as_secs_f32(),
        ref_16k.len() as f32 / 16000.0,
        whisper_ref.as_secs_f32()
    );
    println!("  reference transcript: {ref_transcript}");
    println!(
        "  WER vs script: {:.0}%",
        100.0 * wer(&args.ref_text, &ref_transcript)
    );

    // ------------------------------------------------------------ OmniVoice
    let stages =
        |p: VoiceProgress| println!("  [voice] {:?} {}", p.stage, p.message.unwrap_or_default());
    let mem = MemWatch::start();
    let t = Instant::now();
    engine
        .preload_tts(ModelId::Omnivoice, &stages)
        .await
        .expect("OmniVoice load");
    let info = engine.load_info().expect("OmniVoice load info");
    let first_load = t.elapsed();
    if let Some(pid) = engine.tts().pid().await {
        mem.watch(pid);
    }
    println!(
        "OmniVoice: device {} ({}), total first load {:.1}s (python imports {:.1}s, weights {:.1}s, warm-up {:.1}s)",
        info.device,
        info.dtype,
        first_load.as_secs_f32(),
        info.import_secs,
        info.load_secs,
        info.warmup_secs
    );
    for f in &info.fallbacks {
        println!("  fallback: {} failed: {}", f.device, f.error);
    }

    if args.restart {
        engine.shutdown().await;
        let t = Instant::now();
        engine
            .preload_tts(ModelId::Omnivoice, &stages)
            .await
            .expect("OmniVoice reload");
        let info = engine.load_info().expect("OmniVoice load info");
        if let Some(pid) = engine.tts().pid().await {
            mem.watch(pid);
        }
        println!(
            "OmniVoice warm restart: total {:.1}s (imports {:.1}s, weights {:.1}s, warm-up {:.1}s)",
            t.elapsed().as_secs_f32(),
            info.import_secs,
            info.load_secs,
            info.warmup_secs
        );
    }

    let mut voices = Vec::new();
    for ((name, wav), samples) in references.iter().zip(refs_16k) {
        let t = Instant::now();
        let voice = engine
            .clone_voice_from_recording(
                name,
                &args.lang,
                ModelId::Omnivoice,
                wav,
                samples,
                &args.ref_text,
                &stages,
            )
            .await
            .expect("clone voice");
        println!(
            "voice {:?} ({}) cloned in {:.2}s (Whisper included), transcript {}: {}",
            voice.name,
            voice.id,
            t.elapsed().as_secs_f32(),
            voice.ref_text_source.describe(),
            voice.ref_text
        );
        voices.push(voice);
    }
    let listed: Vec<String> = engine
        .list_voices()
        .await
        .into_iter()
        .map(|v| format!("{} {:?}", v.id, v.name))
        .collect();
    println!("voices in store (newest first): {listed:?}");

    for voice in &voices {
        for &steps in &args.steps {
            let out = args.out.join(format!("generated_{}_{steps}.wav", voice.id));
            let t = Instant::now();
            let g = engine
                .generate_speech(
                    &voice.id,
                    &args.text,
                    &out,
                    GenerateOptions {
                        num_step: Some(steps),
                        ..Default::default()
                    },
                    &stages,
                )
                .await
                .expect("generate");
            println!(
                "{:?} num_step {steps}: {:.2}s of audio in {:.2}s (round trip {:.2}s), RTF {:.2}, sidecar peak RSS {:?} MB, GPU {:?} MB",
                voice.name,
                g.duration_secs,
                g.elapsed_secs,
                t.elapsed().as_secs_f32(),
                g.rtf.unwrap_or(f64::NAN),
                g.peak_rss_mb,
                g.gpu_mb
            );
            let (samples, rate) = read_wav(&out);
            let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
            let rms =
                (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt();
            println!(
                "  {} at {rate} Hz, peak {peak:.3}, rms {rms:.4}",
                out.display()
            );
            let s16 = resample(&samples, rate, 16_000);
            let t = Instant::now();
            let heard = engine
                .transcribe(s16, Some(args.lang.clone()))
                .await
                .expect("transcribe")
                .text;
            println!("  whisper ({:.2}s): {heard}", t.elapsed().as_secs_f32());
            println!(
                "  WER vs input text: {:.0}%",
                100.0 * wer(&args.text, &heard)
            );
        }
    }
    println!("sidecar peak RSS sampled by ps: {:.0} MB", mem.peak_mb());
    // Frees the speech-to-text model too: ggml's Metal backend aborts at exit otherwise.
    engine.shutdown().await;
    println!("clean exit");
}

fn synth_reference(dir: &Path, voice: &str, text: &str) -> PathBuf {
    let aiff = dir.join(format!("ref_{voice}.aiff"));
    let wav = dir.join(format!("ref_{voice}.wav"));
    let ok = std::process::Command::new("say")
        .args(["-v", voice, "-o"])
        .arg(&aiff)
        .arg(text)
        .status()
        .expect("macOS `say` is needed without --ref")
        .success();
    assert!(ok, "say failed");
    let ok = std::process::Command::new("afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@24000", "-c", "1"])
        .arg(&aiff)
        .arg(&wav)
        .status()
        .expect("afconvert")
        .success();
    assert!(ok, "afconvert failed");
    wav
}

fn read_wav(path: &Path) -> (Vec<f32>, u32) {
    let mut r = hound::WavReader::open(path).expect("open wav");
    let spec = r.spec();
    let ch = spec.channels as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>()
                .map(|s| s.unwrap() as f32 * scale)
                .collect()
        }
    };
    let mono = interleaved
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    (mono, spec.sample_rate)
}

/// Windowed-sinc resampler; plenty for feeding Whisper.
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to {
        return x.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let cutoff = ratio.min(1.0) * 0.95;
    const HALF: i64 = 24;
    let n = (x.len() as f64 * ratio) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / ratio;
            let c = t.floor() as i64;
            let mut acc = 0.0;
            for k in (c - HALF + 1)..=(c + HALF) {
                if k < 0 || k as usize >= x.len() {
                    continue;
                }
                let d = t - k as f64;
                let sinc = if d.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * cutoff * d).sin() / (std::f64::consts::PI * cutoff * d)
                };
                let w = 0.5 + 0.5 * (std::f64::consts::PI * d / HALF as f64).cos();
                acc += x[k as usize] as f64 * cutoff * sinc * w;
            }
            acc as f32
        })
        .collect()
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Word error rate of `hyp` against `reference` (punctuation and case ignored).
fn wer(reference: &str, hyp: &str) -> f64 {
    let r = words(reference);
    let h = words(hyp);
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
    prev[h.len()] as f64 / r.len().max(1) as f64
}

/// Polls `ps` for the sidecar's resident memory and keeps the peak.
struct MemWatch {
    pid: Arc<AtomicU64>,
    peak_kb: Arc<AtomicU64>,
}

impl MemWatch {
    fn start() -> Self {
        let pid = Arc::new(AtomicU64::new(0));
        let peak_kb = Arc::new(AtomicU64::new(0));
        let (p, pk) = (pid.clone(), peak_kb.clone());
        std::thread::spawn(move || {
            loop {
                let id = p.load(Ordering::Relaxed);
                if id != 0
                    && let Ok(out) = std::process::Command::new("ps")
                        .args(["-o", "rss=", "-p", &id.to_string()])
                        .output()
                    && let Ok(kb) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>()
                {
                    pk.fetch_max(kb, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        });
        Self { pid, peak_kb }
    }

    fn watch(&self, pid: u32) {
        self.pid.store(pid as u64, Ordering::Relaxed);
    }

    fn peak_mb(&self) -> f64 {
        self.peak_kb.load(Ordering::Relaxed) as f64 / 1024.0
    }
}
