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

//! Generates one sentence with a voice of a data root, step by step, each
//! step bounded: where the speech path stops, if it does. No sound.
//!
//! `cargo run -p cs-engine --example speak_probe --features metal -- <root> <voice id> [text]`
//! (`CLONE_STUDIO_ZONOS3_BUILD` or a bundled runtime as for the app).

use cs_engine::{Engine, EngineOptions, GenerateOptions};
use std::time::{Duration, Instant};

#[path = "sentences/mod.rs"]
mod sentences;

#[tokio::main]
async fn main() {
    let mut it = std::env::args().skip(1);
    let root = std::path::PathBuf::from(it.next().expect("root"));
    let voice = it.next().expect("voice id");
    let text = it.next().unwrap_or_else(|| sentences::one("speak_probe"));
    let engine = Engine::new(&root, EngineOptions::default());
    // As the app: the install languages and the Hugging Face token of the
    // root's settings (never printed).
    let token = std::fs::read_to_string(root.join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["huggingfaceToken"].as_str().map(String::from));
    println!("token set: {}", token.is_some());
    engine.set_install_preferences(vec!["fr".into()], token);
    let t = Instant::now();
    let step = |what: &str| println!("{:>6.2} s  {what}", t.elapsed().as_secs_f64());
    let bound = Duration::from_secs(60);
    let v = engine.voice(&voice).await.expect("voice");
    step(&format!("voice {} model {}", v.id, v.model));
    let models = tokio::time::timeout(bound, engine.list_models())
        .await
        .expect("list_models hung");
    step(&format!("list_models: {} models", models.len()));
    let installed = tokio::time::timeout(bound, engine.model_installed(v.model))
        .await
        .expect("installed hung");
    step(&format!("installed: {installed}"));
    tokio::time::timeout(bound, engine.preload_tts(v.model, &|_| {}))
        .await
        .expect("preload hung")
        .expect("preload");
    step("preloaded");
    let out = root.join("probe.wav");
    let r = tokio::time::timeout(
        bound,
        engine.generate_speech(&voice, &text, &out, GenerateOptions::default(), &|_| {}),
    )
    .await
    .expect("generate_speech hung");
    step(&format!("generated: {:?}", r.map(|i| i.duration_secs)));
    engine.shutdown().await;
}
