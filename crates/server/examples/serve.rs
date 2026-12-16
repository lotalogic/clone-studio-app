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

//! Runs the local API on a fake engine, for trying an MCP client against it
//! without the app, a model or audio devices.
//!
//! ```sh
//! cargo run -p cs-server --example serve -- [port]
//! ```
//!
//! It prints the URL, a token and the client configuration. Two fake voices
//! exist; `speak` writes a short tone as the "speech" (no playback: the
//! audio tools answer `unavailable`), transcriptions return a placeholder.
//! Clone requests are printed; type `approve <id>` or `reject <id>` on
//! stdin to answer them as the user would in the app.

use async_trait::async_trait;
use cs_engine::stt::registry::STT_MODELS;
use cs_engine::zonos::audio::Mono;
use cs_engine::{ModelId, ModelInfo, SttModelInfo, Transcription, VoiceMeta};
use cs_server::{
    AgentCloneQueue, ApiError, ApiResult, CloneEvent, CloneQueue, Generated, Notify, Studio,
    TokenCell, Tools,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::AsyncBufReadExt;

struct FakeStudio {
    dir: PathBuf,
    next: AtomicU64,
}

fn voice(id: &str, name: &str, language: &str, model: ModelId) -> VoiceMeta {
    VoiceMeta {
        id: id.into(),
        name: name.into(),
        language: language.into(),
        model,
        ref_text: String::new(),
        ref_text_source: cs_engine::RefTextSource::None,
        created_unix: 0,
        engine: String::new(),
        source: None,
        cleaning: None,
        conditions: None,
        tuning: None,
        reference_level: None,
        output_level: None,
        original: None,
        clone_secs: None,
        original_dropped: false,
    }
}

#[async_trait]
impl Studio for FakeStudio {
    async fn voices(&self) -> Vec<VoiceMeta> {
        vec![
            voice("demo-fr", "Démo", "fr", ModelId::Omnivoice),
            voice("demo-en", "Demo", "en", ModelId::Zonos3Mini),
        ]
    }

    async fn models(&self) -> Vec<ModelInfo> {
        [ModelId::Omnivoice, ModelId::Zonos3Mini]
            .map(|m| ModelInfo::new(m, true))
            .to_vec()
    }

    async fn stt_models(&self) -> Vec<SttModelInfo> {
        vec![SttModelInfo::new(&STT_MODELS[0], true, true)]
    }

    async fn last_voice_id(&self) -> Option<String> {
        None
    }

    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<Generated> {
        let voices = self.voices().await;
        let v = voices
            .iter()
            .find(|v| v.id == voice_id)
            .ok_or_else(|| ApiError::not_found("This voice does not exist any more."))?;
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        let wav = self.dir.join(format!("{n}.wav"));
        let secs = (text.chars().count() as f64 * 0.06).clamp(0.5, 10.0);
        let rate = 24_000;
        let samples = (0..(secs * rate as f64) as usize)
            .map(|i| (i as f32 * 220.0 * std::f32::consts::TAU / rate as f32).sin() * 0.2)
            .collect();
        cs_server::audio_file::write_wav(&wav, &Mono { samples, rate })
            .map_err(|e| ApiError::failed(e.to_string()))?;
        println!("[speak] {voice_id}: {text:?} -> {}", wav.display());
        Ok(Generated {
            clip_id: n.to_string(),
            wav_path: wav,
            duration_secs: secs,
            voice_id: v.id.clone(),
            voice_name: v.name.clone(),
            language: v.language.clone(),
            model: v.model,
            generate_secs: 0.0,
        })
    }

    async fn transcribe(
        &self,
        samples_16k: Vec<f32>,
        language: Option<String>,
    ) -> ApiResult<Transcription> {
        Ok(Transcription {
            model_id: "fake".into(),
            text: format!(
                "(fake transcription of {:.1} s, language {})",
                samples_16k.len() as f64 / 16_000.0,
                language.as_deref().unwrap_or("auto")
            ),
            audio_secs: samples_16k.len() as f64 / 16_000.0,
            load_secs: None,
            transcribe_secs: 0.0,
        })
    }
}

#[tokio::main]
async fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(47616);
    let dir = std::env::temp_dir().join("cs-server-example");
    let _ = std::fs::create_dir_all(&dir);
    let notify: Notify = Arc::new(|e| match e {
        CloneEvent::Added(r) => println!(
            "[clone request] {} : {:?} ({}, {}, {:.1} s) from {} -- type `approve {}` or `reject {}`",
            r.id, r.name, r.language, r.model, r.duration_secs, r.source_path, r.id, r.id
        ),
        CloneEvent::Resolved(r) => println!("[clone request] {} is {}", r.id, r.state.as_str()),
    });
    let queue = Arc::new(CloneQueue::new(dir.join("clone-requests"), notify));
    let studio = Arc::new(FakeStudio {
        dir: dir.clone(),
        next: AtomicU64::new(1),
    });
    let tools = Tools::new(studio, None, AgentCloneQueue::new(queue.clone()));
    let token = match cs_server::generate_token() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("no randomness: {e}");
            return;
        }
    };
    let server = match cs_server::start(tools, port, TokenCell::new(token.clone())).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    println!("MCP endpoint: {}", server.mcp_url());
    println!("Token: {token}");
    println!(
        "claude mcp add --transport http clone-studio {} --header \"Authorization: Bearer {token}\"",
        server.mcp_url()
    );
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            // The example stands in for the user here: it is the app side.
            (Some("approve"), Some(id)) => match queue.approve(id, true) {
                Ok(job) => {
                    queue.finish(&job.id, Ok(format!("cloned-{}", job.id)));
                }
                Err(e) => println!("{e}"),
            },
            (Some("reject"), Some(id)) => {
                if let Err(e) = queue.reject(id) {
                    println!("{e}");
                }
            }
            _ => println!("commands: approve <id> | reject <id>"),
        }
    }
    server.stop().await;
}
