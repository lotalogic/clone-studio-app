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

//! Synthetic signals shared by the trim and cut tests.

use std::f32::consts::TAU;

/// Deterministic white noise with the given RMS.
pub struct Noise(pub u64);

impl Noise {
    pub fn next(&mut self) -> f32 {
        // xorshift64*, uniform in [-1, 1): RMS 1/sqrt(3).
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let v = self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40;
        (v as f32 / (1u64 << 23) as f32) - 1.0
    }

    pub fn fill(&mut self, out: &mut [f32], rms: f32) {
        let g = rms * 3f32.sqrt();
        for s in out {
            *s += g * self.next();
        }
    }
}

pub fn db_to_amp(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Speech-like: 200 ms voiced syllables (150 Hz harmonics, raised-sine
/// envelope) separated by 50 ms, peaking near `peak`. The last syllable
/// that fits ends at `from + 0.25 k + 0.2` for the largest such value
/// below `to`.
pub fn add_speech(out: &mut [f32], rate: u32, from: f32, to: f32, peak: f32) {
    let r = rate as f32;
    let a = ((from * r) as usize).min(out.len());
    let b = ((to * r) as usize).min(out.len());
    for (i, s) in out[a..b].iter_mut().enumerate() {
        let t = i as f32 / r;
        let phase = (t % 0.25) / 0.2;
        let env = if phase < 1.0 {
            (std::f32::consts::PI * phase).sin()
        } else {
            0.0
        };
        let w = TAU * 150.0 * t;
        let v = w.sin() + 0.5 * (2.0 * w).sin() + 0.3 * (3.0 * w).sin();
        *s += peak / 1.6 * env * v;
    }
}

/// Background noise level of [`take`].
pub const NOISE_DB: f32 = -60.0;

/// `secs` of background noise at [`NOISE_DB`].
pub fn take(rate: u32, secs: f32) -> Vec<f32> {
    let mut s = vec![0.0; (secs * rate as f32) as usize];
    Noise(7).fill(&mut s, db_to_amp(NOISE_DB));
    s
}
