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

//! One speech-to-text model run on a list of clips through the engine's own
//! path (`Engine::transcribe` with the clip's language, as the app does), to
//! compare backends: build once with and once without `--features vulkan`
//! (separate target dirs) and diff the outputs.
//!
//! ```sh
//! cargo run -p cs-engine --release --example stt_backend_compare [--features vulkan] -- \
//!     <data root> <clips dir> [<stt model id>] [<passes>]
//! ```
//!
//! `<clips dir>/clips.tsv`: `file<TAB>lang<TAB>...`, one line per mono WAV
//! (16 kHz used as is, other rates resampled linearly). The model is
//! installed from the registry into the data root if missing (default
//! `qwen3-asr-0.6b-q8_0`). Prints one TSV line per clip and pass:
//! `pass file lang audio_secs inference_secs text`, and the backend line of
//! transcribe.cpp on stderr.

use cs_engine::zonos::audio::{Mono, read_wav};
use cs_engine::{CancellationToken, DEFAULT_STT_MODEL, Engine, EngineOptions};
use std::path::PathBuf;

struct Stderr;
impl log::Log for Stderr {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Info
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("[{}] {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn to_16k(m: &Mono) -> Vec<f32> {
    if m.rate == 16_000 {
        return m.samples.clone();
    }
    let n = (m.samples.len() as u64 * 16_000 / u64::from(m.rate)) as usize;
    (0..n)
        .map(|i| {
            let p = i as f64 * f64::from(m.rate) / 16_000.0;
            let (k, f) = (p as usize, (p - p.floor()) as f32);
            let a = m.samples.get(k).copied().unwrap_or(0.0);
            let b = m.samples.get(k + 1).copied().unwrap_or(a);
            a + (b - a) * f
        })
        .collect()
}

#[tokio::main]
async fn main() {
    static LOGGER: Stderr = Stderr;
    let _ = log::set_logger(&LOGGER).map(|()| log::set_max_level(log::LevelFilter::Info));
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 2 {
        eprintln!("usage: stt_backend_compare <data root> <clips dir> [<model id>] [<passes>]");
        std::process::exit(2);
    }
    let root = PathBuf::from(&a[0]);
    let dir = PathBuf::from(&a[1]);
    let id = a
        .get(2)
        .cloned()
        .unwrap_or_else(|| DEFAULT_STT_MODEL.to_string());
    let passes: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
    let list = std::fs::read_to_string(dir.join("clips.tsv")).expect("clips.tsv");
    let clips: Vec<(String, String, Vec<f32>)> = list
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut f = l.split('\t');
            let file = f.next().unwrap_or_default().to_string();
            let lang = f.next().unwrap_or("en").to_string();
            let pcm = to_16k(&read_wav(&dir.join(&file)).expect("a WAV"));
            (file, lang, pcm)
        })
        .collect();

    if let Ok(probe) = std::env::var("STT_PROBE") {
        return direct(&root, &probe, &clips);
    }
    let engine = Engine::new(&root, EngineOptions::default());
    let cancel = CancellationToken::new();
    engine
        .install_stt_model(&id, &|_| {}, &cancel)
        .await
        .expect("install");
    engine.select_stt_model(&id).await.expect("select");
    for pass in 1..=passes {
        for (file, lang, pcm) in &clips {
            let tr = engine
                .transcribe(pcm.clone(), Some(lang.clone()))
                .await
                .expect("transcribe");
            println!(
                "{pass}\t{file}\t{lang}\t{:.2}\t{:.3}\t{}",
                tr.audio_secs,
                tr.transcribe_secs,
                tr.text.replace(['\t', '\n'], " ")
            );
        }
    }
    engine.unload_stt().await;
    engine.shutdown().await;
}

/// `STT_PROBE=backend=<auto|cpu>,kv=<auto|f16|f32>`: Qwen3-ASR loaded
/// straight through transcribe.cpp (the engine's run options: language set,
/// no timestamps) with that backend and K/V precision, plus the context text
/// in `STT_PROMPT` if set. Prints the same TSV as the engine path. (Token
/// probabilities are not filled without timestamps, so near-ties show only
/// as flips.)
fn direct(root: &std::path::Path, probe: &str, clips: &[(String, String, Vec<f32>)]) {
    use transcribe_cpp::{Backend, KvType, Model, ModelOptions, RunOptions, SessionOptions};
    cs_engine::stt::native::ensure_runtime_ready().expect("init transcribe backends");
    let (mut backend, mut kv) = (Backend::Auto, KvType::Auto);
    for kvp in probe.split(',') {
        match kvp {
            "backend=cpu" => backend = Backend::Cpu,
            "kv=f16" => kv = KvType::F16,
            "kv=f32" => kv = KvType::F32,
            _ => {}
        }
    }
    let path = root.join("models/qwen3-asr/Qwen3-ASR-0.6B-Q8_0.gguf");
    let model = Model::load_with(
        &path,
        &ModelOptions {
            backend,
            ..ModelOptions::default()
        },
    )
    .expect("load");
    eprintln!("probe {probe}: on {}", model.backend());
    let mut session = model
        .session_with(&SessionOptions {
            kv_type: kv,
            ..SessionOptions::default()
        })
        .expect("session");
    // `STT_PROMPT`: context text for Qwen3-ASR's system message (its only
    // conditioning slot; transcribe.cpp gives this family no ITN toggle).
    let prompt = std::env::var("STT_PROMPT").ok().filter(|p| !p.is_empty());
    eprintln!("probe prompt: {prompt:?}");
    for (file, lang, pcm) in clips {
        let o = RunOptions {
            timestamps: transcribe_cpp::TimestampKind::None,
            language: Some(lang.clone()),
            prompt: prompt.clone(),
            ..RunOptions::default()
        };
        let t0 = std::time::Instant::now();
        let t = session.run(pcm, &o).expect("run");
        // The comparison's own TSV shape (pass 1), so its scorer reads both.
        println!(
            "1\t{file}\t{lang}\t{:.2}\t{:.3}\t{}",
            pcm.len() as f64 / 16_000.0,
            t0.elapsed().as_secs_f64(),
            t.text.replace(['\t', '\n'], " ")
        );
    }
}
