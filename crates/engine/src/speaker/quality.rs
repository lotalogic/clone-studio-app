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

//! The quality check of one enrolment phrase, before it is kept: speech for
//! a fair share of the phrase's reading time, a usable level, no clipping,
//! a noise floor well under the voice. Pure: 20 ms frames of the take's own
//! samples.
//!
//! The take arrives trimmed (the silence before and after the speech is
//! removed, 0.2 and 0.25 s of margin kept), so most of its frames are
//! speech. Counting only the frames well over the floor undercounted a read
//! sentence badly: 40 to 70 % of its reading time (soft consonants, stop
//! closures and short gaps between words fall under the gate), so a 3 s
//! sentence counted 1.2 to 2.0 s and failed a fixed 2 s minimum even
//! read clearly at -30 dBFS. Gaps of up to [`BRIDGE_SECS`] between speech
//! frames now count as speech (75 to 87 % of the reading time on the same
//! sentences, read at -30 to -48 dBFS over a -55 to -62 dBFS room), and a
//! take is judged against what its own phrase should take to read
//! ([`expected_read_secs`]), not a fixed length.

use serde::Serialize;

/// Frames of this length are measured.
const FRAME_SECS: f32 = 0.02;
/// A frame this far over the room (the 10th percentile frame) is speech...
const SPEECH_OVER_FLOOR_DB: f32 = 9.0;
/// ...and never under this.
const SPEECH_MIN_DB: f32 = -55.0;
/// A gap this short between two speech frames is part of the speech (a stop
/// closure, a soft consonant, the breath between two words).
const BRIDGE_SECS: f32 = 0.25;

/// The thresholds of [`PhraseQuality::issues`].
/// Speech must cover this share of the phrase's expected reading time...
pub const MIN_SPEECH_FRACTION: f32 = 0.45;
/// ...and never less than this.
pub const MIN_SPEECH_SECS: f32 = 1.0;
/// A MacBook's built-in microphone at arm's length reads a normal voice
/// around -35 to -45 dBFS; the speaker models normalise the level, so only
/// a voice lost near the floor of the microphone is refused.
pub const MIN_LEVEL_DBFS: f32 = -50.0;
pub const MAX_CLIPPED_FRACTION: f32 = 0.001;
pub const MIN_SNR_DB: f32 = 12.0;
/// The whole enrolment: the kept phrases together should hold this much
/// speech (six phrases of about 5 s count about 25 s).
pub const MIN_TOTAL_SPEECH_SECS: f32 = 18.0;

/// Letters and digits read per second, to estimate a phrase's reading time:
/// French sentences of 40 to 58 letters read in 3.0 to 4.6 s (12.5 to
/// 13.5 per second).
const LETTERS_PER_SEC: f32 = 13.0;

/// About how long `text` takes to read aloud at an ordinary pace.
pub fn expected_read_secs(text: &str) -> f32 {
    let letters = text.chars().filter(|c| c.is_alphanumeric()).count();
    (letters as f32 / LETTERS_PER_SEC).max(1.0)
}

/// What one phrase measured.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhraseQuality {
    pub duration_secs: f32,
    pub speech_secs: f32,
    /// RMS of the speech frames, dBFS.
    pub level_dbfs: f32,
    /// The room: the 10th percentile frame, dBFS.
    pub noise_dbfs: f32,
    /// Samples at full scale (|x| >= 0.99), as a fraction of all.
    pub clipped_fraction: f32,
}

/// Why a phrase is refused (the user records it again).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum QualityIssue {
    TooLittleSpeech,
    TooQuiet,
    Clipped,
    TooNoisy,
}

fn db(power: f32) -> f32 {
    10.0 * (power + 1e-12).log10()
}

impl PhraseQuality {
    pub fn snr_db(&self) -> f32 {
        self.level_dbfs - self.noise_dbfs
    }

    /// The speech a phrase expected to take `expected_secs` to read must
    /// hold.
    pub fn min_speech_for(expected_secs: f32) -> f32 {
        (MIN_SPEECH_FRACTION * expected_secs).max(MIN_SPEECH_SECS)
    }

    /// Everything wrong with a phrase expected to take `expected_secs` to
    /// read, worst first; empty when it is good.
    pub fn issues(&self, expected_secs: f32) -> Vec<QualityIssue> {
        let mut out = Vec::new();
        // Too quiet first: a whisper also has "too little speech".
        if self.level_dbfs < MIN_LEVEL_DBFS {
            out.push(QualityIssue::TooQuiet);
        }
        if self.clipped_fraction > MAX_CLIPPED_FRACTION {
            out.push(QualityIssue::Clipped);
        }
        if self.speech_secs < Self::min_speech_for(expected_secs) {
            out.push(QualityIssue::TooLittleSpeech);
        }
        if self.snr_db() < MIN_SNR_DB {
            out.push(QualityIssue::TooNoisy);
        }
        out
    }

    /// Good enough to keep when the user could not do better after
    /// refusals: some speech clearly over the room and not badly clipped.
    pub fn usable(&self) -> bool {
        self.speech_secs >= 0.5
            && self.level_dbfs >= -60.0
            && self.snr_db() >= 6.0
            && self.clipped_fraction <= 10.0 * MAX_CLIPPED_FRACTION
    }
}

/// Measures mono `samples` at `rate` Hz.
pub fn analyse(samples: &[f32], rate: u32) -> PhraseQuality {
    let rate = rate.max(1);
    let n = ((rate as f32 * FRAME_SECS) as usize).max(1);
    let frames: Vec<f32> = samples
        .chunks(n)
        .filter(|c| c.len() == n)
        .map(|c| db(c.iter().map(|x| x * x).sum::<f32>() / n as f32))
        .collect();
    let clipped = samples.iter().filter(|x| x.abs() >= 0.99).count();
    let duration_secs = samples.len() as f32 / rate as f32;
    if frames.is_empty() {
        return PhraseQuality {
            duration_secs,
            speech_secs: 0.0,
            level_dbfs: -120.0,
            noise_dbfs: -120.0,
            clipped_fraction: 0.0,
        };
    }
    let mut sorted = frames.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let noise = sorted[sorted.len() / 10];
    let gate = (noise + SPEECH_OVER_FLOOR_DB).max(SPEECH_MIN_DB);
    let bridge = (BRIDGE_SECS / FRAME_SECS).round() as usize;
    let mut speech_frames = 0usize;
    let mut power = 0.0f32;
    let mut loud = 0usize;
    let mut last: Option<usize> = None;
    for (i, f) in frames.iter().enumerate() {
        if *f <= gate {
            continue;
        }
        loud += 1;
        power += 10f32.powf(f / 10.0);
        speech_frames += 1;
        if let Some(p) = last {
            let gap = i - p - 1;
            if gap <= bridge {
                speech_frames += gap;
            }
        }
        last = Some(i);
    }
    // The level is the loud frames' only: bridged gaps would pull it down.
    let level = if loud == 0 {
        noise
    } else {
        db(power / loud as f32)
    };
    PhraseQuality {
        duration_secs,
        speech_secs: speech_frames as f32 * FRAME_SECS,
        level_dbfs: level,
        noise_dbfs: noise,
        clipped_fraction: clipped as f32 / samples.len().max(1) as f32,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const R: u32 = 16_000;

    fn noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }

    fn rms_db(x: &[f32]) -> f32 {
        db(x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32)
    }

    /// A read sentence as the take arrives (trimmed: 0.2 s of room before,
    /// 0.25 s after): syllables of 120 to 220 ms whose loudness varies by
    /// up to 18 dB (stressed vowels, soft consonants), 40 to 90 ms closures
    /// between them, a 300 ms gap every fourth word and `pauses` of 0.6 s
    /// mid-sentence; the voiced parts reach `level` dBFS RMS over a room at
    /// `room` dBFS RMS.
    pub(crate) fn sentence(secs: f32, level: f32, room: f32, pauses: usize) -> Vec<f32> {
        let mut seed = 99u32;
        let mut s = vec![0.0f32; (0.2 * R as f32) as usize];
        let mut speech = Vec::new();
        let mut word = 0;
        let pause_every = if pauses > 0 {
            (secs / (pauses as f32 + 1.0) * R as f32) as usize
        } else {
            usize::MAX
        };
        let mut next_pause = pause_every;
        while (speech.len() as f32) < secs * R as f32 {
            let syl = (0.12 + 0.1 * (noise(&mut seed) * 0.5 + 0.5)) * R as f32;
            let gain = 10f32.powf(-(noise(&mut seed) * 0.5 + 0.5) * 18.0 / 20.0);
            let f0 = 140.0 + 40.0 * noise(&mut seed);
            for i in 0..syl as usize {
                let t = i as f32 / R as f32;
                let env = (std::f32::consts::PI * i as f32 / syl).sin();
                let v = (std::f32::consts::TAU * f0 * t).sin()
                    + 0.5 * (std::f32::consts::TAU * 2.0 * f0 * t).sin()
                    + 0.3 * (std::f32::consts::TAU * 3.0 * f0 * t).sin();
                speech.push(gain * env * v);
            }
            word += 1;
            let gap = if word % 4 == 0 {
                0.3
            } else {
                0.04 + 0.05 * (noise(&mut seed) * 0.5 + 0.5)
            };
            speech.extend(std::iter::repeat_n(0.0, (gap * R as f32) as usize));
            if speech.len() >= next_pause {
                speech.extend(std::iter::repeat_n(0.0, (0.6 * R as f32) as usize));
                next_pause += pause_every;
            }
        }
        // Scale the voiced part to `level`.
        let voiced: Vec<f32> = speech.iter().copied().filter(|v| v.abs() > 1e-6).collect();
        let g = 10f32.powf((level - rms_db(&voiced)) / 20.0);
        s.extend(speech.iter().map(|v| v * g));
        s.extend(std::iter::repeat_n(0.0, (0.25 * R as f32) as usize));
        let room_g = 10f32.powf(room / 20.0) * 3f32.sqrt();
        let mut lp = 0.0f32;
        for v in s.iter_mut() {
            // A little low-passed, like a room.
            lp = 0.7 * lp + 0.3 * noise(&mut seed);
            *v += room_g * lp * 1.6;
        }
        s
    }

    #[test]
    fn a_read_sentence_passes_at_ordinary_and_quiet_levels() {
        // A 3.5 s sentence (about 45 letters), as a MacBook reads a voice
        // from near to arm's length.
        let expected = 3.5;
        for (level, room) in [
            (-30.0, -60.0),
            (-38.0, -58.0),
            (-45.0, -60.0),
            (-40.0, -55.0),
        ] {
            let q = analyse(&sentence(3.5, level, room, 0), R);
            assert!(q.issues(expected).is_empty(), "{level}/{room}: {q:?}");
            assert!(
                q.speech_secs >= 0.6 * expected,
                "{level}/{room}: {} s counted",
                q.speech_secs
            );
        }
        // With a natural pause in the middle.
        let q = analyse(&sentence(4.5, -40.0, -58.0, 1), R);
        assert!(q.issues(4.5).is_empty(), "{q:?}");
    }

    #[test]
    fn the_expected_length_comes_from_the_phrase() {
        let e =
            expected_read_secs("Le petit chat gris joue avec une pelote de laine sous la table.");
        assert!((3.5..4.5).contains(&e), "{e}");
        assert_eq!(expected_read_secs(""), 1.0);
        assert_eq!(PhraseQuality::min_speech_for(1.0), MIN_SPEECH_SECS);
        assert!((PhraseQuality::min_speech_for(5.0) - 2.25).abs() < 1e-6);
    }

    #[test]
    fn problems_are_named() {
        // A sentence stopped after its first second.
        let q = analyse(&sentence(0.8, -35.0, -60.0, 0), R);
        assert_eq!(q.issues(4.0), [QualityIssue::TooLittleSpeech], "{q:?}");
        // A voice lost at the bottom of the microphone.
        let q = analyse(&sentence(4.0, -56.0, -75.0, 0), R);
        assert!(q.issues(4.0).contains(&QualityIssue::TooQuiet), "{q:?}");
        // Clipped.
        let clipped: Vec<f32> = sentence(4.0, -6.0, -60.0, 0)
            .iter()
            .map(|x| (x * 4.0).clamp(-1.0, 1.0))
            .collect();
        assert!(
            analyse(&clipped, R)
                .issues(4.0)
                .contains(&QualityIssue::Clipped)
        );
        // Buried in the room.
        let q = analyse(&sentence(4.0, -42.0, -40.0, 0), R);
        assert!(q.issues(4.0).contains(&QualityIssue::TooNoisy), "{q:?}");
        // Silence: nothing at all.
        let silent = vec![0.0; R as usize * 4];
        let q = analyse(&silent, R);
        assert!(!q.issues(4.0).is_empty());
        assert!(!q.usable());
        assert!(
            analyse(&[], R)
                .issues(4.0)
                .contains(&QualityIssue::TooLittleSpeech)
        );
    }

    #[test]
    fn usable_is_lenient_but_not_blind() {
        // Short but clear: refused, yet usable after refusals.
        let q = analyse(&sentence(1.2, -40.0, -60.0, 0), R);
        assert!(!q.issues(5.0).is_empty());
        assert!(q.usable(), "{q:?}");
        // Room noise only: never.
        let mut seed = 3u32;
        let room: Vec<f32> = (0..R * 4).map(|_| 0.003 * noise(&mut seed)).collect();
        assert!(!analyse(&room, R).usable());
        // Heavily clipped: never.
        let clipped: Vec<f32> = sentence(4.0, 0.0, -60.0, 0)
            .iter()
            .map(|x| (x * 8.0).clamp(-1.0, 1.0))
            .collect();
        assert!(!analyse(&clipped, R).usable());
    }
}
