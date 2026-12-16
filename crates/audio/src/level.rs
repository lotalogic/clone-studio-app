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

use serde::Serialize;

/// Floor of the dBFS scale; silence reports this value.
pub const MIN_DB: f32 = -60.0;

/// Linear peak at or above which a block is reported as clipped. Slightly
/// below 1.0 because integer devices top out at `(2^(n-1) - 1) / 2^(n-1)`.
pub const CLIP_THRESHOLD: f32 = 0.999;

/// Level of one metering block (about 33 ms).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    /// RMS in dBFS, clamped to [-60, 0].
    pub rms_db: f32,
    /// Peak in dBFS, clamped to [-60, 0].
    pub peak_db: f32,
    pub clipped: bool,
}

/// Converts a linear amplitude to dBFS clamped to [`MIN_DB`, 0].
pub fn amplitude_to_db(amplitude: f32) -> f32 {
    // Also catches NaN and negative input.
    if amplitude.is_nan() || amplitude <= 0.0 {
        return MIN_DB;
    }
    (20.0 * amplitude.log10()).clamp(MIN_DB, 0.0)
}

impl Level {
    pub const SILENCE: Level = Level {
        rms_db: MIN_DB,
        peak_db: MIN_DB,
        clipped: false,
    };

    /// Level of a block of samples (interleaved channels are fine: RMS and
    /// peak are taken over every sample).
    pub fn from_samples(samples: &[f32]) -> Level {
        let mut meter = LevelMeter::new(samples.len().max(1));
        let mut out = Level::SILENCE;
        for &s in samples {
            if let Some(l) = meter.push(s) {
                out = l;
            }
        }
        out
    }

    fn from_stats(sum_sq: f64, count: usize, peak: f32) -> Level {
        let rms = if count == 0 {
            0.0
        } else {
            (sum_sq / count as f64).sqrt() as f32
        };
        Level {
            rms_db: amplitude_to_db(rms),
            peak_db: amplitude_to_db(peak),
            clipped: peak >= CLIP_THRESHOLD,
        }
    }
}

/// Accumulates samples and yields a [`Level`] every `window` samples, so the
/// output rate does not depend on the size of the device's callback buffers.
#[derive(Debug, Clone)]
pub struct LevelMeter {
    window: usize,
    count: usize,
    sum_sq: f64,
    peak: f32,
}

impl LevelMeter {
    pub fn new(window: usize) -> Self {
        LevelMeter {
            window: window.max(1),
            count: 0,
            sum_sq: 0.0,
            peak: 0.0,
        }
    }

    /// Meter emitting `rate_hz` levels per second for an interleaved stream.
    pub fn for_stream(sample_rate: u32, channels: u16, rate_hz: u32) -> Self {
        let frames = (sample_rate / rate_hz.max(1)).max(1) as usize;
        Self::new(frames * channels.max(1) as usize)
    }

    pub fn push(&mut self, sample: f32) -> Option<Level> {
        // NaN from a broken driver must not poison the running sum.
        let s = if sample.is_finite() { sample } else { 0.0 };
        self.sum_sq += f64::from(s) * f64::from(s);
        self.peak = self.peak.max(s.abs());
        self.count += 1;
        if self.count < self.window {
            return None;
        }
        let level = Level::from_stats(self.sum_sq, self.count, self.peak);
        self.count = 0;
        self.sum_sq = 0.0;
        self.peak = 0.0;
        Some(level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine(freq: f32, rate: u32, secs: f32, amp: f32) -> Vec<f32> {
        let n = (rate as f32 * secs) as usize;
        (0..n)
            .map(|i| amp * (TAU * freq * i as f32 / rate as f32).sin())
            .collect()
    }

    #[test]
    fn silence_is_floor() {
        let l = Level::from_samples(&[0.0; 1000]);
        assert_eq!(l.rms_db, MIN_DB);
        assert_eq!(l.peak_db, MIN_DB);
        assert!(!l.clipped);
        assert_eq!(Level::from_samples(&[]), Level::SILENCE);
    }

    #[test]
    fn full_scale_sine_is_minus_3_db() {
        let l = Level::from_samples(&sine(1000.0, 48_000, 0.1, 1.0));
        assert!((l.rms_db - -3.01).abs() < 0.05, "rms {}", l.rms_db);
        assert!(l.peak_db > -0.01);
        assert!(l.clipped);
    }

    #[test]
    fn half_scale_sine() {
        let l = Level::from_samples(&sine(440.0, 48_000, 0.1, 0.5));
        assert!((l.rms_db - -9.03).abs() < 0.05, "rms {}", l.rms_db);
        assert!((l.peak_db - -6.02).abs() < 0.05, "peak {}", l.peak_db);
        assert!(!l.clipped);
    }

    #[test]
    fn clamps_and_handles_bad_input() {
        assert_eq!(amplitude_to_db(2.0), 0.0);
        assert_eq!(amplitude_to_db(1e-9), MIN_DB);
        assert_eq!(amplitude_to_db(f32::NAN), MIN_DB);
        assert_eq!(amplitude_to_db(-1.0), MIN_DB);
        let l = Level::from_samples(&[f32::NAN, 0.0]);
        assert_eq!(l, Level::SILENCE);
    }

    #[test]
    fn clip_detection() {
        let mut s = vec![0.1; 100];
        s[50] = -1.0;
        assert!(Level::from_samples(&s).clipped);
        s[50] = 0.9;
        assert!(!Level::from_samples(&s).clipped);
    }

    #[test]
    fn meter_emits_per_window_regardless_of_buffer_sizes() {
        // 48 kHz stereo at 30 Hz: 1600 frames = 3200 samples per level.
        let mut m = LevelMeter::for_stream(48_000, 2, 30);
        let signal = vec![0.25f32; 48_000 * 2];
        let mut emitted = 0;
        let mut offset = 0;
        // Irregular buffer sizes, as some hosts deliver.
        for size in [7usize, 512, 1, 3000, 4096].iter().cycle() {
            if offset >= signal.len() {
                break;
            }
            let end = (offset + size).min(signal.len());
            for &s in &signal[offset..end] {
                if let Some(l) = m.push(s) {
                    emitted += 1;
                    assert!((l.rms_db - amplitude_to_db(0.25)).abs() < 1e-3);
                }
            }
            offset = end;
        }
        assert_eq!(emitted, 30);
    }
}
