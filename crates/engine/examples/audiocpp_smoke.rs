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

//! One real run of an entry `audiocpp_server` runs through the engine,
//! without the app, on a data root of your choice: the runtime downloaded
//! from the pinned release, the model file downloaded and hashed, then a
//! ready-made voice added or a voice cloned from a recording, and two
//! sentences with it. The model stays installed and the voice stays in the
//! root.
//!
//! ```sh
//! cargo run -p cs-engine --example audiocpp_smoke -- <data root> <out folder> //!     <model id> preset <preset id>
//! cargo run -p cs-engine --example audiocpp_smoke -- <data root> <out folder> //!     <model id> clone <reference.wav> <language> [<the reference's text>]
//! ```

use cs_engine::{CancellationToken, Engine, EngineOptions, GenerateOptions, ModelId};
use std::path::PathBuf;
use std::time::Instant;

#[path = "sentences/mod.rs"]
mod sentences;

#[tokio::main]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 5 {
        eprintln!(
            "usage: audiocpp_smoke <data root> <out folder> <model id> preset <id> | clone <wav> <language> [<text>]"
        );
        std::process::exit(2);
    }
    let root = PathBuf::from(&a[0]);
    let out = PathBuf::from(&a[1]);
    std::fs::create_dir_all(&out).expect("the out folder");
    let model: ModelId = a[2].parse().expect("a shipped entry");
    let engine = Engine::new(&root, EngineOptions::default());

    let t = Instant::now();
    let last = std::sync::Mutex::new(0u64);
    engine
        .install_model(
            model,
            &|p| {
                if let (Some(d), Some(tot)) = (p.downloaded_bytes, p.total_bytes) {
                    let mut l = last.lock().unwrap();
                    if d >= *l + 500_000_000 || d == tot {
                        *l = d;
                        println!("  {:.2} / {:.2} GB", d as f64 / 1e9, tot as f64 / 1e9);
                    }
                }
            },
            &CancellationToken::new(),
        )
        .await
        .expect("install");
    println!("installed in {:.0} s", t.elapsed().as_secs_f64());
    assert!(engine.model_installed(model).await);

    let voice = if a[3] == "preset" {
        engine
            .add_preset_voice(model, &a[4], None, None)
            .await
            .expect("the ready-made voice")
    } else {
        let language = a.get(5).map_or("en", String::as_str);
        engine
            .clone_voice(
                "Smoke",
                language,
                model,
                &PathBuf::from(&a[4]),
                a.get(6).map(String::as_str),
                &|_| {},
            )
            .await
            .expect("clone")
    };
    for n in 1..=2 {
        let t = Instant::now();
        let path = out.join(format!("{}-{n}.wav", model.as_str()));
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
            "{:?} run {n}: {:.2} s of audio at {} Hz in {:.1} s, device {:?} -> {}",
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
