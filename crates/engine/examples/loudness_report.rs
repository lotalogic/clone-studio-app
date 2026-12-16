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

//! Read-only: the integrated loudness (BS.1770-4) of the generated audio in
//! a data directory, by voice and model, and the output gain each voice
//! would get (`loudness`). Plays nothing, writes nothing.
//!
//! ```sh
//! cargo run -p cs-engine --example loudness_report -- "$HOME/Library/Application Support/com.clonestudio.app"
//! ```

use std::collections::BTreeMap;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("data directory"));
    let dir = root.join("generated");
    let mut by_voice: BTreeMap<String, Vec<(f64, f64, f32)>> = BTreeMap::new();
    for e in std::fs::read_dir(&dir).expect("generated/").flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Ok(meta) = std::fs::read_to_string(&p)
            .map_err(|_| ())
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|_| ()))
        else {
            continue;
        };
        let wav = p.with_extension("wav");
        let Ok((x, rate)) = cs_engine::edit::read_mono(&wav) else {
            continue;
        };
        let Some(l) = cs_engine::loudness::integrated_loudness(&x, rate) else {
            continue;
        };
        let peak = x.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let key = format!(
            "{} ({}, {})",
            meta["voiceName"].as_str().unwrap_or("?"),
            meta["model"].as_str().unwrap_or("?"),
            meta["voiceId"].as_str().unwrap_or("?")
        );
        by_voice
            .entry(key)
            .or_default()
            .push((l, x.len() as f64 / f64::from(rate), peak));
    }
    println!(
        "voice | clips | seconds | LUFS min..max (mean) | peak dBFS max | gain to {} LUFS",
        cs_engine::loudness::TARGET_LUFS
    );
    for (k, v) in by_voice {
        let secs: f64 = v.iter().map(|c| c.1).sum();
        let mean = v.iter().map(|c| c.0 * c.1).sum::<f64>() / secs;
        let min = v.iter().map(|c| c.0).fold(f64::MAX, f64::min);
        let max = v.iter().map(|c| c.0).fold(f64::MIN, f64::max);
        let peak = v.iter().map(|c| c.2).fold(0.0f32, f32::max);
        let (gain, _) = cs_engine::loudness::gain_to_target(mean);
        println!(
            "{k} | {} | {secs:.0} | {min:.1}..{max:.1} ({mean:.1}) | {:.1} | {gain:+.1} dB",
            v.len(),
            20.0 * f64::from(peak.max(1e-9)).log10()
        );
    }
}
