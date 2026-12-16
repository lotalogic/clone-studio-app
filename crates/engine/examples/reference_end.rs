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

//! How a reference range ends (hypothesis a of the OmniVoice start noise,
//! 2026-11-26): the energy of the last 600 ms of `[start, end]` of a file,
//! in 20 ms frames relative to the range's loud frames, whether it ends in
//! a pause, and where the last pause before the end is. Read-only.
//!
//! ```sh
//! cargo run -p cs-engine --example reference_end -- <file> <start> <end>
//! ```

use cs_engine::media::decode_range;
use cs_engine::reference_edges::{FRAME_SECS, end_pause, frame_db};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let path = std::path::Path::new(&a[0]);
    let (start, end): (f64, f64) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let d = decode_range(path, start, end + 0.6).expect("decode");
    let rate = d.sample_rate;
    let kept = ((end - start) * f64::from(rate)) as usize;
    let all = frame_db(&d.samples, rate);
    let n_kept = kept / (rate as usize / 50);
    println!(
        "rate {rate} Hz, kept {:.2} s",
        kept as f64 / f64::from(rate)
    );
    let from = n_kept.saturating_sub(30);
    for (i, db) in all.iter().enumerate().skip(from).take(45) {
        let t = start + i as f64 * FRAME_SECS;
        let mark = if i == n_kept {
            "  <- end of the range"
        } else {
            ""
        };
        println!("{t:7.2} s {db:6.1} dB{mark}");
    }
    let mut v: Vec<f32> = all[..n_kept.min(all.len())].to_vec();
    v.sort_by(f32::total_cmp);
    let q = |f: f32| v[((v.len() as f32 - 1.0) * f) as usize];
    println!(
        "frames: min {:.1}, p5 {:.1}, p10 {:.1}, p25 {:.1}, median {:.1} dB",
        v[0],
        q(0.05),
        q(0.10),
        q(0.25),
        q(0.5)
    );
    let p = end_pause(&d.samples[..kept.min(d.samples.len())], rate);
    println!("end pause: {p:?}");
}
