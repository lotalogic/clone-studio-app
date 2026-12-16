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

//! Shortening of a reference take to a maximum length, cut at a pause.
//!
//! OmniVoice reprocesses the whole reference at every generation, so a longer
//! reference makes every generation slower for no gain in likeness past about
//! 10 s. A take that is still too long after [`Clip::trim_silence`] is cut,
//! preferably in a pause so that no word is chopped.
//!
//! # Method
//!
//! 1. The frame levels and the noise and speech estimates are those of the
//!    trim (same high-pass, frames and percentiles; see `trim.rs`).
//!    Without detectable speech (too quiet, too little contrast) there is no
//!    pause to look for.
//! 2. A frame is quiet when its level is under [`PAUSE_FRACTION`] of the way
//!    from the noise floor to the speech level in dB (at least
//!    [`LOW_ABOVE_NOISE_DB`] above the noise). A pause is a run of quiet
//!    frames lasting at least [`CutOptions::min_pause_secs`].
//! 3. Only pauses whose cut point lies between [`CutOptions::min_secs`] and
//!    [`CutOptions::max_secs`] count; a run crossing `max_secs` is clipped
//!    there. The cut point is the middle of the pause, but no more than
//!    [`CutOptions::margin_end_secs`] after its start, so that a long pause
//!    does not leave a long silence at the end.
//! 4. The longest pause wins, its length capped at [`PAUSE_ENOUGH_SECS`]:
//!    any pause that long is a clear break, and among those the latest wins
//!    because it keeps the most speech. Ties also go to the latest.
//! 5. Without a pause in the window the clip is cut at `max_secs`. Either way
//!    the end gets the same short linear fade as the trim.

use crate::clip::Clip;
use crate::trim::{
    FRAME_SECS, LOW_ABOVE_NOISE_DB, LOW_FLOOR_DB, MIN_SNR_DB, MIN_SPEECH_DB, NOISE_PERCENTILE,
    SPEECH_PERCENTILE, TrimOptions, frame_levels, percentile, secs_to_samples,
};

/// Position of the pause threshold between noise floor (0) and speech level
/// (1), in dB. A quarter is under every vowel and most consonants, while the
/// silence between two sentences, reverberation included, falls below it
/// within a few tens of ms.
pub const PAUSE_FRACTION: f32 = 0.25;

/// Pause length beyond which a longer pause is not preferred. Half a second
/// is a sentence or clause break; pauses between words rarely reach it.
pub const PAUSE_ENOUGH_SECS: f32 = 0.5;

/// Settings for [`Clip::cut_at_pause`]. `Default` gives the values the app
/// uses; see the associated constants for the reasoning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CutOptions {
    /// The cut never leaves less than this (when the input is longer).
    pub min_secs: f32,
    /// The result is never longer than this. Not finite or not positive:
    /// the clip is returned unchanged.
    pub max_secs: f32,
    /// Shortest quiet run that counts as a pause.
    pub min_pause_secs: f32,
    /// Most silence kept after the speech that precedes the pause.
    pub margin_end_secs: f32,
    /// Linear fade-out at the cut.
    pub fade_secs: f32,
}

impl CutOptions {
    /// 6 s: well inside the 3 to 10 s upstream recommends, so the window
    /// is 4 s wide, which in read speech always holds a sentence break or
    /// at least a breath.
    pub const DEFAULT_MIN_SECS: f32 = 6.0;
    /// 10 s: the top of the upstream recommendation. Generation time grows
    /// with the reference length (about 0.32 s per second of reference).
    pub const DEFAULT_MAX_SECS: f32 = 10.0;
    /// 200 ms: longer than the closure of a stop consonant inside a word
    /// (up to 150 ms) and than most gaps between words.
    pub const DEFAULT_MIN_PAUSE_SECS: f32 = 0.2;
}

impl Default for CutOptions {
    fn default() -> Self {
        CutOptions {
            min_secs: Self::DEFAULT_MIN_SECS,
            max_secs: Self::DEFAULT_MAX_SECS,
            min_pause_secs: Self::DEFAULT_MIN_PAUSE_SECS,
            margin_end_secs: TrimOptions::DEFAULT_MARGIN_END_SECS,
            fade_secs: TrimOptions::DEFAULT_FADE_SECS,
        }
    }
}

/// Result of [`Clip::cut_at_pause`].
/// `clip` length plus `cut_secs` equals the input length.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortened {
    pub clip: Clip,
    /// Removed from the end; 0 when the clip was not too long.
    pub cut_secs: f32,
    /// True when the cut was made in a pause, false when the clip was cut
    /// at `max_secs` or not cut at all.
    pub pause_found: bool,
}

impl Clip {
    /// Shortens the clip to at most `max_secs`, cutting in the best pause
    /// between `min_secs` and `max_secs`, or at `max_secs` if there is none.
    /// A clip no longer than `max_secs` comes back unchanged. A clip longer
    /// than `max_secs` keeps at least `min_secs` (capped at `max_secs`).
    #[must_use]
    pub fn cut_at_pause(&self, opts: &CutOptions) -> Shortened {
        let rate = self.sample_rate;
        let n = self.samples.len();
        let max = if opts.max_secs.is_finite() {
            secs_to_samples(opts.max_secs, rate)
        } else {
            0
        };
        if rate == 0 || max == 0 || n <= max {
            return Shortened {
                clip: self.clone(),
                cut_secs: 0.0,
                pause_found: false,
            };
        }
        let min = secs_to_samples(opts.min_secs, rate).min(max);
        let pause = pause_cut(&self.samples, rate, min, max, opts);
        let end = pause.unwrap_or(max);
        let mut samples = self.samples[..end].to_vec();
        let fade = secs_to_samples(opts.fade_secs, rate).min(samples.len() / 2);
        let len = samples.len();
        for i in 0..fade {
            samples[len - 1 - i] *= i as f32 / fade as f32;
        }
        Shortened {
            clip: Clip::new(samples, rate),
            cut_secs: (n - end) as f32 / rate as f32,
            pause_found: pause.is_some(),
        }
    }
}

/// End of the kept part (a sample index in `min..=max`) in the best pause,
/// or `None` when there is no speech to measure or no pause in the window.
fn pause_cut(
    samples: &[f32],
    rate: u32,
    min: usize,
    max: usize,
    opts: &CutOptions,
) -> Option<usize> {
    let frame = secs_to_samples(FRAME_SECS, rate).max(1);
    let db = frame_levels(samples, rate, frame);
    if db.is_empty() {
        return None;
    }
    let mut sorted = db.clone();
    let noise = percentile(&mut sorted, NOISE_PERCENTILE);
    let speech = percentile(&mut sorted, SPEECH_PERCENTILE);
    if speech < MIN_SPEECH_DB || speech - noise < MIN_SNR_DB {
        return None;
    }
    let quiet = (noise + PAUSE_FRACTION * (speech - noise))
        .max(noise + LOW_ABOVE_NOISE_DB)
        .max(LOW_FLOOR_DB);

    let min_pause = secs_to_samples(opts.min_pause_secs, rate).max(frame);
    let enough = secs_to_samples(PAUSE_ENOUGH_SECS, rate);
    let margin = secs_to_samples(opts.margin_end_secs, rate);
    // Frames that end at or before `max`: a run is clipped there.
    let frames = (max / frame).min(db.len());
    // (score, cut point) of the best pause so far.
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < frames {
        if db[i] > quiet {
            i += 1;
            continue;
        }
        let first = i;
        while i < frames && db[i] <= quiet {
            i += 1;
        }
        let (start, end) = (first * frame, i * frame);
        let len = end - start;
        if len < min_pause || end <= min {
            continue;
        }
        // A pause that starts before `min` and ends after it is cut at
        // `min`: still in the silence.
        let cut = (start + (len / 2).min(margin)).max(min);
        let score = len.min(enough);
        if best.is_none_or(|(b, _)| score >= b) {
            best = Some((score, cut));
        }
    }
    best.map(|(_, cut)| cut)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal::{Noise, add_speech, db_to_amp, take};

    const DEF: CutOptions = CutOptions {
        min_secs: CutOptions::DEFAULT_MIN_SECS,
        max_secs: CutOptions::DEFAULT_MAX_SECS,
        min_pause_secs: CutOptions::DEFAULT_MIN_PAUSE_SECS,
        margin_end_secs: TrimOptions::DEFAULT_MARGIN_END_SECS,
        fade_secs: TrimOptions::DEFAULT_FADE_SECS,
    };

    /// A take of `secs` with speech everywhere except in the given pauses.
    fn speech_with_pauses(rate: u32, secs: f32, pauses: &[(f32, f32)]) -> Clip {
        let mut s = take(rate, secs);
        let mut from = 0.0;
        for &(a, b) in pauses {
            add_speech(&mut s, rate, from, a, 0.3);
            from = b;
        }
        add_speech(&mut s, rate, from, secs, 0.3);
        Clip::new(s, rate)
    }

    fn check_bookkeeping(input: &Clip, out: &Shortened) {
        let total = out.clip.samples.len() as f32 + out.cut_secs * input.sample_rate as f32;
        assert!(
            (total - input.samples.len() as f32).abs() < 1.0,
            "{total} vs {}",
            input.samples.len()
        );
        assert_eq!(
            &out.clip.samples[..out.clip.samples.len() - 1_000],
            &input.samples[..out.clip.samples.len() - 1_000],
            "the kept part is the start of the input"
        );
    }

    #[test]
    fn default_matches_constants() {
        assert_eq!(CutOptions::default(), DEF);
    }

    #[test]
    fn cut_lands_in_the_longest_pause_at_any_rate() {
        for rate in [16_000, 22_050, 44_100, 48_000] {
            // Speech ends at 7.95 (last syllable 7.75..7.95) before a 0.65 s
            // pause; a 0.3 s pause at 9.3 and a long one before the window
            // must not win.
            let clip = speech_with_pauses(rate, 15.0, &[(3.5, 4.5), (8.0, 8.6), (9.3, 9.6)]);
            let out = clip.cut_at_pause(&DEF);
            assert!(out.pause_found, "{rate}");
            let d = out.clip.duration_secs();
            assert!(
                (7.95..8.6).contains(&d),
                "{rate}: cut at {d:.3} s, outside the pause"
            );
            // Middle of the pause, capped at the margin after its start.
            assert!((d - 8.2).abs() < 0.05, "{rate}: cut at {d:.3} s");
            check_bookkeeping(&clip, &out);
        }
    }

    #[test]
    fn among_clear_breaks_the_latest_wins() {
        let rate = 48_000;
        let clip = speech_with_pauses(rate, 14.0, &[(6.5, 7.3), (9.0, 9.6)]);
        let out = clip.cut_at_pause(&DEF);
        assert!(out.pause_found);
        let d = out.clip.duration_secs();
        assert!((8.95..9.6).contains(&d), "cut at {d:.3} s");
    }

    #[test]
    fn pause_crossing_max_is_used_up_to_max() {
        let rate = 48_000;
        // Last syllable 9.25..9.45, then silence until 11.
        let clip = speech_with_pauses(rate, 14.0, &[(9.5, 11.0)]);
        let out = clip.cut_at_pause(&DEF);
        assert!(out.pause_found);
        let d = out.clip.duration_secs();
        assert!(d > 9.45 && d <= 10.0, "cut at {d:.3} s");
    }

    #[test]
    fn no_pause_cuts_hard_at_max() {
        let rate = 48_000;
        let clip = speech_with_pauses(rate, 14.0, &[]);
        let out = clip.cut_at_pause(&DEF);
        assert!(!out.pause_found);
        assert_eq!(out.clip.samples.len(), 10 * rate as usize);
        assert!((out.cut_secs - 4.0).abs() < 1e-4);
        check_bookkeeping(&clip, &out);
        // Pauses only outside the window: same.
        let clip = speech_with_pauses(rate, 14.0, &[(2.0, 3.0), (11.0, 12.0)]);
        let out = clip.cut_at_pause(&DEF);
        assert!(!out.pause_found);
        assert_eq!(out.clip.samples.len(), 10 * rate as usize);
    }

    #[test]
    fn noise_and_silence_cut_hard_at_max() {
        let rate = 16_000;
        let mut loud = vec![0.0; rate as usize * 12];
        Noise(5).fill(&mut loud, db_to_amp(-30.0));
        for s in [vec![0.0; rate as usize * 12], take(rate, 12.0), loud] {
            let out = Clip::new(s, rate).cut_at_pause(&DEF);
            assert!(!out.pause_found);
            assert_eq!(out.clip.samples.len(), 10 * rate as usize);
        }
    }

    #[test]
    fn short_clips_are_untouched() {
        let rate = 48_000;
        for secs in [0.0, 3.0, 9.5] {
            let clip = speech_with_pauses(rate, secs, &[]);
            let out = clip.cut_at_pause(&DEF);
            assert_eq!(out.clip, clip);
            assert_eq!(out.cut_secs, 0.0);
            assert!(!out.pause_found);
        }
        // Exactly max_secs.
        let clip = Clip::new(vec![0.1; rate as usize * 10], rate);
        assert_eq!(clip.cut_at_pause(&DEF).clip, clip);
    }

    #[test]
    fn length_stays_between_min_and_max() {
        let rate = 16_000;
        let layouts: &[&[(f32, f32)]] = &[
            &[],
            &[(1.0, 2.0)],
            &[(5.5, 6.6)],
            &[(5.7, 5.95)],
            &[(5.9, 6.3), (9.95, 10.4)],
            &[(6.0, 6.25)],
            &[(4.0, 7.0)],
            &[(9.9, 12.0)],
            &[(3.0, 3.6), (6.1, 6.4), (7.0, 7.5), (8.2, 8.9), (9.4, 9.7)],
        ];
        for pauses in layouts {
            for secs in [10.01, 10.5, 12.0, 20.0, 30.0] {
                let clip = speech_with_pauses(rate, secs, pauses);
                let out = clip.cut_at_pause(&DEF);
                let d = out.clip.duration_secs();
                assert!(
                    (DEF.min_secs..=DEF.max_secs).contains(&d),
                    "{pauses:?} in {secs} s: kept {d:.3} s"
                );
                check_bookkeeping(&clip, &out);
            }
        }
    }

    #[test]
    fn cut_is_faded() {
        let rate = 48_000;
        let mut s = vec![0.0; rate as usize * 12];
        Noise(1).fill(&mut s, 0.05);
        add_speech(&mut s, rate, 0.0, 12.0, 0.9);
        let out = Clip::new(s, rate).cut_at_pause(&DEF);
        let last = out.clip.samples.last().copied().unwrap_or(1.0);
        assert_eq!(last, 0.0);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let s = speech_with_pauses(8_000, 12.0, &[(7.0, 7.5)]).samples;
        // Zero rate, invalid max: unchanged.
        for (clip, opts) in [
            (Clip::new(s.clone(), 0), DEF),
            (
                Clip::new(s.clone(), 8_000),
                CutOptions {
                    max_secs: f32::NAN,
                    ..DEF
                },
            ),
            (
                Clip::new(s.clone(), 8_000),
                CutOptions {
                    max_secs: -1.0,
                    ..DEF
                },
            ),
        ] {
            assert_eq!(clip.cut_at_pause(&opts).clip, clip);
        }
        // min above max is capped at max; odd values elsewhere.
        let odd = CutOptions {
            min_secs: 50.0,
            max_secs: 4.0,
            min_pause_secs: f32::NAN,
            margin_end_secs: -1.0,
            fade_secs: 100.0,
        };
        let mut s = s;
        s[100] = f32::NAN;
        let out = Clip::new(s, 8_000).cut_at_pause(&odd);
        assert_eq!(out.clip.samples.len(), 4 * 8_000);
    }
}
