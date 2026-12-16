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

//! Removal of the dead time before and after the speech in a reference take.
//!
//! People wait a moment after pressing record and before pressing stop. That
//! padding is cut so that the duration rules, the transcript and the cloning
//! all see the speech only. Pauses inside the speech are never touched: only
//! what lies before the first and after the last stretch of speech is removed.
//!
//! # Method
//!
//! 1. The take is high-passed (first order, [`HIGH_PASS_HZ`]) for analysis
//!    only, so that DC offset, rumble and desk bumps weigh less, then cut into
//!    [`FRAME_SECS`] frames whose mean power is taken in dB.
//! 2. Real microphones are never digitally silent (the built-in Mac mic idles
//!    around -48 dBFS peak), and rooms and speakers differ by tens of dB, so a
//!    fixed threshold cannot work everywhere. The thresholds are derived from
//!    the take itself: its noise floor is a low percentile of the frame levels
//!    ([`NOISE_PERCENTILE`]) and its speech level a high one
//!    ([`SPEECH_PERCENTILE`]). Percentiles rather than min and max, so that a
//!    click cannot pose as the speech level and a dropout cannot pose as the
//!    noise floor.
//! 3. If the speech level is too low in absolute terms ([`MIN_SPEECH_DB`]) or
//!    too close to the noise floor ([`MIN_SNR_DB`]), the take is treated as
//!    having no speech and returned unchanged.
//! 4. Two thresholds with hysteresis. The high one sits halfway between noise
//!    and speech in dB ([`HIGH_FRACTION`], at least [`HIGH_MIN_ABOVE_NOISE_DB`]
//!    over the noise). Speech is anchored only where at least
//!    [`SUSTAIN_FRACTION`] of a [`TrimOptions::min_speech_secs`] window is above
//!    it, which a click, a key press or a breath does not achieve (too short or
//!    too quiet), while every spoken sentence does on its vowels.
//! 5. From the first and last anchors the speech is extended outwards over the
//!    frames above the low threshold, [`LOW_ABOVE_NOISE_DB`] over the noise,
//!    bridging dips up to [`EXTEND_GAP_SECS`] and going at most
//!    [`EXTEND_MAX_SECS`]. This recovers soft onsets and tails that are too
//!    quiet to anchor: an initial f, s or h, a final consonant, a decaying vowel.
//! 6. A fixed safety margin is kept on each side of the extended speech (the
//!    quietest part of a fricative can sit below any threshold) and the cut
//!    points get a short linear fade so the result does not click.
//!
//! Cost: one pass over the samples plus two O(n) selections on the frame
//! levels (100 per second). A 30 s take at 48 kHz takes 10 to 15 ms (debug or
//! release build) on an Apple Silicon Mac.

use crate::clip::Clip;

/// Analysis frame. 10 ms is the usual speech-analysis hop: short enough to
/// place the cut within a few ms of the margin, long enough that a frame's
/// power is stable at any sample rate (441 samples at 44.1 kHz).
pub const FRAME_SECS: f32 = 0.010;

/// Cut-off of the analysis high-pass. Below about 80 Hz there is no speech
/// (adult voices start around 85 Hz) but there is DC, mains hum, handling noise
/// and the thump of a desk bump.
pub const HIGH_PASS_HZ: f32 = 80.0;

/// Noise floor estimate: 10th percentile of the frame levels. Takes always
/// have some padding and pauses, so at least a tenth of the frames is
/// background, and this ignores the rare dropout below it.
pub const NOISE_PERCENTILE: f32 = 0.10;

/// Speech level estimate: 98th percentile of the frame levels, i.e. the loud
/// vowels. High enough to land on speech even when it fills only a few
/// seconds of a long take, low enough that a handful of click frames (a click
/// is one to three frames) cannot set it.
pub const SPEECH_PERCENTILE: f32 = 0.98;

/// Below this speech level (dBFS, 10 ms RMS) the take is considered empty.
/// Normal speech at a laptop mic reads -30 to -10 dBFS on its vowels; -50 is
/// a whisper at arm's length, near the idle level of a noisy mic.
pub const MIN_SPEECH_DB: f32 = -50.0;

/// Minimum distance between speech level and noise floor for the take to
/// count as containing speech. Steady noise (a fan, hiss) spreads its 10 ms
/// levels over only a few dB, so 12 dB rejects noise-only takes while any
/// audible speaker clears it easily.
pub const MIN_SNR_DB: f32 = 12.0;

/// Position of the anchoring threshold between noise floor (0) and speech
/// level (1), in dB. Halfway puts it well above breaths and room noise, and
/// well below the vowels of every syllable that is not swallowed.
pub const HIGH_FRACTION: f32 = 0.5;

/// The anchoring threshold is at least this far above the noise floor, so
/// that a take with little dynamic range does not anchor on noise bumps.
pub const HIGH_MIN_ABOVE_NOISE_DB: f32 = 10.0;

/// Extension threshold above the noise floor. 6 dB means "clearly more energy
/// than the background": enough for a fricative or a breathy onset, rarely
/// reached by steady noise. False positives are bounded by
/// [`EXTEND_GAP_SECS`] and [`EXTEND_MAX_SECS`].
pub const LOW_ABOVE_NOISE_DB: f32 = 6.0;

/// Absolute floors for the thresholds (dBFS). On a near digital-silent take
/// (noise at -90) a relative threshold would follow dither and reverb tails;
/// nothing below these levels is audible in a voice clip anyway.
pub const HIGH_FLOOR_DB: f32 = -60.0;
/// See [`HIGH_FLOOR_DB`].
pub const LOW_FLOOR_DB: f32 = -70.0;

/// Share of the anchoring window that must be above the high threshold. 80%
/// tolerates a short dip (a stop closure) inside a voiced stretch.
pub const SUSTAIN_FRACTION: f32 = 0.8;

/// Largest dip below the low threshold bridged while extending: the closure
/// before a final stop's release (the "t" of "test") lasts 50 to 150 ms.
pub const EXTEND_GAP_SECS: f32 = 0.15;

/// Farthest the extension may reach beyond the anchors. A long initial "sss"
/// or a hesitant "euh" lasts a few hundred ms; this keeps fluctuating noise
/// from dragging the cut back to the start of the take.
pub const EXTEND_MAX_SECS: f32 = 0.6;

/// Settings for [`Clip::trim_silence`]. `Default` gives the values the app
/// uses; see the associated constants for the reasoning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrimOptions {
    /// Kept before the first detected speech.
    pub margin_start_secs: f32,
    /// Kept after the last detected speech.
    pub margin_end_secs: f32,
    /// Speech must last this long to anchor the trim.
    pub min_speech_secs: f32,
    /// Linear fade applied at a cut point (not at an untouched end).
    pub fade_secs: f32,
}

impl TrimOptions {
    /// 200 ms: covers the part of a soft onset that sits below every
    /// threshold (the start of an "f" or "h", an inhaled breath right before
    /// speaking) without leaving an audible gap before the first word.
    pub const DEFAULT_MARGIN_START_SECS: f32 = 0.2;
    /// 250 ms: a little more than at the start, because endings fade slowly
    /// (trailing vowels, room reverberation, a final "s").
    pub const DEFAULT_MARGIN_END_SECS: f32 = 0.25;
    /// 100 ms: a click or key press lasts under 50 ms, a vowel 80 to 200 ms
    /// and a sentence has many, so the first or last syllable may not anchor
    /// but is then recovered by the extension and the margin.
    pub const DEFAULT_MIN_SPEECH_SECS: f32 = 0.1;
    /// 5 ms: long enough to remove the step at the cut, short enough to be
    /// inside the margin, i.e. over background only.
    pub const DEFAULT_FADE_SECS: f32 = 0.005;
}

impl Default for TrimOptions {
    fn default() -> Self {
        TrimOptions {
            margin_start_secs: Self::DEFAULT_MARGIN_START_SECS,
            margin_end_secs: Self::DEFAULT_MARGIN_END_SECS,
            min_speech_secs: Self::DEFAULT_MIN_SPEECH_SECS,
            fade_secs: Self::DEFAULT_FADE_SECS,
        }
    }
}

/// Result of [`Clip::trim_silence`].
/// `clip` length plus the two removed durations equals the input length.
#[derive(Debug, Clone, PartialEq)]
pub struct Trimmed {
    pub clip: Clip,
    pub removed_start_secs: f32,
    pub removed_end_secs: f32,
    /// False when no speech was detected; the clip is then the input, unchanged.
    pub speech_found: bool,
}

impl Clip {
    /// Removes the non-speech before the first and after the last sustained
    /// speech, keeping a margin and fading the cut points. Pauses inside the
    /// speech are kept. If no speech is detected (silence, noise only, a clip
    /// too short to analyse, a zero sample rate) the clip is returned
    /// unchanged with nothing removed, so the result is never empty unless
    /// the input is.
    #[must_use]
    pub fn trim_silence(&self, opts: &TrimOptions) -> Trimmed {
        let Some((start, end)) = speech_range(&self.samples, self.sample_rate, opts) else {
            return Trimmed {
                clip: self.clone(),
                removed_start_secs: 0.0,
                removed_end_secs: 0.0,
                speech_found: false,
            };
        };
        let mut samples = self.samples[start..end].to_vec();
        let fade = secs_to_samples(opts.fade_secs, self.sample_rate).min(samples.len() / 2);
        if fade > 0 {
            let n = samples.len();
            for i in 0..fade {
                let g = i as f32 / fade as f32;
                if start > 0 {
                    samples[i] *= g;
                }
                if end < self.samples.len() {
                    samples[n - 1 - i] *= g;
                }
            }
        }
        let rate = self.sample_rate as f32;
        Trimmed {
            clip: Clip::new(samples, self.sample_rate),
            removed_start_secs: start as f32 / rate,
            removed_end_secs: (self.samples.len() - end) as f32 / rate,
            speech_found: true,
        }
    }
}

pub(crate) fn secs_to_samples(secs: f32, rate: u32) -> usize {
    if secs.is_finite() && secs > 0.0 {
        (secs * rate as f32).round() as usize
    } else {
        0
    }
}

/// Kept sample range `start..end` (margins included, non-empty), or `None`
/// when no speech is found.
fn speech_range(samples: &[f32], rate: u32, opts: &TrimOptions) -> Option<(usize, usize)> {
    if rate == 0 {
        return None;
    }
    let frame = secs_to_samples(FRAME_SECS, rate).max(1);
    let frame_secs = frame as f32 / rate as f32;
    let to_frames = |secs: f32| {
        if secs.is_finite() && secs > 0.0 {
            (secs / frame_secs).round() as usize
        } else {
            0
        }
    };
    let sustain = to_frames(opts.min_speech_secs).max(1);
    let db = frame_levels(samples, rate, frame);
    if db.len() < sustain {
        return None;
    }

    let mut sorted = db.clone();
    let noise = percentile(&mut sorted, NOISE_PERCENTILE);
    let speech = percentile(&mut sorted, SPEECH_PERCENTILE);
    if speech < MIN_SPEECH_DB || speech - noise < MIN_SNR_DB {
        return None;
    }
    let high = (noise + HIGH_FRACTION * (speech - noise))
        .max(noise + HIGH_MIN_ABOVE_NOISE_DB)
        .max(HIGH_FLOOR_DB);
    let low = (noise + LOW_ABOVE_NOISE_DB).max(LOW_FLOOR_DB);

    // Sliding count of frames above `high` over windows of `sustain` frames;
    // the first and last qualifying windows give the anchors.
    let need = ((SUSTAIN_FRACTION * sustain as f32).ceil() as usize).clamp(1, sustain);
    let above = |i: usize| db[i] > high;
    let mut count = (0..sustain).filter(|&i| above(i)).count();
    let mut first_win = None;
    let mut last_win = None;
    for w in 0..=db.len() - sustain {
        if w > 0 {
            count -= usize::from(above(w - 1));
            count += usize::from(above(w + sustain - 1));
        }
        if count >= need {
            first_win.get_or_insert(w);
            last_win = Some(w);
        }
    }
    let (first_win, last_win) = (first_win?, last_win?);
    // A qualifying window has at least one frame above `high`.
    let first = (first_win..first_win + sustain).find(|&i| above(i))?;
    let last = (last_win..last_win + sustain).rev().find(|&i| above(i))?;

    let gap = to_frames(EXTEND_GAP_SECS);
    let reach = to_frames(EXTEND_MAX_SECS);
    let mut s = first;
    for i in (first.saturating_sub(reach)..first).rev() {
        if db[i] > low {
            s = i;
        } else if s - i > gap {
            break;
        }
    }
    let mut e = last;
    let tail_end = (last + 1 + reach).min(db.len());
    for (i, &level) in db.iter().enumerate().take(tail_end).skip(last + 1) {
        if level > low {
            e = i;
        } else if i - e > gap {
            break;
        }
    }

    let start = (s * frame).saturating_sub(secs_to_samples(opts.margin_start_secs, rate));
    let end = ((e + 1) * frame + secs_to_samples(opts.margin_end_secs, rate)).min(samples.len());
    Some((start, end))
}

/// Mean power in dB of each full frame of the high-passed signal. A trailing
/// partial frame is ignored (it is at most 10 ms, and covered by the margin).
pub(crate) fn frame_levels(samples: &[f32], rate: u32, frame: usize) -> Vec<f32> {
    // One-pole high-pass: y[n] = a * (y[n-1] + x[n] - x[n-1]).
    let rc = 1.0 / (std::f32::consts::TAU * HIGH_PASS_HZ);
    let a = rc / (rc + 1.0 / rate as f32);
    let clean = |x: f32| if x.is_finite() { x } else { 0.0 };
    // Start from the first sample so a DC offset does not produce a step.
    let mut px = samples.first().copied().map_or(0.0, clean);
    let mut py = 0.0f32;
    samples
        .chunks_exact(frame)
        .map(|chunk| {
            let mut acc = 0.0f64;
            for &x in chunk {
                let x = clean(x);
                py = a * (py + x - px);
                px = x;
                acc += f64::from(py) * f64::from(py);
            }
            // 1e-12 sets a -120 dB floor for digital silence.
            (10.0 * (acc / frame as f64 + 1e-12).log10()) as f32
        })
        .collect()
}

/// `p`-quantile (0..=1) of non-empty `v`, which is reordered.
pub(crate) fn percentile(v: &mut [f32], p: f32) -> f32 {
    let k = ((v.len() - 1) as f32 * p).round() as usize;
    *v.select_nth_unstable_by(k, f32::total_cmp).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal::{NOISE_DB, Noise, add_speech, db_to_amp, take};

    fn add_click(out: &mut [f32], rate: u32, at: f32, amp: f32, len_secs: f32) {
        let a = (at * rate as f32) as usize;
        let n = (len_secs * rate as f32) as usize;
        let mut noise = Noise(99);
        for i in 0..n.min(out.len() - a) {
            let decay = (-(i as f32) / (n as f32 / 4.0)).exp();
            out[a + i] += amp * decay * noise.next();
        }
    }

    fn kept(t: &Trimmed) -> (f32, f32) {
        let start = t.removed_start_secs;
        (start, start + t.clip.duration_secs())
    }

    fn assert_close(actual: f32, expected: f32, tol: f32, what: &str) {
        assert!(
            (actual - expected).abs() <= tol,
            "{what}: {actual:.3} s, expected {expected:.3} s"
        );
    }

    const DEF: TrimOptions = TrimOptions {
        margin_start_secs: TrimOptions::DEFAULT_MARGIN_START_SECS,
        margin_end_secs: TrimOptions::DEFAULT_MARGIN_END_SECS,
        min_speech_secs: TrimOptions::DEFAULT_MIN_SPEECH_SECS,
        fade_secs: TrimOptions::DEFAULT_FADE_SECS,
    };

    #[test]
    fn default_matches_constants() {
        assert_eq!(TrimOptions::default(), DEF);
    }

    #[test]
    fn trims_noise_around_speech_at_any_rate() {
        for rate in [16_000, 22_050, 44_100, 48_000, 96_000] {
            let mut s = take(rate, 8.0);
            add_speech(&mut s, rate, 2.0, 5.0, 0.3);
            let len = s.len();
            let t = Clip::new(s, rate).trim_silence(&DEF);
            assert!(t.speech_found);
            let (a, b) = kept(&t);
            // Syllables start at 2.0 and the last one ends at 4.95.
            assert_close(a, 2.0 - DEF.margin_start_secs, 0.03, "start");
            assert_close(b, 4.95 + DEF.margin_end_secs, 0.03, "end");
            let total = t.clip.samples.len() as f32
                + (t.removed_start_secs + t.removed_end_secs) * rate as f32;
            assert!((total - len as f32).abs() < 1.0, "{rate}: {total} vs {len}");
        }
    }

    #[test]
    fn trims_digital_silence_around_speech() {
        let rate = 48_000;
        let mut s = vec![0.0; rate as usize * 6];
        add_speech(&mut s, rate, 1.5, 4.0, 0.5);
        let (a, b) = kept(&Clip::new(s, rate).trim_silence(&DEF));
        assert_close(a, 1.3, 0.03, "start");
        assert_close(b, 3.95 + 0.25, 0.03, "end");
    }

    #[test]
    fn clicks_near_the_ends_do_not_anchor() {
        let rate = 44_100;
        for click_len in [0.005, 0.03] {
            let mut s = take(rate, 8.0);
            add_click(&mut s, rate, 0.3, 0.8, click_len);
            add_speech(&mut s, rate, 2.0, 5.0, 0.3);
            add_click(&mut s, rate, 7.6, 0.8, click_len);
            let (a, b) = kept(&Clip::new(s, rate).trim_silence(&DEF));
            assert_close(a, 1.8, 0.03, "start");
            assert_close(b, 5.2, 0.03, "end");
        }
    }

    #[test]
    fn breath_before_speech_does_not_anchor() {
        // A 400 ms breath 15 dB over the noise, well before the speech.
        let rate = 48_000;
        let mut s = take(rate, 8.0);
        let r = rate as f32;
        Noise(3).fill(
            &mut s[(1.0 * r) as usize..(1.4 * r) as usize],
            db_to_amp(NOISE_DB + 15.0),
        );
        add_speech(&mut s, rate, 3.0, 6.0, 0.3);
        let (a, _) = kept(&Clip::new(s, rate).trim_silence(&DEF));
        assert_close(a, 2.8, 0.03, "start");
    }

    #[test]
    fn internal_pauses_are_kept() {
        let rate = 48_000;
        let mut s = take(rate, 10.0);
        add_speech(&mut s, rate, 2.0, 3.0, 0.3);
        add_speech(&mut s, rate, 4.5, 5.5, 0.3); // 1.5 s pause before
        add_speech(&mut s, rate, 6.5, 7.5, 0.3); // 1.0 s pause before
        let clip = Clip::new(s, rate);
        let t = clip.trim_silence(&DEF);
        let (a, b) = kept(&t);
        assert_close(a, 1.8, 0.03, "start");
        assert_close(b, 7.45 + 0.25, 0.03, "end");
        // The middle is the input sample for sample.
        let off = (a * rate as f32).round() as usize;
        let mid = rate as usize * 2..rate as usize * 7;
        assert_eq!(
            &t.clip.samples[mid.start - off..mid.end - off],
            &clip.samples[mid]
        );
    }

    #[test]
    fn silence_and_noise_only_are_unchanged() {
        let rate = 48_000;
        let mut loud_noise = vec![0.0; rate as usize * 5];
        Noise(5).fill(&mut loud_noise, db_to_amp(-30.0));
        for s in [
            vec![0.0; rate as usize * 5],
            take(rate, 5.0),
            loud_noise,
            vec![0.01; rate as usize * 2],
        ] {
            let clip = Clip::new(s, rate);
            let t = clip.trim_silence(&DEF);
            assert!(!t.speech_found);
            assert_eq!(t.clip, clip);
            assert_eq!((t.removed_start_secs, t.removed_end_secs), (0.0, 0.0));
        }
    }

    #[test]
    fn tight_clip_keeps_all_its_speech() {
        let rate = 48_000;
        let mut s = take(rate, 4.0);
        add_speech(&mut s, rate, 0.05, 3.95, 0.3);
        let t = Clip::new(s, rate).trim_silence(&DEF);
        let (a, b) = kept(&t);
        assert!(a <= 0.05 && b >= 3.95, "kept {a}..{b}");
        assert_eq!(t.removed_start_secs, 0.0);
    }

    #[test]
    fn quiet_onset_just_above_noise_is_kept() {
        // 300 ms of fricative-like noise 9 dB over the background, then speech.
        let rate = 44_100;
        let mut s = take(rate, 7.0);
        let r = rate as f32;
        Noise(11).fill(
            &mut s[(2.0 * r) as usize..(2.3 * r) as usize],
            db_to_amp(NOISE_DB + 9.0),
        );
        add_speech(&mut s, rate, 2.3, 5.0, 0.3);
        Noise(12).fill(
            &mut s[(4.95 * r) as usize..(5.3 * r) as usize],
            db_to_amp(NOISE_DB + 9.0),
        );
        let (a, b) = kept(&Clip::new(s, rate).trim_silence(&DEF));
        assert_close(a, 2.0 - DEF.margin_start_secs, 0.03, "start");
        assert_close(b, 5.3 + DEF.margin_end_secs, 0.03, "end");
    }

    #[test]
    fn cut_points_are_faded() {
        let rate = 48_000;
        let mut s = vec![0.0; rate as usize * 6];
        Noise(1).fill(&mut s, 0.05); // loud enough to click if cut hard
        add_speech(&mut s, rate, 2.0, 4.0, 0.9);
        let t = Clip::new(s, rate).trim_silence(&DEF);
        assert!(t.removed_start_secs > 0.0 && t.removed_end_secs > 0.0);
        let out = &t.clip.samples;
        assert_eq!(out[0], 0.0);
        assert!(out[out.len() - 1].abs() < 0.05 / 100.0);
        assert!(out[..24].iter().all(|x| x.abs() < 0.2 * 0.5));
    }

    #[test]
    fn short_and_degenerate_clips_do_not_panic() {
        for len in [0, 1, 2, 47, 480, 4_799, 4_800, 9_600, 24_000] {
            // Noise, then a speech burst in the second half.
            let mut s = vec![0.0; len];
            Noise(2).fill(&mut s, 0.001);
            add_speech(&mut s, 48_000, len as f32 / 96_000.0, 1.0, 0.3);
            for clip in [Clip::new(s.clone(), 48_000), Clip::new(s, 0)] {
                let t = clip.trim_silence(&DEF);
                assert_eq!(t.clip.is_empty(), len == 0, "len {len}");
                assert!(t.clip.samples.len() <= len);
            }
        }
        let odd = TrimOptions {
            margin_start_secs: f32::NAN,
            margin_end_secs: -1.0,
            min_speech_secs: 0.0,
            fade_secs: 10.0,
        };
        let mut s = take(8_000, 3.0);
        add_speech(&mut s, 8_000, 1.0, 2.0, 0.3);
        s[100] = f32::NAN;
        let t = Clip::new(s, 8_000).trim_silence(&odd);
        assert!(t.speech_found && !t.clip.is_empty());
    }

    #[test]
    fn short_speech_in_long_take() {
        // 1 s of speech in a 30 s take is still found.
        let rate = 48_000;
        let mut s = take(rate, 30.0);
        add_speech(&mut s, rate, 20.0, 21.0, 0.3);
        let (a, b) = kept(&Clip::new(s, rate).trim_silence(&DEF));
        assert_close(a, 19.8, 0.03, "start");
        assert_close(b, 20.95 + 0.25, 0.03, "end");
    }
}
