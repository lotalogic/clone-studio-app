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

//! Every voice at the same loudness, whatever its origin and its model.
//!
//! Two steps, one target ([`TARGET_LUFS`]):
//! - **The reference, at clone time** (every origin goes through
//!   [`normalise_reference`]): its integrated loudness (ITU-R BS.1770-4,
//!   gated: the speech, not the pauses) brought to the target, the gain
//!   bounded ([`MAX_GAIN_DB`]) so the noise of a near-silent take is not
//!   blown up (then `weak` is recorded), peaks held under [`CEILING_DBFS`]
//!   by a limiter, never clipped. A model that listens to the reference
//!   (OmniVoice, Chatterbox, Qwen3-TTS) then starts from the same level; one
//!   that keeps a speaker embedding (ZONOS3-Mini) is probably not changed by
//!   it (reasoned: its output level comes from the model).
//! - **The output, per voice**: because the reference alone does not set
//!   every model's output level, each voice gets one constant gain
//!   ([`OutputLevel`] in `voice.json`), measured on speech it actually
//!   generated (the first sentences, [`Calibration`]): provisional from
//!   [`PROVISIONAL_SECS`], final from [`FINAL_SECS`]; applied to every
//!   generation of that voice in one place (`Engine::generate_speech`),
//!   from the sentence after the one that completed a measurement, never
//!   per sentence (short sentences measure badly and the level would pump).
//!   The calibration is keyed by the model parameters that change the
//!   output level (`model_params`, `affects_output`): another value is
//!   measured again.
//!
//! Target: −18 LUFS. Broadcast's −23 LUFS (EBU R128) leaves speech quiet
//! next to the system's other sounds on a laptop; streaming's −14 LUFS
//! needs heavy limiting of speech's 15 to 20 dB crest factor. −18 LUFS
//! (the AES streaming recommendation's range for speech, −16 to −20) keeps
//! most peaks under −1 dBFS without limiting. Not heard by anyone yet.

use serde::{Deserialize, Serialize};

pub use crate::zonos::conditions::integrated_loudness;

/// The loudness every voice is brought to.
pub const TARGET_LUFS: f64 = -18.0;
/// The highest sample allowed after a gain.
pub const CEILING_DBFS: f64 = -1.0;
/// The largest gain either way: past it, a take is too faint (its noise
/// would come up with it) or too loud to fix by gain alone.
pub const MAX_GAIN_DB: f64 = 20.0;
/// Generated speech measured before a provisional output gain, and before
/// the final one.
pub const PROVISIONAL_SECS: f64 = 2.0;
pub const FINAL_SECS: f64 = 8.0;

/// What was done to a reference (`referenceLevel` in `voice.json`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceLevel {
    /// Integrated loudness as taken, LUFS.
    pub measured_lufs: f64,
    /// Gain applied, dB (bounded).
    pub gain_db: f64,
    /// The take was fainter than the gain can fix: its level stays under the
    /// target (the review says the take is very faint).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub weak: bool,
}

/// The voice's output gain (`outputLevel` in `voice.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputLevel {
    /// Loudness of the speech measured, LUFS.
    pub measured_lufs: f64,
    /// Gain applied to every generation, dB.
    pub gain_db: f64,
    /// Seconds of speech measured.
    pub seconds: f64,
    /// The model parameters that change the level, as measured with
    /// (`model_params::output_key`); another key is measured again.
    #[serde(default)]
    pub params: String,
    pub measured_unix: u64,
}

/// The gain that brings `lufs` to the target, bounded; and whether the
/// bound was reached.
pub fn gain_to_target(lufs: f64) -> (f64, bool) {
    let want = TARGET_LUFS - lufs;
    let gain = want.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
    (gain, (gain - want).abs() > 1e-9)
}

fn db_to_amp(db: f64) -> f32 {
    10f64.powf(db / 20.0) as f32
}

/// Applies `gain_db` and keeps every sample at or under the ceiling with a
/// look-ahead limiter (2 ms look-ahead, 60 ms release): loud peaks are
/// turned down smoothly, never clipped.
pub fn apply_gain(samples: &mut [f32], rate: u32, gain_db: f64) {
    if gain_db.abs() < 1e-6 && peak(samples) <= db_to_amp(CEILING_DBFS) {
        return;
    }
    let g = db_to_amp(gain_db);
    for s in samples.iter_mut() {
        *s *= g;
    }
    limit(samples, rate);
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
}

/// The limiter: per-sample gain reductions, held over the look-ahead,
/// released slowly; the result never exceeds the ceiling.
pub fn limit(samples: &mut [f32], rate: u32) {
    let ceiling = db_to_amp(CEILING_DBFS);
    if peak(samples) <= ceiling {
        return;
    }
    let ahead = ((rate as f32) * 0.002).max(1.0) as usize;
    let release = 1.0 - (-1.0 / ((rate as f32) * 0.06).max(1.0)).exp();
    let need: Vec<f32> = samples
        .iter()
        .map(|s| {
            let a = s.abs();
            if a > ceiling { ceiling / a } else { 1.0 }
        })
        .collect();
    // The smallest gain needed within the look-ahead window.
    let mut held = vec![1.0f32; need.len()];
    for (i, h) in held.iter_mut().enumerate() {
        let end = (i + ahead + 1).min(need.len());
        *h = need[i..end].iter().copied().fold(1.0, f32::min);
    }
    let mut g = 1.0f32;
    for (s, h) in samples.iter_mut().zip(held) {
        g = (g + (1.0 - g) * release).min(h);
        *s *= g;
        // Rounding aside.
        *s = s.clamp(-ceiling, ceiling);
    }
}

/// Brings a reference to the target: what was measured and applied, or
/// `None` when nothing measurable was found (silence, under 0.4 s).
pub fn normalise_reference(samples: &mut [f32], rate: u32) -> Option<ReferenceLevel> {
    let measured = integrated_loudness(samples, rate)?;
    let (gain, bounded) = gain_to_target(measured);
    apply_gain(samples, rate, gain);
    Some(ReferenceLevel {
        measured_lufs: (measured * 10.0).round() / 10.0,
        gain_db: (gain * 10.0).round() / 10.0,
        weak: bounded && gain > 0.0,
    })
}

/// A voice's output being measured: the speech it generated, until enough.
#[derive(Debug, Clone, Default)]
pub struct Calibration {
    /// Mono samples at `rate` (one rate per voice and model).
    samples: Vec<f32>,
    rate: u32,
    params: String,
    /// The provisional gain, once [`PROVISIONAL_SECS`] were measured.
    pub provisional: Option<f64>,
}

/// What [`Calibration::offer`] concluded.
#[derive(Debug, Clone, PartialEq)]
pub enum Calibrated {
    /// Not enough yet (or nothing measurable).
    Gathering,
    /// A provisional gain, for the following sentences.
    Provisional(f64),
    /// The final level, to store with the voice.
    Final(OutputLevel),
}

impl Calibration {
    /// Adds one generated sentence (`samples` at `rate`, before any gain),
    /// made with the parameters `params`. Another rate or parameters start
    /// over.
    pub fn offer(&mut self, samples: &[f32], rate: u32, params: &str, now_unix: u64) -> Calibrated {
        if rate == 0 {
            return Calibrated::Gathering;
        }
        if self.rate != rate || self.params != params {
            *self = Self {
                rate,
                params: params.to_string(),
                ..Self::default()
            };
        }
        let cap = (FINAL_SECS * f64::from(rate)) as usize;
        let room = cap.saturating_sub(self.samples.len());
        self.samples
            .extend_from_slice(&samples[..samples.len().min(room)]);
        let secs = self.samples.len() as f64 / f64::from(rate);
        let Some(lufs) = integrated_loudness(&self.samples, rate) else {
            return Calibrated::Gathering;
        };
        let (gain, _) = gain_to_target(lufs);
        if secs + 1e-9 >= FINAL_SECS {
            return Calibrated::Final(OutputLevel {
                measured_lufs: (lufs * 10.0).round() / 10.0,
                gain_db: (gain * 10.0).round() / 10.0,
                seconds: (secs * 10.0).round() / 10.0,
                params: self.params.clone(),
                measured_unix: now_unix,
            });
        }
        if secs >= PROVISIONAL_SECS {
            self.provisional = Some(gain);
            return Calibrated::Provisional(gain);
        }
        Calibrated::Gathering
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1 kHz tone at `dbfs` peak: its BS.1770 loudness is close to its RMS
    /// level (the K filter is about +0.7 dB at 1 kHz).
    fn tone(dbfs: f64, secs: f64, rate: u32) -> Vec<f32> {
        let a = db_to_amp(dbfs);
        (0..(secs * f64::from(rate)) as usize)
            .map(|i| a * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / rate as f32).sin())
            .collect()
    }

    #[test]
    fn a_known_tone_measures_as_expected() {
        // RMS of a sine = peak − 3.01 dB; K-weighting at 1 kHz ≈ +0.69 dB,
        // and BS.1770's −0.691 offset: the sine at −20 dBFS peak ≈ −23 LUFS.
        let l = integrated_loudness(&tone(-20.0, 3.0, 48000), 48000).unwrap();
        assert!((l - (-23.0)).abs() < 0.3, "{l}");
    }

    #[test]
    fn gains_are_bounded() {
        assert_eq!(gain_to_target(-18.0), (0.0, false));
        assert_eq!(gain_to_target(-28.0), (10.0, false));
        assert_eq!(gain_to_target(-45.0), (20.0, true));
        assert_eq!(gain_to_target(5.0), (-20.0, true));
    }

    #[test]
    fn the_limiter_never_exceeds_the_ceiling() {
        let mut x = tone(-2.0, 1.0, 24000);
        apply_gain(&mut x, 24000, 12.0);
        let c = db_to_amp(CEILING_DBFS);
        assert!(peak(&x) <= c + 1e-6, "{}", peak(&x));
        // A single spike.
        let mut y = vec![0.0f32; 24000];
        y[1000] = 1.0;
        limit(&mut y, 24000);
        assert!(peak(&y) <= c + 1e-6);
    }

    #[test]
    fn references_quiet_loud_and_clipped() {
        let rate = 24000;
        // Quiet: brought up to the target.
        let mut q = tone(-35.0, 4.0, rate);
        let r = normalise_reference(&mut q, rate).unwrap();
        assert!(!r.weak);
        let after = integrated_loudness(&q, rate).unwrap();
        assert!((after - TARGET_LUFS).abs() < 0.5, "{after}");
        // Near silence: bounded, recorded as weak.
        let mut f = tone(-60.0, 4.0, rate);
        let r = normalise_reference(&mut f, rate).unwrap();
        assert!(r.weak && (r.gain_db - MAX_GAIN_DB).abs() < 1e-9);
        // Loud and clipped: turned down, under the ceiling.
        let mut l: Vec<f32> = tone(3.0, 4.0, rate)
            .iter()
            .map(|s| s.clamp(-1.0, 1.0))
            .collect();
        let r = normalise_reference(&mut l, rate).unwrap();
        assert!(r.gain_db < 0.0);
        assert!(peak(&l) <= db_to_amp(CEILING_DBFS) + 1e-6);
        // Silence: nothing to measure.
        assert!(normalise_reference(&mut vec![0.0; 48000], rate).is_none());
    }

    #[test]
    fn the_output_calibration_waits_then_settles_once() {
        let rate = 24000;
        let mut c = Calibration::default();
        // Under 2 s: gathering.
        assert_eq!(
            c.offer(&tone(-30.0, 1.5, rate), rate, "", 1),
            Calibrated::Gathering
        );
        // 3 s: a provisional gain (+15 dB or so).
        let Calibrated::Provisional(g) = c.offer(&tone(-30.0, 1.5, rate), rate, "", 1) else {
            panic!()
        };
        assert!((g - 15.0).abs() < 0.6, "{g}");
        // 8 s: final.
        let r = c.offer(&tone(-30.0, 6.0, rate), rate, "", 9);
        let Calibrated::Final(level) = r else {
            panic!("{r:?}")
        };
        assert!((level.gain_db - 15.0).abs() < 0.6 && level.seconds == 8.0);
        // Other parameters: measured again from nothing.
        assert_eq!(
            c.offer(&tone(-30.0, 1.0, rate), rate, "profile=normal", 9),
            Calibrated::Gathering
        );
    }

    /// Applied once: a calibrated gain brings generated speech to the
    /// target whether its reference was normalised or not (the output is
    /// what is measured).
    #[test]
    fn the_output_gain_is_applied_once() {
        let rate = 24000;
        for out_level in [-30.0, -24.0, -12.0] {
            let mut c = Calibration::default();
            let speech = tone(out_level, 8.0, rate);
            let Calibrated::Final(level) = c.offer(&speech, rate, "", 0) else {
                panic!()
            };
            let mut next = tone(out_level, 3.0, rate);
            apply_gain(&mut next, rate, level.gain_db);
            let l = integrated_loudness(&next, rate).unwrap();
            assert!(
                (l - TARGET_LUFS).abs() < 0.6 || peak(&next) >= db_to_amp(CEILING_DBFS) - 1e-3,
                "{out_level}: {l}"
            );
        }
    }

    #[test]
    fn stored_as_camel_case() {
        let r = ReferenceLevel {
            measured_lufs: -31.2,
            gain_db: 13.2,
            weak: false,
        };
        assert_eq!(
            serde_json::to_value(r).unwrap(),
            serde_json::json!({"measuredLufs": -31.2, "gainDb": 13.2})
        );
    }
}
