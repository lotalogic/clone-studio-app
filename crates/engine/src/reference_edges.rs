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

//! The edges of a reference for a model that **continues from it**
//! (OmniVoice, Qwen3-TTS Base: the reference's audio and transcript are
//! the start of what the model "says", and the new text follows). A
//! reference that stops mid-word or mid-breath makes the generated audio
//! begin with the end of that sound: the "bruits parasites en début de
//! phrase" the user heard on 2026-11-26, with references cut at exactly
//! 10.0 s of a WhatsApp note whose transcripts end on a dangling word
//! ("…d'ouvrir un onlifan avec un."). Measured with
//! `examples/reference_end.rs` (AGENTS.md, "Reference edges").
//!
//! [`prepare_for_continuation`]: the reference ends at its last real pause
//! (searched in its last [`SEARCH_SECS`], never leaving less than
//! [`MIN_KEPT_SECS`]), its edges fade over [`FADE_SECS`], and
//! [`TAIL_SILENCE_SECS`] of silence follow. Pure: samples in, samples out.

/// Analysis frames.
pub const FRAME_SECS: f64 = 0.02;
/// A frame this far under the loud frames (their 95th percentile) is quiet.
pub const QUIET_DB: f32 = -35.0;
/// A pause: this many seconds of quiet frames in a row.
pub const MIN_PAUSE_SECS: f64 = 0.12;
/// The end already is a pause when its last this-many seconds are quiet.
pub const END_QUIET_SECS: f64 = 0.15;
/// How far back from the end a pause is looked for.
pub const SEARCH_SECS: f64 = 3.0;
/// Never cut a reference shorter than this.
pub const MIN_KEPT_SECS: f64 = 3.0;
pub const FADE_SECS: f64 = 0.01;
pub const TAIL_SILENCE_SECS: f64 = 0.25;

fn frame_len(rate: u32) -> usize {
    ((f64::from(rate) * FRAME_SECS) as usize).max(1)
}

/// Each frame's level in dB relative to the loud frames (95th percentile
/// of the frames' RMS).
pub fn frame_db(samples: &[f32], rate: u32) -> Vec<f32> {
    let n = frame_len(rate);
    let rms: Vec<f32> = samples
        .chunks(n)
        .map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let mut sorted: Vec<f32> = rms.clone();
    sorted.sort_by(f32::total_cmp);
    let loud = sorted
        .get(((sorted.len() as f32) * 0.95) as usize)
        .or(sorted.last())
        .copied()
        .unwrap_or(0.0)
        .max(1e-9);
    rms.iter()
        .map(|r| 20.0 * (r.max(1e-9) / loud).log10())
        .collect()
}

/// How a reference ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndPause {
    /// Its last [`END_QUIET_SECS`] are quiet: it ends in a pause already.
    pub ends_quiet: bool,
    /// Otherwise, the sample to cut at: the middle of the last pause in
    /// the last [`SEARCH_SECS`] (`None`: none there).
    pub cut_at: Option<usize>,
}

/// Continuous speech (a voice note) often has no real pause near the end:
/// then the latest gap between words, this far under the loud frames for
/// [`MIN_GAP_SECS`] (measured on the user's note: 80 ms at -20 to -28 dB at
/// 9.85 s, where the 10.0 s cut fell at -15.7 dB, mid-sound).
pub const GAP_DB: f32 = -20.0;
pub const MIN_GAP_SECS: f64 = 0.06;

pub fn end_pause(samples: &[f32], rate: u32) -> EndPause {
    let p = end_pause_at(samples, rate, QUIET_DB, MIN_PAUSE_SECS);
    if p.ends_quiet || p.cut_at.is_some() {
        return p;
    }
    let g = end_pause_at(samples, rate, GAP_DB, MIN_GAP_SECS);
    EndPause {
        ends_quiet: false,
        cut_at: g.cut_at,
    }
}

fn end_pause_at(samples: &[f32], rate: u32, quiet_db: f32, min_secs: f64) -> EndPause {
    let n = frame_len(rate);
    let db = frame_db(samples, rate);
    let quiet = |d: &f32| *d < quiet_db;
    let end_frames = (END_QUIET_SECS / FRAME_SECS).round() as usize;
    if db.len() >= end_frames && db[db.len() - end_frames..].iter().all(quiet) {
        return EndPause {
            ends_quiet: true,
            cut_at: None,
        };
    }
    let pause = (min_secs / FRAME_SECS).round() as usize;
    let min_frame = (MIN_KEPT_SECS / FRAME_SECS) as usize;
    let from = db
        .len()
        .saturating_sub((SEARCH_SECS / FRAME_SECS) as usize)
        .max(min_frame);
    let mut run_end = None;
    let mut run = 0;
    let mut cut = None;
    for i in (from..db.len()).rev() {
        if quiet(&db[i]) {
            if run == 0 {
                run_end = Some(i);
            }
            run += 1;
            if run >= pause {
                // Keep extending to the run's start, then cut in its middle.
                continue;
            }
        } else {
            if run >= pause {
                let end = run_end.unwrap_or(i);
                cut = Some((i + 1 + end).div_ceil(2) * n);
                break;
            }
            run = 0;
        }
    }
    if cut.is_none() && run >= pause {
        let end = run_end.unwrap_or(from);
        cut = Some((from + end).div_ceil(2) * n);
    }
    EndPause {
        ends_quiet: false,
        cut_at: cut.map(|c| c.min(samples.len())),
    }
}

/// What [`prepare_for_continuation`] did.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub samples: Vec<f32>,
    /// Seconds of the end removed to end at a pause (0: none). The
    /// transcript must then be made again from `samples`.
    pub trimmed_secs: f64,
    /// It ended mid-sound and no pause was found to end at.
    pub ends_mid_sound: bool,
}

pub fn prepare_for_continuation(samples: &[f32], rate: u32) -> Prepared {
    let p = end_pause(samples, rate);
    let (mut out, trimmed, mid) = match (p.ends_quiet, p.cut_at) {
        (true, _) => (samples.to_vec(), 0.0, false),
        (false, Some(c)) => (
            samples[..c].to_vec(),
            (samples.len() - c) as f64 / f64::from(rate),
            false,
        ),
        (false, None) => (samples.to_vec(), 0.0, true),
    };
    let fade = ((FADE_SECS * f64::from(rate)) as usize).min(out.len() / 2);
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        out[i] *= g;
        let j = out.len() - 1 - i;
        out[j] *= g;
    }
    out.extend(std::iter::repeat_n(
        0.0,
        (TAIL_SILENCE_SECS * f64::from(rate)) as usize,
    ));
    Prepared {
        samples: out,
        trimmed_secs: trimmed,
        ends_mid_sound: mid,
    }
}

/// The first words of `confirmed` (the user's checked transcript, kept as
/// written), as many as `heard` (the trimmed audio's transcription) has;
/// `confirmed` whole when the speech-to-text heard as many or more.
pub fn keep_words(confirmed: &str, heard: &str) -> String {
    // Counted the same way on both sides: "j'ai" is one or two words
    // depending on the transcriber.
    let tokens = |w: &str| w.split(['\'', '’']).filter(|t| !t.is_empty()).count();
    let words: Vec<&str> = confirmed.split_whitespace().collect();
    let n: usize = heard.split_whitespace().map(tokens).sum();
    let total: usize = words.iter().map(|w| tokens(w)).sum();
    if n == 0 || n >= total {
        return confirmed.trim().to_string();
    }
    let mut seen = 0;
    let mut kept = Vec::new();
    for w in words {
        if seen >= n {
            break;
        }
        seen += tokens(w);
        kept.push(w);
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_users_words_are_kept_up_to_what_is_left() {
        let c = "moi j'ai toujours dit à Paul d'ouvrir un onlifan avec un.";
        assert_eq!(
            super::keep_words(c, "moi j ai toujours dit a paul d ouvrir un onlyfan avec"),
            "moi j'ai toujours dit à Paul d'ouvrir un onlifan avec"
        );
        assert_eq!(super::keep_words(c, ""), c);
        assert_eq!(super::keep_words("a b", "a b c"), "a b");
    }

    use super::*;

    const R: u32 = 16_000;

    /// Speech-like bursts (a 200 Hz tone, 0.5 of full scale) and pauses.
    fn clip(parts: &[(f64, bool)]) -> Vec<f32> {
        let mut out = Vec::new();
        for &(secs, voiced) in parts {
            let n = (secs * f64::from(R)) as usize;
            for i in 0..n {
                let t = (out.len() + i) as f32 / R as f32;
                out.push(if voiced {
                    0.5 * (2.0 * std::f32::consts::PI * 200.0 * t).sin()
                } else {
                    0.0005 * ((i * 7919 % 13) as f32 / 13.0 - 0.5)
                });
            }
        }
        out
    }

    #[test]
    fn a_reference_cut_mid_word_ends_at_its_last_pause() {
        // 8 s speech, 0.4 s pause, 1.6 s speech cut mid-sound.
        let s = clip(&[(8.0, true), (0.4, false), (1.6, true)]);
        let p = end_pause(&s, R);
        assert!(!p.ends_quiet);
        let cut = p.cut_at.unwrap() as f64 / f64::from(R);
        assert!((8.0..8.4).contains(&cut), "{cut}");
        let out = prepare_for_continuation(&s, R);
        assert!((out.trimmed_secs - (10.0 - cut)).abs() < 0.03);
        // Ends in silence, then the added tail.
        let tail = (TAIL_SILENCE_SECS * f64::from(R)) as usize;
        assert!(
            out.samples[out.samples.len() - tail..]
                .iter()
                .all(|x| *x == 0.0)
        );
        assert_eq!(out.samples[0], 0.0, "faded in");
    }

    #[test]
    fn a_reference_ending_in_a_pause_is_kept_whole() {
        let s = clip(&[(6.0, true), (0.5, false)]);
        let out = prepare_for_continuation(&s, R);
        assert_eq!(out.trimmed_secs, 0.0);
        assert!(!out.ends_mid_sound);
        assert_eq!(
            out.samples.len(),
            s.len() + (TAIL_SILENCE_SECS * f64::from(R)) as usize
        );
    }

    #[test]
    fn no_pause_near_the_end_keeps_it_and_says_so() {
        let s = clip(&[(2.0, true), (0.5, false), (6.0, true)]);
        let out = prepare_for_continuation(&s, R);
        assert_eq!(out.trimmed_secs, 0.0);
        assert!(out.ends_mid_sound);
        // Never shorter than the minimum: a pause before 3 s is not used.
        let s = clip(&[(1.0, true), (0.5, false), (2.6, true)]);
        assert!(end_pause(&s, R).cut_at.is_none());
    }
}
