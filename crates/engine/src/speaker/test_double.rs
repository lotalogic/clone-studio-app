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

//! A deterministic stand-in for a speaker model, so every path of the
//! "owner's voice only" gate can be tested without one: the embedding is the
//! mean log spectrum of the loud frames over 32 bands (80 Hz to 4 kHz),
//! level removed, L2-normalised. Two synthetic voices with different
//! fundamentals and formants land far apart; two takes of the same one
//! close. It knows nothing about real speakers. Behind `cfg(test)` or the
//! `test-speaker` feature; never registered for users.

use super::{PinnedFile, SpeakerModelSpec, SpeakerVerifier};
use crate::error::Result;
use crate::speaker::decide::Policy;
use realfft::RealFftPlanner;
use std::path::Path;

pub const BANDS: usize = 32;
const FRAME: usize = 512;

pub struct SpectralVerifier;

/// The double's bands: its scores sit higher than a real model's (two
/// takes of one synthetic voice score above 0.9), so its thresholds do too;
/// the shape of the rule is CAM++'s.
pub const POLICY: Policy = Policy {
    bands: &[(2.5, 0.6), (1.5, 0.6), (0.8, 0.6)],
    recent_below_secs: 1.5,
    recent_threshold: 0.45,
    short_threshold: 0.6,
    recent_window_secs: 30.0,
    unsure_band: 0.05,
    strictness_step: 0.05,
    clone_threshold: 0.55,
    weak_phrase: 0.5,
};

/// The double's registry entry: its "model" is a one-byte file, installed
/// by the tests themselves (no download).
pub static SPEC: SpeakerModelSpec = SpeakerModelSpec {
    id: "test-spectral",
    name: "Test double (spectral statistics)",
    revision: "1",
    dim: BANDS,
    files: &[],
    licence: "test only",
    attribution: None,
    memory: crate::facts::MemoryNeed::Unknown,
    policy: POLICY,
    load: |_dir: &Path| Ok(Box::new(SpectralVerifier)),
};

/// The same, at another revision: embeddings made with it cannot be
/// compared with [`SPEC`]'s.
pub static SPEC_V2: SpeakerModelSpec = SpeakerModelSpec {
    revision: "2",
    ..SPEC
};

/// A file entry, so install paths are exercised too.
pub const FILE: PinnedFile = PinnedFile {
    path: "weights.bin",
    size: 1,
    sha256: "",
};

impl SpeakerVerifier for SpectralVerifier {
    fn embed(&self, samples: &[f32]) -> Result<Vec<f32>> {
        Ok(embed(samples))
    }
}

pub fn embed(samples: &[f32]) -> Vec<f32> {
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(FRAME);
    let mut spec = fft.make_output_vec();
    let mut buf = fft.make_input_vec();
    let rate = super::SAMPLE_RATE as f32;
    let edge = |i: usize| 80.0 * (4000.0f32 / 80.0).powf(i as f32 / BANDS as f32);
    let bin = |hz: f32| ((hz / rate * FRAME as f32) as usize).clamp(1, FRAME / 2);
    let frames: Vec<&[f32]> = samples.chunks(FRAME).filter(|c| c.len() == FRAME).collect();
    let energy = |c: &[f32]| c.iter().map(|x| x * x).sum::<f32>();
    let loudest = frames.iter().map(|c| energy(c)).fold(0.0f32, f32::max);
    let mut acc = vec![0.0f32; BANDS];
    let mut used = 0;
    for c in frames.iter().filter(|c| energy(c) > loudest * 0.05) {
        for (i, (b, x)) in buf.iter_mut().zip(c.iter()).enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FRAME as f32).cos();
            *b = x * w;
        }
        if fft.process(&mut buf, &mut spec).is_err() {
            continue;
        }
        for (k, a) in acc.iter_mut().enumerate() {
            let (lo, hi) = (bin(edge(k)), bin(edge(k + 1)).max(bin(edge(k)) + 1));
            let p: f32 = spec[lo..hi.min(spec.len())]
                .iter()
                .map(|z| z.norm_sqr())
                .sum::<f32>()
                / (hi - lo) as f32;
            *a += (p + 1e-10).ln();
        }
        used += 1;
    }
    if used == 0 {
        return vec![0.0; BANDS];
    }
    // Level and spectral tilt removed (a line fitted over the bands): what
    // is left is the shape of the formants and harmonics.
    for a in &mut acc {
        *a /= used as f32;
    }
    let n = BANDS as f32;
    let xm = (n - 1.0) / 2.0;
    let ym = acc.iter().sum::<f32>() / n;
    let sxy: f32 = acc
        .iter()
        .enumerate()
        .map(|(i, y)| (i as f32 - xm) * (y - ym))
        .sum();
    let sxx: f32 = (0..BANDS).map(|i| (i as f32 - xm).powi(2)).sum();
    let slope = sxy / sxx;
    for (i, a) in acc.iter_mut().enumerate() {
        *a -= ym + slope * (i as f32 - xm);
    }
    super::normalised(acc)
}

/// A synthetic "speaker": harmonics of `f0` shaped by two formants, in
/// syllables (on 0.25 s, off 0.08 s), with a little noise. `seed` varies
/// the take (jitter of pitch and noise), not the speaker.
pub fn voice(f0: f32, formants: (f32, f32), secs: f32, seed: u32) -> Vec<f32> {
    let rate = super::SAMPLE_RATE as f32;
    let mut s = seed.wrapping_mul(2_654_435_761).max(1);
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let jitter = 1.0 + 0.02 * rnd();
    let n = (secs * rate) as usize;
    let harmonics: Vec<(f32, f32)> = (1..40)
        .map(|h| {
            let f = f0 * jitter * h as f32;
            let g = |c: f32| 1.0 / (1.0 + ((f - c) / 150.0).powi(2));
            (f, (g(formants.0) + 0.7 * g(formants.1)) / h as f32)
        })
        .filter(|(f, _)| *f < 4000.0)
        .collect();
    (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let on = (t % 0.33) < 0.25;
            let tone: f32 = harmonics
                .iter()
                .map(|(f, a)| a * (std::f32::consts::TAU * f * t).sin())
                .sum();
            (if on { 0.3 * tone } else { 0.0 }) + 0.002 * rnd()
        })
        .collect()
}

/// Three distinct synthetic speakers.
pub fn alice(secs: f32, seed: u32) -> Vec<f32> {
    voice(210.0, (800.0, 2300.0), secs, seed)
}
pub fn bob(secs: f32, seed: u32) -> Vec<f32> {
    voice(110.0, (500.0, 1500.0), secs, seed)
}
pub fn carol(secs: f32, seed: u32) -> Vec<f32> {
    voice(160.0, (1100.0, 3000.0), secs, seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speaker::cosine;

    #[test]
    fn same_speaker_close_others_far() {
        let a1 = embed(&alice(3.0, 1));
        let a2 = embed(&alice(3.0, 2));
        let b = embed(&bob(3.0, 1));
        let c = embed(&carol(3.0, 1));
        let same = cosine(&a1, &a2);
        assert!(same > 0.9, "{same}");
        assert!(cosine(&a1, &b) < 0.5, "{}", cosine(&a1, &b));
        assert!(cosine(&a1, &c) < 0.5, "{}", cosine(&a1, &c));
        // Level does not matter.
        let quiet: Vec<f32> = alice(3.0, 1).iter().map(|x| x * 0.1).collect();
        assert!(cosine(&a1, &embed(&quiet)) > 0.95);
        // Deterministic.
        assert_eq!(a1, embed(&alice(3.0, 1)));
    }
}
