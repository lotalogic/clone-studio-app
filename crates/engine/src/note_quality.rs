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

//! Facts about a voice note to clone from, measured in code (several notes
//! downloaded from a chat: which one to use, 2026-11-26): its speech
//! length, the speech's level, the noise floor under it (an SNR estimate
//! from the quiet frames), clipping and how much of it is silence. No
//! score: each fact has its own plain verdict, and [`recommend`] is a
//! short documented rule.

/// Analysis frames, seconds.
const FRAME_SECS: f64 = 0.02;
/// Frames within this of the loud frames (95th percentile) are speech.
const SPEECH_WITHIN_DB: f32 = 20.0;
/// A frame under this is silence (digital or near).
const SILENT_DBFS: f32 = -50.0;
/// A sample this close to full scale is clipped.
const CLIP_LEVEL: f32 = 0.999;

/// Enough speech to clone well (the reference rules: 5 to 20 s best).
pub const GOOD_SPEECH_SECS: f64 = 5.0;
/// Speech this far above the noise floor is clean; under [`FAIR_SNR_DB`]
/// it is noisy.
pub const GOOD_SNR_DB: f32 = 25.0;
pub const FAIR_SNR_DB: f32 = 15.0;
/// More clipped samples than this (a fraction) is audible distortion.
pub const CLIPPED_MAX: f64 = 0.001;
/// More silence than this (a fraction of the note) is mostly silence.
pub const SILENT_MAX: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct NoteQuality {
    pub secs: f64,
    pub speech_secs: f64,
    /// The speech frames' median level, dBFS.
    pub speech_dbfs: f32,
    /// Speech level over the noise floor (the quiet frames' 10th
    /// percentile), dB.
    pub snr_db: f32,
    /// Clipped samples, a fraction.
    pub clipped: f64,
    /// Silent frames, a fraction.
    pub silent: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Good,
    Fair,
    Poor,
}

impl NoteQuality {
    pub fn speech_verdict(&self) -> Verdict {
        if self.speech_secs >= GOOD_SPEECH_SECS {
            Verdict::Good
        } else if self.speech_secs >= 3.0 {
            Verdict::Fair
        } else {
            Verdict::Poor
        }
    }
    pub fn noise_verdict(&self) -> Verdict {
        if self.snr_db >= GOOD_SNR_DB {
            Verdict::Good
        } else if self.snr_db >= FAIR_SNR_DB {
            Verdict::Fair
        } else {
            Verdict::Poor
        }
    }
    /// True when measured speech sits close to a noisy background floor
    /// (`snr_db < FAIR_SNR_DB`) so denoising is worth proposing. Silent clips
    /// with no detected speech are not flagged as noisy.
    pub fn is_noisy(&self) -> bool {
        self.speech_secs >= 1.0 && self.noise_verdict() == Verdict::Poor
    }
    pub fn clipping_verdict(&self) -> Verdict {
        if self.clipped <= CLIPPED_MAX / 10.0 {
            Verdict::Good
        } else if self.clipped <= CLIPPED_MAX {
            Verdict::Fair
        } else {
            Verdict::Poor
        }
    }
    pub fn silence_verdict(&self) -> Verdict {
        if self.silent <= SILENT_MAX / 2.0 {
            Verdict::Good
        } else if self.silent <= SILENT_MAX {
            Verdict::Fair
        } else {
            Verdict::Poor
        }
    }
}

fn dbfs(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn pct(sorted: &[f32], f: f64) -> f32 {
    if sorted.is_empty() {
        return -120.0;
    }
    sorted[((sorted.len() - 1) as f64 * f).round() as usize]
}

/// Measures a note (mono samples at `rate`).
pub fn measure(samples: &[f32], rate: u32) -> NoteQuality {
    let n = ((f64::from(rate) * FRAME_SECS) as usize).max(1);
    let frames: Vec<f32> = samples
        .chunks(n)
        .map(|c| dbfs((c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()))
        .collect();
    let mut sorted = frames.clone();
    sorted.sort_by(f32::total_cmp);
    let loud = pct(&sorted, 0.95);
    let mut speech: Vec<f32> = frames
        .iter()
        .copied()
        .filter(|d| *d >= loud - SPEECH_WITHIN_DB && *d > SILENT_DBFS)
        .collect();
    speech.sort_by(f32::total_cmp);
    let floor = pct(&sorted, 0.10).max(-100.0);
    let speech_dbfs = pct(&speech, 0.5);
    let clipped = samples.iter().filter(|x| x.abs() >= CLIP_LEVEL).count() as f64
        / samples.len().max(1) as f64;
    let silent =
        frames.iter().filter(|d| **d < SILENT_DBFS).count() as f64 / frames.len().max(1) as f64;
    NoteQuality {
        secs: samples.len() as f64 / f64::from(rate.max(1)),
        speech_secs: speech.len() as f64 * FRAME_SECS,
        speech_dbfs,
        snr_db: if speech.is_empty() {
            0.0
        } else {
            speech_dbfs - floor
        },
        clipped,
        silent,
    }
}

/// The note to use: among those with enough speech, no audible clipping
/// and not mostly silence, the cleanest (best SNR); else, among those not
/// clipped, the one with the most speech; else none.
pub fn recommend(notes: &[NoteQuality]) -> Option<usize> {
    let best = |ok: &dyn Fn(&NoteQuality) -> bool, key: &dyn Fn(&NoteQuality) -> f64| {
        notes
            .iter()
            .enumerate()
            .filter(|(_, q)| ok(q))
            .max_by(|a, b| key(a.1).total_cmp(&key(b.1)))
            .map(|(i, _)| i)
    };
    best(
        &|q| {
            q.speech_secs >= GOOD_SPEECH_SECS && q.clipped <= CLIPPED_MAX && q.silent <= SILENT_MAX
        },
        &|q| f64::from(q.snr_db),
    )
    .or_else(|| best(&|q| q.clipped <= CLIPPED_MAX, &|q| q.speech_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: u32 = 16_000;

    /// A speech-like signal: 200 Hz bursts with syllable gaps, over a
    /// noise floor of `noise` (amplitude), `secs` long, `voiced` of it
    /// voiced; `gain` scales the voice (over 1: clipped).
    fn note(secs: f64, voiced: f64, noise: f32, gain: f32) -> Vec<f32> {
        let n = (secs * f64::from(R)) as usize;
        let v = (voiced * f64::from(R)) as usize;
        let mut seed = 12345u32;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let r = (seed >> 16) as f32 / 32768.0 - 1.0;
                let t = i as f32 / R as f32;
                let syllable = (t * 4.0).fract() < 0.75;
                let voice = if i < v && syllable {
                    gain * 0.3 * (2.0 * std::f32::consts::PI * 200.0 * t).sin()
                } else {
                    0.0
                };
                (voice + noise * r).clamp(-1.0, 1.0)
            })
            .collect()
    }

    #[test]
    fn facts_on_clean_noisy_clipped_and_silent_notes() {
        let clean = measure(&note(12.0, 11.0, 0.0005, 1.0), R);
        let noisy = measure(&note(12.0, 11.0, 0.08, 1.0), R);
        let clipped = measure(&note(12.0, 11.0, 0.0005, 6.0), R);
        let silent = measure(&note(12.0, 2.0, 0.0002, 1.0), R);
        assert_eq!(clean.speech_verdict(), Verdict::Good, "{clean:?}");
        assert_eq!(clean.noise_verdict(), Verdict::Good, "{clean:?}");
        assert!(!clean.is_noisy());
        assert_eq!(clean.clipping_verdict(), Verdict::Good);
        assert_eq!(noisy.noise_verdict(), Verdict::Poor, "{noisy:?}");
        assert!(noisy.is_noisy());
        assert_eq!(clipped.clipping_verdict(), Verdict::Poor, "{clipped:?}");
        assert_eq!(silent.silence_verdict(), Verdict::Poor, "{silent:?}");
        assert_eq!(silent.speech_verdict(), Verdict::Poor, "{silent:?}");
        // The clean one is recommended, whatever the order.
        assert_eq!(recommend(&[noisy, clipped, clean, silent]), Some(2));
        assert_eq!(recommend(&[clean, noisy]), Some(0));
        // None good enough: the most speech among those not clipped.
        let short = measure(&note(4.0, 3.5, 0.0005, 1.0), R);
        assert_eq!(recommend(&[clipped, short, silent]), Some(1));
        assert_eq!(recommend(&[clipped]), None);
    }
}
