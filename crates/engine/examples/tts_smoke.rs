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

//! One smoke run of a manifest voice model, end to end and without the app,
//! on a data root of your choice (never the app's):
//! install from the manifest (environment with `uv sync --frozen`, files
//! downloaded and hashed, or linked from `CLONE_STUDIO_TTS_MODEL_DIR`) →
//! one voice (cloned from a reference, or a preset) → one short French
//! sentence → unload → remove. Prints timings and the process's peak
//! memory (physical footprint, as `host.py` measures it).
//!
//! ```sh
//! cargo run -p cs-engine --example tts_smoke --features metal -- \
//!     <model id> <data root> <out.wav> [<reference.wav> [<transcript>]]
//! ```
//! A model that clones needs the reference (and its transcript if it needs
//! one); a preset-only model uses its first French preset. Aborts the model
//! process if its resident memory passes 10 GB.
//!
//! A model split by language installs French. `SMOKE_HF_TOKEN`: a Hugging
//! Face token for gated files (Pocket TTS's cloning parts); without one such
//! a model installs its ready-made voices only and the preset path is used.
//! Pocket TTS from the files already in the Hugging Face cache (whatever is
//! missing is downloaded):
//! `CLONE_STUDIO_TTS_MODEL_DIR=~/.cache/huggingface/hub`.

use cs_engine::{CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[path = "sentences/mod.rs"]
mod sentences;

const LIMIT: u64 = 10_000_000_000;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 3 {
        eprintln!("usage: tts_smoke <model id> <data root> <out.wav> [<ref.wav> [<transcript>]]");
        std::process::exit(2);
    }
    let model: ModelId = a[0].parse().expect("a shipped model id");
    let root = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[2]);
    // SMOKE_DEVICE=cpu|mps: force a device (the manifest's order otherwise).
    // SMOKE_NO_MEMORY_CHECK=1: skip the memory-fit rule (the app never does).
    let mut options = EngineOptions::default();
    if let Ok(d) = std::env::var("SMOKE_DEVICE") {
        options.device = serde_json::from_value(serde_json::json!(d)).expect("cpu, mps or cuda");
    }
    let mut engine = Engine::new(&root, options);
    engine.set_install_preferences(vec!["fr".into()], std::env::var("SMOKE_HF_TOKEN").ok());
    if std::env::var_os("SMOKE_NO_MEMORY_CHECK").is_some() {
        engine.set_memory_probe(std::sync::Arc::new(|| None));
    }

    let t = Instant::now();
    let last = std::sync::Mutex::new(0u64);
    engine
        .install_model(
            model,
            &|p| {
                if let Some(m) = &p.message
                    && p.downloaded_bytes.is_none()
                {
                    println!("  {m}");
                }
                if let (Some(d), Some(tot)) = (p.downloaded_bytes, p.total_bytes) {
                    let mut l = last.lock().unwrap();
                    if d >= *l + 200_000_000 || d == tot {
                        *l = d;
                        println!("  files {:.2} / {:.2} GB", d as f64 / 1e9, tot as f64 / 1e9);
                    }
                }
            },
            &CancellationToken::new(),
        )
        .await
        .expect("install");
    let paths = engine.model_paths(model).await.expect("paths");
    println!(
        "installed in {:.0} s: files {} ({:.2} GB), environment {} ({:.2} GB)",
        t.elapsed().as_secs_f64(),
        paths.model_dir.display(),
        paths.model_bytes as f64 / 1e9,
        paths.env_dir.display(),
        paths.env_bytes as f64 / 1e9
    );
    assert!(engine.model_installed(model).await);

    // Watchdog: the model process must stay under the limit.
    let py = engine.python_tts(model).expect("a manifest model");
    let watch = {
        let py = py.clone();
        tokio::spawn(async move {
            let mut peak = 0u64;
            loop {
                if let Some(pid) = py.pid().await
                    && let Some(r) = cs_engine::llm::memory::resident_bytes(pid)
                {
                    peak = peak.max(r);
                    if r > LIMIT {
                        eprintln!("ABORT: resident {:.1} GB", r as f64 / 1e9);
                        py.shutdown().await;
                        std::process::exit(3);
                    }
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
    };

    let t = Instant::now();
    let voice = if engine.clones_now(model).await {
        let reference = PathBuf::from(a.get(3).expect("a reference WAV for a cloning model"));
        engine
            .clone_voice(
                "Smoke",
                "fr",
                model,
                &reference,
                a.get(4).map(String::as_str),
                &|p| println!("  {:?}", p.stage),
            )
            .await
            .expect("clone")
    } else {
        let m = model.manifest().expect("manifest");
        let p = m
            .presets
            .iter()
            .find(|p| p.language == "fr" && p.language_default)
            .or_else(|| m.presets.iter().find(|p| p.language == "fr"))
            .unwrap_or(&m.presets[0]);
        engine
            .add_preset_voice(model, &p.id, None, None)
            .await
            .expect("preset")
    };
    println!(
        "voice {:?} ({}) ready in {:.1} s (includes the model load for a clone)",
        voice.name,
        voice.id,
        t.elapsed().as_secs_f64()
    );

    let t = Instant::now();
    let info = engine
        .generate_speech(
            &voice.id,
            &sentences::one("tts_smoke"),
            &out,
            GenerateOptions::default(),
            &|p| println!("  {:?}", p.stage),
        )
        .await
        .expect("generate");
    let load = py.load_info();
    println!(
        "generated {:.2} s of audio at {} Hz in {:.1} s (call {:.1} s), RTF {:?}, device {:?}, peak footprint {:?} MB -> {}",
        info.duration_secs,
        info.sample_rate,
        info.elapsed_secs,
        t.elapsed().as_secs_f64(),
        info.rtf,
        load.as_ref().map(|l| l.device.clone()),
        info.peak_rss_mb,
        out.display()
    );
    if let Some(l) = load {
        println!(
            "load: {:.1} s on {} ({}), footprint after load {:?} MB",
            l.load_secs, l.device, l.dtype, l.peak_rss_mb
        );
    }

    engine.shutdown().await;
    watch.abort();
    assert!(py.pid().await.is_none(), "process stopped");
    engine.remove_model(model).await.expect("remove");
    assert!(!paths.model_dir.exists() && !paths.env_dir.exists());
    assert!(!engine.model_installed(model).await);
    println!(
        "unloaded and removed; the voice is kept: {}",
        engine.voice(&voice.id).await.is_some()
    );
}
