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

//! One real run of Chatterbox Multilingual through the engine, without the
//! app, on a data root of your choice: the runtime copied from a build of
//! chatterbox.cpp (`CLONE_STUDIO_CHATTERBOX_BUILD`), the two GGUF files
//! downloaded and hashed, a voice cloned from a reference of more than 5 s,
//! one sentence with it, one with the voice embedded in the model files.
//! The model stays installed and the voices stay in the root.
//!
//! ```sh
//! cargo run -p cs-engine --example chatterbox_smoke --features vulkan -- \
//!     <data root> <reference.wav> <out folder> [<language>]
//! ```

use cs_engine::{CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId};
use std::path::PathBuf;
use std::time::Instant;

#[path = "sentences/mod.rs"]
mod sentences;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 3 {
        eprintln!("usage: chatterbox_smoke <data root> <reference.wav> <out folder> [<language>]");
        std::process::exit(2);
    }
    let root = PathBuf::from(&a[0]);
    let reference = PathBuf::from(&a[1]);
    let out = PathBuf::from(&a[2]);
    let language = a.get(3).map_or("fr", String::as_str);
    std::fs::create_dir_all(&out).expect("the out folder");
    let model: ModelId = "chatterbox-mtl".parse().expect("the shipped entry");
    let engine = Engine::new(&root, EngineOptions::default());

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
    println!("installed in {:.0} s", t.elapsed().as_secs_f64());
    assert!(engine.model_installed(model).await);

    let t = Instant::now();
    let cloned = engine
        .clone_voice("Smoke", language, model, &reference, None, &|p| {
            println!("  {:?}", p.stage)
        })
        .await
        .expect("clone");
    println!(
        "voice {:?} ({}) cloned in {:.1} s (server start and model load included)",
        cloned.name,
        cloned.id,
        t.elapsed().as_secs_f64()
    );
    let preset = engine
        .add_preset_voice(model, "default", None, None)
        .await
        .expect("the embedded voice");

    for (voice, file) in [(&cloned, "cloned.wav"), (&preset, "embedded.wav")] {
        let t = Instant::now();
        let path = out.join(file);
        let info = engine
            .generate_speech(
                &voice.id,
                &sentences::one("tts_smoke"),
                &path,
                GenerateOptions::default(),
                &|_| {},
            )
            .await
            .expect("generate");
        println!(
            "{:?}: {:.2} s of audio at {} Hz in {:.1} s, device {:?} -> {}",
            voice.name,
            info.duration_secs,
            info.sample_rate,
            t.elapsed().as_secs_f64(),
            engine.tts_device(model),
            path.display()
        );
    }
    println!("running: {}", engine.tts_running(model).await);
    engine.shutdown().await;
    println!("stopped; running: {}", engine.tts_running(model).await);
}
