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

//! Measures WAV files with the engine's own code: the ZONOS3-Mini prompt
//! conditions of `zonos::conditions` (bandwidth, integrated loudness, speech
//! span), the peak, and, with `--stt`, a transcript by an app speech-to-text
//! model (transcribe.cpp, language forced) and the speaking rate it gives.
//! One JSON line per file on stdout. Read only: the model file is linked
//! from where it is.
//!
//! ```sh
//! cargo run -p cs-engine --release --features metal --example zonos_conditions -- \
//!     [--stt whisper-large-v3-turbo-q5_0=~/…/ggml-large-v3-turbo-q5_0.bin] [--language fr] a.wav b.wav …
//! ```

use cs_engine::Transcriber;
use cs_engine::stt::stt_model;
use cs_engine::zonos::audio::{read_wav, resample};
use cs_engine::zonos::conditions::{measure_signal, speaking_rate, spoken_bytes};
use serde_json::json;
use std::path::PathBuf;

fn main() {
    let mut stt = None;
    let mut language = "fr".to_string();
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--stt" => stt = args.next(),
            "--language" => language = args.next().expect("--language xx"),
            _ => files.push(PathBuf::from(a)),
        }
    }
    let transcriber = stt.map(|spec| {
        let (id, file) = spec.split_once('=').expect("--stt ID=FILE");
        let m = stt_model(id).unwrap_or_else(|| panic!("unknown model {id}"));
        let root = std::env::temp_dir().join(format!("cs-zonos-cond-{}", std::process::id()));
        let link = m.path_in(&root);
        std::fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
        let _ = std::fs::remove_file(&link);
        #[cfg(unix)]
        std::os::unix::fs::symlink(file, &link).expect("link");
        #[cfg(not(unix))]
        std::fs::hard_link(file, &link)
            .or_else(|_| std::fs::copy(file, &link).map(|_| ()))
            .expect("link");
        let t = Transcriber::new(&root);
        t.select(id).expect("select");
        t
    });
    for f in files {
        let mono = read_wav(&f).expect("read wav");
        let m = measure_signal(&mono.samples, mono.rate);
        let peak = mono.samples.iter().fold(0f32, |p, s| p.max(s.abs()));
        let mut line = json!({
            "path": f,
            "secs": mono.duration_secs(),
            "rate_hz": mono.rate,
            "fmax_hz": m.fmax_hz,
            "loudness_lufs": m.loudness_lufs,
            "peak_dbfs": 20.0 * f64::from(peak.max(1e-9)).log10(),
            "span": m.span.map(|s| json!({"start": s.start_secs, "end": s.end_secs, "speech": s.speech_secs})),
        });
        if let Some(t) = &transcriber {
            let s16 = resample(&mono, 16_000).expect("resample");
            let tr = t
                .transcribe(&s16.samples, Some(&language))
                .expect("transcribe");
            line["transcript"] = json!(tr.text);
            line["transcribe_secs"] = json!(tr.transcribe_secs);
            line["bytes"] = json!(spoken_bytes(&tr.text));
            line["speaking_rate"] =
                json!(m.span.and_then(|s| speaking_rate(&tr.text, s.speech_secs)));
        }
        println!("{line}");
    }
}
