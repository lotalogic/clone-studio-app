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

//! ZONOS3-Mini's prompt conditions, measured on a voice's reference.
//!
//! The checkpoint's prompt carries three condition rows before the text
//! (`/v2/capabilities` `condition_tokens`): `loudness` (LUFS), `fmax` (Hz) and
//! `speaking_rate` (UTF-8 bytes per second), each a bucket the request names
//! by value (`condition_values`, bucketed with `bisect_right` over the
//! checkpoint's edges) or leaves unknown. Left unknown, the model chose a pace
//! of its own, clearly slower than most speakers (see AGENTS.md, "ZONOS3-Mini
//! conditions"). This module measures what the rows describe on the
//! reference, once, at clone time; [`ReferenceConditions`] is stored in the
//! voice's `voice.json` and [`ReferenceConditions::condition_values`] is sent
//! with every generation for that voice.
//!
//! Pure functions over mono samples at any rate, no model and no I/O:
//! - [`integrated_loudness`]: ITU-R BS.1770-4 (K-weighting, 400 ms blocks,
//!   absolute and relative gates), implemented here.
//! - [`bandwidth_hz`]: where the reference's long-term spectrum stops, so a
//!   telephone-band or low-bitrate excerpt is told apart from a full-band one.
//! - [`speech_span`] and [`speaking_rate`]: transcript bytes over the speech.

use realfft::RealFftPlanner;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The checkpoint's speaking-rate edges (`lm/zonos3_mini`, read from
/// `/v2/capabilities` on 2026-11-21): 29 edges, 30 buckets, id 30 unknown.
/// Values beyond the first and last edge fall in the end buckets, so any
/// finite value is valid; the server needs no clamping, the model does.
/// (fmax: 9 edges from 8437.5 to 19945.3 Hz, multiples of 48000 / 2048 Hz;
/// loudness: 9 edges from -29.778 to -15.967 LUFS.)
pub const RATE_EDGES: [f64; 29] = [
    6.546, 8.182, 9.273, 10.31, 11.054, 11.667, 12.193, 12.656, 13.083, 13.476, 13.846, 14.196,
    14.53, 14.887, 15.193, 15.517, 15.865, 16.208, 16.579, 16.972, 17.411, 17.898, 18.434, 19.069,
    19.818, 20.816, 22.286, 24.722, 29.25,
];

/// Speaking rates sent are kept in this range (UTF-8 bytes per second of
/// speech). In the 2026-11-21 trial (speaker guidance 2, two voices, three
/// sentences, two seeds), 14 to 20 kept the word error rate of the default
/// request (2 to 6 %); asking a fast voice for 8 or 11 gave 28 to 36 % (runs
/// on, cut words), and 24 to 28 rose to 9 to 14 % with sentences running on.
///
/// The ceiling was 22 until the "end of the sentence is cut" report of the
/// same evening: a voice measured at 20.9 B/s (asked as is) ended its
/// sentences while still speaking. ZONOS overshoots the asked rate on the
/// short sentences the assistant says (asked 20.9, it spoke 25 B/s; 17.6,
/// 20.7), and its stop token then comes before the last syllable. On 30
/// assistant-style French sentences × 2 seeds with that voice, the clips
/// still at speech level in their last 50 ms went 30 to 40 of 60 at 20.9,
/// 27 at 20.3, 23 at 19.4, 18 at 18.7 and 18.1, 11 at 17.6 and 17.0; the
/// last word missing (Whisper) 5 to 10 of 60 at 20.9, 1 to 4 at 17 to 17.6,
/// those left almost all on three-word sentences. Hence 17.5, in the bucket
/// of 17.6 (edges 17.411 to 17.898): a faster voice speaks a little slower
/// than its reference, and ends its sentences.
pub const RATE_SEND_MIN: f64 = 12.5;
pub const RATE_SEND_MAX: f64 = 17.5;

/// A text of fewer spoken bytes than this ([`spoken_bytes`]: "C'est noté.",
/// "Voilà, c'est fait.", "Je ferme la fenêtre.") is sent at most
/// [`RATE_SEND_MAX_SHORT`]. ZONOS overshoots the asked rate most on them,
/// and ends them a syllable early: with the 20.9 B/s voice, on 15 such
/// answers × 2 seeds, a word was missing or wrong in 17 of 30 asked 20.9,
/// 9 asked 17.5, 2 asked 15.5 or 14, 1 asked 12.5 (a run-on); the
/// 30 longer sentences (24 to 66 bytes) lost no more at 17.5 than below.
pub const SHORT_TEXT_BYTES: usize = 24;
pub const RATE_SEND_MAX_SHORT: f64 = 15.5;

/// A measured rate outside this range is not trusted (a transcript that
/// missed or invented words, a reference that is mostly music): the voice
/// then keeps the rate unknown, as before measurements existed.
pub const RATE_TRUST_MIN: f64 = 7.0;
pub const RATE_TRUST_MAX: f64 = 30.0;
/// Least speech, and words, for a rate to be trusted. In Chinese and
/// Japanese, written without spaces, each Han or kana character counts as
/// a word ([`rate_words`]).
pub const RATE_MIN_SPEECH_SECS: f64 = 3.0;
pub const RATE_MIN_WORDS: usize = 6;

/// What a pause counts for at most in the speech duration. A video excerpt
/// can hold a long gap between two phrases; the model was trained on rates
/// of whole clips, pauses included, but not on clips that are half silence.
pub const MAX_PAUSE_SECS: f64 = 1.0;

/// Bytes a digit counts for: transcripts write numbers as digits, which the
/// server reads out as words ("70" is "soixante-dix"). An approximation, close
/// enough for a rate that is bucketed.
const BYTES_PER_DIGIT: usize = 6;

/// A voice's measured conditions, as stored in `voice.json` (`conditions`).
/// Each one is `None` when it could not be measured or was not trusted; the
/// row is then sent as unknown.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceConditions {
    /// UTF-8 bytes of the transcript per second of speech (see
    /// [`speech_span`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaking_rate: Option<f64>,
    /// Effective bandwidth of the reference, in Hz ([`bandwidth_hz`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fmax_hz: Option<f64>,
    /// Integrated loudness of the reference, in LUFS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loudness_lufs: Option<f64>,
}

impl ReferenceConditions {
    /// `condition_values` for `/v2/generate` of `text`: only the speaking
    /// rate, clamped to [`RATE_SEND_MIN`, `RATE_SEND_MAX`] (at most
    /// [`RATE_SEND_MAX_SHORT`] for a text under [`SHORT_TEXT_BYTES`]). `None`
    /// when there is nothing to send (the request then is the one voices
    /// without measurements get).
    ///
    /// The bandwidth and loudness are measured and kept, but not sent: their
    /// effect was not established (one seed in an earlier trial), so their
    /// rows stay unknown, as before. Keeping them lets a later version send
    /// them without re-cloning.
    pub fn condition_values(&self, text: &str) -> Option<Value> {
        let rate = self.speaking_rate.filter(|r| r.is_finite())?;
        let max = if spoken_bytes(text) < SHORT_TEXT_BYTES {
            RATE_SEND_MAX_SHORT
        } else {
            RATE_SEND_MAX
        };
        let mut m = Map::new();
        m.insert(
            "speaking_rate".into(),
            json!(round3(rate.clamp(RATE_SEND_MIN, max))),
        );
        Some(Value::Object(m))
    }

    pub fn is_empty(&self) -> bool {
        self.speaking_rate.is_none() && self.fmax_hz.is_none() && self.loudness_lufs.is_none()
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

// ------------------------------------------------------------------ loudness

/// One biquad, direct form I, in f64.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self {
            b,
            a,
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// The two K-weighting stages of BS.1770 at any rate: the high shelf (head
/// model) and the RLB high-pass, from their analog prototypes through the
/// bilinear transform (the derivation libebur128 uses; at 48 kHz it gives
/// the coefficients printed in the recommendation).
fn k_weighting(rate: u32) -> [Biquad; 2] {
    let fs = f64::from(rate);
    let (f0, gain_db, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let vh = 10f64.powf(gain_db / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad::new(
        [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let highpass = Biquad::new(
        [1.0, -2.0, 1.0],
        [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
    );
    [shelf, highpass]
}

fn lufs(mean_square: f64) -> f64 {
    -0.691 + 10.0 * mean_square.log10()
}

/// Integrated loudness (ITU-R BS.1770-4) of a mono signal, in LUFS: K-weighted
/// mean square over 400 ms blocks overlapping by 75 %, blocks under -70 LUFS
/// dropped, then blocks more than 10 LU under the mean of the rest. `None`
/// when the signal is shorter than one block or every block is gated out
/// (silence).
pub fn integrated_loudness(samples: &[f32], rate: u32) -> Option<f64> {
    if rate == 0 {
        return None;
    }
    let block = (f64::from(rate) * 0.4).round() as usize;
    let step = (f64::from(rate) * 0.1).round() as usize;
    if block == 0 || step == 0 || samples.len() < block {
        return None;
    }
    let [mut shelf, mut hp] = k_weighting(rate);
    // Squared K-weighted samples, summed per 100 ms step.
    let steps = samples.len() / step;
    let mut step_sums = vec![0.0f64; steps];
    for (i, s) in samples.iter().take(steps * step).enumerate() {
        let y = hp.run(shelf.run(f64::from(*s)));
        step_sums[i / step] += y * y;
    }
    let per_block = block / step; // 4
    let blocks: Vec<f64> = (0..=steps.saturating_sub(per_block))
        .filter(|&j| j + per_block <= steps)
        .map(|j| step_sums[j..j + per_block].iter().sum::<f64>() / (per_block * step) as f64)
        .collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let above: Vec<f64> = blocks
        .iter()
        .copied()
        .filter(|&z| z > 0.0 && lufs(z) > -70.0)
        .collect();
    if above.is_empty() {
        return None;
    }
    let relative = lufs(mean(&above)) - 10.0;
    let gated: Vec<f64> = above.into_iter().filter(|&z| lufs(z) > relative).collect();
    if gated.is_empty() {
        return None;
    }
    Some(lufs(mean(&gated)))
}

// ------------------------------------------------------------------ bandwidth

/// Below the level of the 300 Hz to 3 kHz band by more than this, the
/// spectrum counts as empty. Speech recorded at full band keeps its top
/// octave within about 45 dB of that band; a codec's low-pass drops it by 60
/// to 80 dB.
const BANDWIDTH_DROP_DB: f64 = 50.0;
/// And at least this far above the spectrum's floor (a quiet take's
/// quantisation or hiss floor can sit within 50 dB of the speech).
const BANDWIDTH_FLOOR_MARGIN_DB: f64 = 10.0;

/// The effective bandwidth of a recording, in Hz: the highest frequency at
/// which the long-term spectrum of its speech frames (those within 40 dB of
/// the loudest) is still within [`BANDWIDTH_DROP_DB`] of the speech band and
/// [`BANDWIDTH_FLOOR_MARGIN_DB`] above the floor. Measures where a low-pass
/// (a codec, a telephone line, a low sample rate) cut the recording; it is at
/// most the Nyquist frequency. `None` with less than half a second of
/// signal.
pub fn bandwidth_hz(samples: &[f32], rate: u32) -> Option<f64> {
    if rate < 8000 {
        return None;
    }
    // ~46 ms: 2048 points at 44.1/48 kHz, as the checkpoint's own edges
    // suggest (multiples of 48000 / 2048 Hz).
    let n = ((f64::from(rate) * 0.046) as usize).next_power_of_two();
    let hop = n / 4;
    if samples.len() < n || (samples.len() as f64) < f64::from(rate) * 0.5 {
        return None;
    }
    let window: Vec<f32> = (0..n)
        .map(|i| {
            let x = std::f32::consts::TAU * i as f32 / n as f32;
            0.5 - 0.5 * x.cos()
        })
        .collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let bins = spectrum.len();
    let mut frames: Vec<(f64, Vec<f64>)> = Vec::new();
    let mut start = 0;
    while start + n <= samples.len() {
        for (i, v) in input.iter_mut().enumerate() {
            *v = samples[start + i] * window[i];
        }
        if fft.process(&mut input, &mut spectrum).is_err() {
            return None;
        }
        let power: Vec<f64> = spectrum.iter().map(|c| f64::from(c.norm_sqr())).collect();
        frames.push((power.iter().sum(), power));
        start += hop;
    }
    let loudest = frames.iter().map(|f| f.0).fold(0.0, f64::max);
    if loudest <= 0.0 {
        return None;
    }
    let mut mean = vec![0.0f64; bins];
    let mut kept = 0usize;
    for (energy, power) in &frames {
        if *energy >= loudest * 1e-4 {
            kept += 1;
            for (m, p) in mean.iter_mut().zip(power) {
                *m += p;
            }
        }
    }
    let bin_hz = f64::from(rate) / n as f64;
    // Smoothed over about 200 Hz, in dB.
    let half = ((100.0 / bin_hz).round() as usize).max(1);
    let db: Vec<f64> = (0..bins)
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(bins));
            let avg = mean[a..b].iter().sum::<f64>() / ((b - a) * kept) as f64;
            10.0 * (avg + 1e-30).log10()
        })
        .collect();
    let band = |lo: f64, hi: f64| {
        let v: Vec<f64> = (0..bins)
            .filter(|&i| (lo..=hi).contains(&(i as f64 * bin_hz)))
            .map(|i| db[i])
            .collect();
        v.iter().sum::<f64>() / v.len().max(1) as f64
    };
    let speech = band(300.0, 3000.0);
    let floor = db
        .iter()
        .skip((1000.0 / bin_hz) as usize)
        .copied()
        .fold(f64::INFINITY, f64::min);
    let threshold = (speech - BANDWIDTH_DROP_DB).max(floor + BANDWIDTH_FLOOR_MARGIN_DB);
    let top = (0..bins).rev().find(|&i| db[i] >= threshold)?;
    Some(((top as f64 + 0.5) * bin_hz).min(f64::from(rate) / 2.0))
}

// ------------------------------------------------------------------ speaking rate

/// Frames of [`speech_span`].
const FRAME_SECS: f64 = 0.02;
/// A frame is speech when within this of the loud frames (95th percentile).
const SPEECH_RANGE_DB: f64 = 35.0;

/// Where the speech of a recording is, on 20 ms frames: from the first to
/// the last frame within 35 dB of its loud frames (the 95th percentile of
/// frame levels), silence before and after excluded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeechSpan {
    pub start_secs: f64,
    pub end_secs: f64,
    /// `end - start`, minus what pauses last beyond [`MAX_PAUSE_SECS`].
    pub speech_secs: f64,
}

pub fn speech_span(samples: &[f32], rate: u32) -> Option<SpeechSpan> {
    let hop = (f64::from(rate) * FRAME_SECS).round() as usize;
    if hop == 0 {
        return None;
    }
    let db: Vec<f64> = samples
        .chunks_exact(hop)
        .map(|f| {
            let ms = f.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / hop as f64;
            10.0 * (ms + 1e-12).log10()
        })
        .collect();
    if db.is_empty() {
        return None;
    }
    let mut sorted = db.clone();
    sorted.sort_by(f64::total_cmp);
    let loud = sorted[((sorted.len() - 1) as f64 * 0.95).round() as usize];
    // Digital silence or a floor-level hiss is never speech.
    let threshold = (loud - SPEECH_RANGE_DB).max(-70.0);
    let on: Vec<bool> = db.iter().map(|d| *d > threshold).collect();
    let first = on.iter().position(|x| *x)?;
    let last = on.iter().rposition(|x| *x)?;
    let mut excess = 0.0;
    let mut run = 0usize;
    for v in &on[first..=last] {
        if *v {
            excess += (run as f64 * FRAME_SECS - MAX_PAUSE_SECS).max(0.0);
            run = 0;
        } else {
            run += 1;
        }
    }
    let (start, end) = (first as f64 * FRAME_SECS, (last + 1) as f64 * FRAME_SECS);
    Some(SpeechSpan {
        start_secs: start,
        end_secs: end,
        speech_secs: end - start - excess,
    })
}

/// The bytes the server would speak for `transcript`: UTF-8 bytes once
/// whitespace runs are one space, each digit counting [`BYTES_PER_DIGIT`].
/// The rate's unit is UTF-8 bytes per second (`condition_tokens.units`), and
/// in the trial the achieved rate of raw-text bytes over the output's
/// duration followed the requested bucket.
pub fn spoken_bytes(transcript: &str) -> usize {
    transcript
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                BYTES_PER_DIGIT
            } else {
                c.len_utf8()
            }
        })
        .sum()
}

/// The speaking rate of a reference, in UTF-8 bytes per second of speech:
/// [`spoken_bytes`] of what was said over [`SpeechSpan::speech_secs`].
/// `None` (left unknown) when there is too little to go on (under
/// [`RATE_MIN_SPEECH_SECS`] or [`RATE_MIN_WORDS`]) or the result is outside
/// [`RATE_TRUST_MIN`, `RATE_TRUST_MAX`].
pub fn speaking_rate(transcript: &str, speech_secs: f64) -> Option<f64> {
    if !(speech_secs.is_finite() && speech_secs >= RATE_MIN_SPEECH_SECS) {
        return None;
    }
    if rate_words(transcript) < RATE_MIN_WORDS {
        return None;
    }
    let rate = spoken_bytes(transcript) as f64 / speech_secs;
    (RATE_TRUST_MIN..=RATE_TRUST_MAX)
        .contains(&rate)
        .then_some(round3(rate))
}

/// The words [`RATE_MIN_WORDS`] counts: whitespace-separated tokens with a
/// letter or digit, except that each Han, hiragana or katakana character
/// counts as one (Chinese and Japanese put no spaces between words, so a
/// whole sentence would otherwise be one or two "words" and the rate of
/// such a reference would always stay unknown). A character is about a
/// syllable, so the gate is somewhat looser there; the speech-duration gate
/// and the trusted range still apply.
pub fn rate_words(transcript: &str) -> usize {
    transcript
        .split_whitespace()
        .map(|w| {
            let unspaced = w.chars().filter(|&c| is_unspaced_script(c)).count();
            if unspaced > 0 {
                unspaced
            } else {
                usize::from(w.chars().any(char::is_alphanumeric))
            }
        })
        .sum()
}

/// Han (CJK ideographs and their extensions), hiragana, katakana.
fn is_unspaced_script(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF | 0xFF66..=0xFF9F | 0x20000..=0x3FFFF)
}

/// Everything measurable without the transcript: the bandwidth, the
/// loudness and the speech span (for [`speaking_rate`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalMeasures {
    pub fmax_hz: Option<f64>,
    pub loudness_lufs: Option<f64>,
    pub span: Option<SpeechSpan>,
}

pub fn measure_signal(samples: &[f32], rate: u32) -> SignalMeasures {
    SignalMeasures {
        fmax_hz: bandwidth_hz(samples, rate).map(|f| f.round()),
        loudness_lufs: integrated_loudness(samples, rate).map(|l| (l * 100.0).round() / 100.0),
        span: speech_span(samples, rate),
    }
}

impl SignalMeasures {
    /// The conditions, with the rate of `transcript` when there is one.
    pub fn with_transcript(&self, transcript: Option<&str>) -> ReferenceConditions {
        ReferenceConditions {
            speaking_rate: match (transcript, self.span) {
                (Some(t), Some(s)) => speaking_rate(t, s.speech_secs),
                _ => None,
            },
            fmax_hz: self.fmax_hz,
            loudness_lufs: self.loudness_lufs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, amp: f64, rate: u32, secs: f64) -> Vec<f32> {
        (0..(f64::from(rate) * secs) as usize)
            .map(|i| {
                (amp * (std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin()) as f32
            })
            .collect()
    }

    /// Deterministic noise in [-1, 1).
    fn noise(len: usize, seed: u64) -> Vec<f32> {
        let mut s = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (0..len)
            .map(|_| {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((s >> 40) as f64 / (1u64 << 23) as f64 - 1.0) as f32
            })
            .collect()
    }

    /// A sum of sines with random phases every 25 Hz from 100 Hz to
    /// `cutoff`, falling 6 dB per octave above 500 Hz like speech, scaled to
    /// a 0.5 peak.
    fn band_limited(cutoff: f64, rate: u32, secs: f64) -> Vec<f32> {
        let n = (f64::from(rate) * secs) as usize;
        let phases = noise(4000, 7);
        let mut out = vec![0.0f64; n];
        let mut f = 100.0;
        let mut k = 0;
        while f <= cutoff {
            let amp = if f < 500.0 { 1.0 } else { 500.0 / f };
            let ph = f64::from(phases[k % phases.len()]) * std::f64::consts::PI;
            let w = std::f64::consts::TAU * f / f64::from(rate);
            for (i, o) in out.iter_mut().enumerate() {
                *o += amp * (w * i as f64 + ph).sin();
            }
            f += 25.0;
            k += 1;
        }
        let peak = out.iter().fold(0.0f64, |m, x| m.max(x.abs()));
        out.iter().map(|x| (0.5 * x / peak) as f32).collect()
    }

    #[test]
    fn loudness_of_a_full_scale_sine_is_minus_3_lufs() {
        // BS.1770's calibration: a 0 dBFS 997 Hz sine in one channel reads
        // -3.01 LKFS, at any sample rate.
        for rate in [16_000, 44_100, 48_000] {
            let l = integrated_loudness(&sine(997.0, 1.0, rate, 3.0), rate).unwrap();
            assert!((l + 3.01).abs() < 0.05, "{rate}: {l}");
            let l = integrated_loudness(&sine(997.0, 0.1, rate, 3.0), rate).unwrap();
            assert!((l + 23.01).abs() < 0.05, "{rate}: {l}");
        }
        // K-weighting: the shelf adds 3 to 4 dB at high frequencies, the
        // high-pass cuts below 40 Hz.
        let hi = integrated_loudness(&sine(8000.0, 0.1, 48_000, 2.0), 48_000).unwrap() + 23.01;
        assert!((3.0..4.1).contains(&hi), "{hi}");
        let lo = integrated_loudness(&sine(30.0, 0.1, 48_000, 2.0), 48_000).unwrap();
        assert!(lo < -23.01 - 1.0, "{lo}");
    }

    #[test]
    fn loudness_gates_silence_and_quiet_passages() {
        let rate = 48_000;
        let mut s = sine(997.0, 0.1, rate, 2.0);
        s.extend(vec![0.0; rate as usize * 4]);
        // Silence is under the absolute gate: still the tone's loudness, but
        // for the blocks straddling its end (ungated it would be -27.8).
        let l = integrated_loudness(&s, rate).unwrap();
        assert!((l + 23.01).abs() < 0.5, "{l}");
        // A passage 30 dB quieter is under the relative gate (only the
        // blocks straddling the step pull the result down a little); without
        // the gate this would read -26 LUFS.
        let mut q = sine(997.0, 0.1, rate, 2.0);
        q.extend(sine(997.0, 0.1 * 10f64.powf(-1.5), rate, 2.0));
        let l = integrated_loudness(&q, rate).unwrap();
        assert!((l + 23.01).abs() < 0.5, "{l}");
        assert_eq!(integrated_loudness(&vec![0.0; 48_000], rate), None);
        assert_eq!(
            integrated_loudness(&sine(997.0, 0.5, rate, 0.3), rate),
            None
        );
        assert_eq!(integrated_loudness(&[], 0), None);
    }

    #[test]
    fn bandwidth_finds_the_low_pass() {
        for (cutoff, rate) in [
            (3400.0, 44_100),
            (8000.0, 44_100),
            (11_000.0, 44_100),
            (16_000.0, 44_100),
            (15_000.0, 48_000),
            (5000.0, 22_050),
        ] {
            let f = bandwidth_hz(&band_limited(cutoff, rate, 2.0), rate).unwrap();
            assert!((f - cutoff).abs() < 300.0, "{cutoff} at {rate}: {f}");
        }
        // Full band: up to Nyquist.
        let f = bandwidth_hz(&band_limited(21_900.0, 44_100, 2.0), 44_100).unwrap();
        assert!(f > 21_000.0, "{f}");
        // A 16 kHz recording cannot carry more than 8 kHz.
        let f = bandwidth_hz(&band_limited(7800.0, 16_000, 2.0), 16_000).unwrap();
        assert!((7500.0..=8000.0).contains(&f), "{f}");
        // A quiet take: the same band, 40 dB down, over a hiss floor 50 dB
        // under the speech band.
        let quiet: Vec<f32> = band_limited(11_000.0, 44_100, 2.0)
            .iter()
            .zip(noise(88_200, 3))
            .map(|(s, n)| s * 0.01 + n * 1e-5)
            .collect();
        let f = bandwidth_hz(&quiet, 44_100).unwrap();
        assert!((f - 11_000.0).abs() < 400.0, "{f}");
        assert_eq!(bandwidth_hz(&vec![0.0; 44_100], 44_100), None);
        assert_eq!(bandwidth_hz(&sine(440.0, 0.5, 44_100, 0.2), 44_100), None);
    }

    #[test]
    fn speech_span_skips_silence_and_caps_pauses() {
        let rate = 16_000;
        let r = rate as usize;
        let mut s = vec![0.0f32; r / 2]; // 0.5 s of silence
        s.extend(sine(200.0, 0.3, rate, 2.0));
        s.extend(vec![0.0; r * 3]); // a 3 s gap
        s.extend(sine(200.0, 0.3, rate, 2.0));
        s.extend(vec![0.0; r]);
        let span = speech_span(&s, rate).unwrap();
        assert!((span.start_secs - 0.5).abs() < 0.03, "{span:?}");
        assert!((span.end_secs - 7.5).abs() < 0.03, "{span:?}");
        // 4 s of speech and the gap counted as 1 s.
        assert!((span.speech_secs - 5.0).abs() < 0.05, "{span:?}");
        // A short pause counts whole.
        let mut t = sine(200.0, 0.3, rate, 1.0);
        t.extend(vec![0.0; r / 2]);
        t.extend(sine(200.0, 0.3, rate, 1.0));
        assert!((speech_span(&t, rate).unwrap().speech_secs - 2.5).abs() < 0.05);
        assert_eq!(speech_span(&vec![0.0; r], rate), None);
        assert_eq!(speech_span(&[], rate), None);
    }

    #[test]
    fn rate_is_transcript_bytes_over_speech() {
        let text = "Hier soir, nous avons longuement discuté du voyage.";
        assert_eq!(spoken_bytes(text), 52); // "é" is two bytes
        assert_eq!(spoken_bytes("  a   b\n c "), 5);
        assert_eq!(spoken_bytes("vers 70 ans"), 5 + 12 + 4);
        let r = speaking_rate(text, 3.25).unwrap();
        assert!((r - 16.0).abs() < 1e-9, "{r}");
        // Too short, too few words, implausible: unknown.
        assert_eq!(speaking_rate(text, 2.9), None);
        assert_eq!(speaking_rate("Bonjour à tous, merci.", 4.0), None);
        assert_eq!(speaking_rate(text, 1.5 * 52.0), None); // 0.67 B/s
        assert_eq!(speaking_rate(&text.repeat(4), 3.0), None); // 69 B/s
        assert_eq!(speaking_rate(text, f64::NAN), None);
    }

    #[test]
    fn unspaced_scripts_count_characters_as_words() {
        // Spaced scripts: one per token with a letter or digit.
        assert_eq!(rate_words("Hier soir, nous avons — 12"), 5);
        assert_eq!(rate_words("안녕하세요 무엇을 도와드릴까요"), 3);
        // Chinese and Japanese: one per Han or kana character, punctuation
        // not counted.
        assert_eq!(rate_words("你好！有什么可以帮您？"), 9);
        assert_eq!(rate_words("こんにちは。カタカナ"), 9);
        // A Chinese sentence now has a rate (it had none: one "word").
        let zh = "今天天气很好，我们去公园散步吧。";
        assert_eq!(zh.split_whitespace().count(), 1);
        let r = speaking_rate(zh, 3.5).unwrap();
        assert!((r - spoken_bytes(zh) as f64 / 3.5).abs() < 1e-3, "{r}");
        // Too few characters stays unknown.
        assert_eq!(speaking_rate("你好吗", 3.0), None);
    }

    #[test]
    fn measures_combine_with_the_transcript() {
        let rate = 44_100;
        let mut s = vec![0.0f32; rate as usize / 4];
        s.extend(band_limited(11_000.0, rate, 4.0));
        s.extend(vec![0.0; rate as usize / 4]);
        let m = measure_signal(&s, rate);
        let span = m.span.unwrap();
        assert!((span.speech_secs - 4.0).abs() < 0.05, "{span:?}");
        assert!((m.fmax_hz.unwrap() - 11_000.0).abs() < 300.0);
        assert!(m.loudness_lufs.unwrap() < -5.0);
        let words = "un deux trois quatre cinq six sept huit neuf dix onze douze treize";
        let c = m.with_transcript(Some(words));
        let expected = spoken_bytes(words) as f64 / span.speech_secs;
        assert!((c.speaking_rate.unwrap() - expected).abs() < 0.01);
        assert_eq!(m.with_transcript(None).speaking_rate, None);
        assert_eq!(m.with_transcript(None).fmax_hz, m.fmax_hz);
    }

    #[test]
    fn values_sent_are_clamped_and_rate_only() {
        let c = ReferenceConditions {
            speaking_rate: Some(17.4),
            fmax_hz: Some(15_900.0),
            loudness_lufs: Some(-31.0),
        };
        let long = "Le modèle est installé, vous pouvez l'utiliser.";
        assert_eq!(
            c.condition_values(long),
            Some(json!({"speaking_rate": 17.4}))
        );
        let c = ReferenceConditions {
            speaking_rate: Some(16.4),
            ..c
        };
        assert_eq!(
            c.condition_values(long),
            Some(json!({"speaking_rate": 16.4}))
        );
        // A short answer is asked slower: ZONOS ends it early otherwise.
        assert_eq!(
            c.condition_values("C'est noté."),
            Some(json!({"speaking_rate": RATE_SEND_MAX_SHORT}))
        );
        assert_eq!(spoken_bytes("Je ferme la fenêtre."), 21);
        assert_eq!(
            c.condition_values("Je ferme la fenêtre."),
            Some(json!({"speaking_rate": RATE_SEND_MAX_SHORT}))
        );
        let fast = ReferenceConditions {
            speaking_rate: Some(28.0),
            ..c
        };
        assert_eq!(
            fast.condition_values(long),
            Some(json!({"speaking_rate": RATE_SEND_MAX}))
        );
        let slow = ReferenceConditions {
            speaking_rate: Some(8.0),
            ..c
        };
        assert_eq!(
            slow.condition_values("Oui."),
            Some(json!({"speaking_rate": RATE_SEND_MIN}))
        );
        let none = ReferenceConditions {
            speaking_rate: None,
            ..c
        };
        assert_eq!(none.condition_values(long), None);
        assert!(ReferenceConditions::default().is_empty());
        assert!(!none.is_empty());
    }

    #[test]
    fn edges_are_sorted_and_bracket_the_send_range() {
        assert!(RATE_EDGES.windows(2).all(|w| w[0] < w[1]));
        const { assert!(RATE_EDGES[0] < RATE_SEND_MIN && RATE_SEND_MAX < RATE_EDGES[28]) };
        const { assert!(RATE_TRUST_MIN < RATE_SEND_MIN && RATE_SEND_MAX < RATE_TRUST_MAX) };
        const { assert!(RATE_SEND_MIN < RATE_SEND_MAX_SHORT && RATE_SEND_MAX_SHORT < RATE_SEND_MAX) };
    }

    #[test]
    fn stored_form_is_camel_case_and_sparse() {
        let c = ReferenceConditions {
            speaking_rate: Some(16.5),
            fmax_hz: None,
            loudness_lufs: Some(-24.2),
        };
        let v = serde_json::to_value(c).unwrap();
        assert_eq!(v, json!({"speakingRate": 16.5, "loudnessLufs": -24.2}));
        let back: ReferenceConditions = serde_json::from_value(v).unwrap();
        assert_eq!(back, c);
        let empty: ReferenceConditions = serde_json::from_str("{}").unwrap();
        assert!(empty.is_empty());
    }
}
