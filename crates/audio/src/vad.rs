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

//! Voice activity detection for hands-free listening: finds utterances in a
//! live 16 kHz stream, frame by frame.
//!
//! Two parts, kept apart so each can be tested alone:
//!
//! - a [`SpeechScorer`] gives each 32 ms frame a speech probability. The app
//!   uses Silero VAD (a 0.9 MB neural model run by transcribe.cpp, in
//!   cs-engine, which this crate must not depend on); [`EnergyScorer`] is the
//!   signal-processing one, used by the tests on synthetic signals and as a
//!   second opinion in the offline comparison.
//! - [`VoiceDetector`] turns probabilities into utterances: hysteresis on the
//!   probability, a minimum amount of voiced audio before speech counts (a
//!   click, a cough or a door is shorter), a trailing silence that ends the
//!   utterance (pauses shorter than it, inside a sentence, do not cut), a
//!   pre-roll so the first syllable is kept, and a maximum length.
//!
//! Nothing here stores audio beyond the utterance in progress and the
//! pre-roll; [`VoiceDetector::reset`] drops both.

use std::collections::VecDeque;

/// Rate the detector works at (Silero's, and the speech-to-text models').
pub const VAD_SAMPLE_RATE: u32 = 16_000;

/// Samples per frame: 32 ms, Silero's frame.
pub const VAD_FRAME_SAMPLES: usize = 512;

const FRAME_SECS: f32 = VAD_FRAME_SAMPLES as f32 / VAD_SAMPLE_RATE as f32;

/// Gives one frame of [`VAD_FRAME_SAMPLES`] samples at [`VAD_SAMPLE_RATE`] a
/// speech probability in `[0, 1]`. Frames come in stream order.
pub trait SpeechScorer: Send {
    fn score(&mut self, frame: &[f32]) -> f32;
    /// The stream was interrupted: forget the context.
    fn reset(&mut self);
}

/// Settings for [`VoiceDetector`]. `Default` gives the app's values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VadOptions {
    /// A frame at or above this probability opens a possible utterance.
    pub start_threshold: f32,
    /// Inside an utterance, a frame at or above this counts as voiced
    /// (hysteresis: soft consonants and decaying vowels score lower than
    /// the vowel that opened the utterance).
    pub keep_threshold: f32,
    /// Frames at or above this count toward [`min_speech_secs`](Self::min_speech_secs).
    /// Equal to `keep_threshold` at rest; higher over the assistant's own
    /// voice on loudspeakers (residual echo scores in between).
    pub confirm_threshold: f32,
    /// Voiced audio needed before the utterance counts as speech. Below it,
    /// the candidate is discarded when the trailing silence elapses.
    pub min_speech_secs: f32,
    /// Silence that ends an utterance. Every pause shorter than this inside
    /// a sentence is kept (the hangover).
    pub trailing_silence_secs: f32,
    /// Audio kept before the first voiced frame.
    pub pre_roll_secs: f32,
    /// Audio kept after the last voiced frame (a final consonant, a breath).
    pub tail_secs: f32,
    /// An utterance this long is cut and delivered as it is.
    pub max_utterance_secs: f32,
}

impl VadOptions {
    pub const DEFAULT_TRAILING_SILENCE_SECS: f32 = 0.7;
}

impl Default for VadOptions {
    fn default() -> Self {
        Self {
            // Silero's own defaults (0.5, and 0.15 below it to stay in speech).
            start_threshold: 0.5,
            keep_threshold: 0.35,
            confirm_threshold: 0.35,
            // Silero's `min_speech_ms`; "Oui" or "Non" is 250 to 400 ms of voice.
            min_speech_secs: 0.25,
            trailing_silence_secs: Self::DEFAULT_TRAILING_SILENCE_SECS,
            // An initial plosive or fricative can sit just under the start
            // threshold for a frame or two; 300 ms covers it with margin.
            pre_roll_secs: 0.3,
            tail_secs: 0.2,
            // Same cap as a push-to-talk turn.
            max_utterance_secs: 120.0,
        }
    }
}

/// One utterance, at [`VAD_SAMPLE_RATE`].
#[derive(Debug, Clone, PartialEq)]
pub struct Utterance {
    /// Pre-roll, speech (with its inner pauses) and tail.
    pub samples: Vec<f32>,
    /// Stream position of `samples[0]`, in samples since the detector began
    /// (or was reset).
    pub start_sample: u64,
    /// Stream position just after the last voiced frame.
    pub speech_end_sample: u64,
    /// Voiced frames, in seconds: evidence that a person spoke.
    pub voiced_secs: f32,
    /// From the end of the speech to its detection: what waiting for the
    /// trailing silence cost (0 for a truncated utterance).
    pub end_wait_secs: f32,
    /// Cut at [`VadOptions::max_utterance_secs`] while speech went on.
    pub truncated: bool,
}

impl Utterance {
    pub fn duration_secs(&self) -> f32 {
        self.samples.len() as f32 / VAD_SAMPLE_RATE as f32
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum VadEvent {
    /// The voiced audio reached the minimum: someone is speaking.
    SpeechStarted,
    /// The speech ended (or hit the maximum length).
    Utterance(Utterance),
    /// Voice too short to be speech (a click, a cough): dropped.
    Discarded { voiced_secs: f32 },
}

#[derive(Debug)]
struct Active {
    confirmed: bool,
    buf: Vec<f32>,
    start: u64,
    voiced_frames: usize,
    /// Frames at or above `confirm_threshold`.
    strong_frames: usize,
    /// Samples since the last voiced frame.
    silence: usize,
    /// End of the last voiced frame, as an index into `buf`.
    voiced_end: usize,
}

/// Streaming utterance detector. Feed it 16 kHz audio with
/// [`feed`](Self::feed) (any chunk size) or whole frames with
/// [`push_frame`](Self::push_frame).
#[derive(Debug)]
pub struct VoiceDetector {
    opts: VadOptions,
    /// A partial frame waiting for the next chunk.
    pending: Vec<f32>,
    /// Recent audio while idle, for the pre-roll.
    pre: VecDeque<f32>,
    pre_max: usize,
    active: Option<Active>,
    /// Samples consumed as whole frames.
    pos: u64,
}

fn secs_to_samples(secs: f32) -> usize {
    (secs.max(0.0) * VAD_SAMPLE_RATE as f32).round() as usize
}

impl VoiceDetector {
    pub fn new(opts: VadOptions) -> Self {
        let pre_max = secs_to_samples(opts.pre_roll_secs);
        Self {
            opts,
            pending: Vec::with_capacity(VAD_FRAME_SAMPLES),
            pre: VecDeque::with_capacity(pre_max + VAD_FRAME_SAMPLES),
            pre_max,
            active: None,
            pos: 0,
        }
    }

    pub fn options(&self) -> &VadOptions {
        &self.opts
    }

    /// Changes the trailing silence; takes effect on the next frame.
    pub fn set_trailing_silence(&mut self, secs: f32) {
        self.opts.trailing_silence_secs = secs.max(FRAME_SECS);
    }

    /// Changes what confirms speech: the threshold that opens a candidate,
    /// the one its frames need to count toward the minimum, and the
    /// minimum. Takes effect on the next frame, also for a candidate in
    /// progress (a confirmed utterance stays confirmed).
    pub fn set_confirmation(
        &mut self,
        start_threshold: f32,
        confirm_threshold: f32,
        min_speech_secs: f32,
    ) {
        self.opts.start_threshold = start_threshold;
        self.opts.confirm_threshold = confirm_threshold;
        self.opts.min_speech_secs = min_speech_secs.max(0.0);
    }

    /// Speech confirmed and not yet ended.
    pub fn in_speech(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.confirmed)
    }

    /// Voice is being heard, confirmed as speech or not yet (a candidate
    /// that may still be discarded).
    pub fn hears_voice(&self) -> bool {
        self.active.is_some()
    }

    /// The confirmed utterance in progress so far (pre-roll and speech) and
    /// its voiced seconds; `None` when none is confirmed. For an early look
    /// at who is speaking (the owner's voice gate) before the utterance
    /// ends: nothing is taken from it.
    pub fn in_progress(&self) -> Option<(&[f32], f32)> {
        let a = self.active.as_ref().filter(|a| a.confirmed)?;
        Some((&a.buf, Self::voiced_secs(a)))
    }

    /// Drops the utterance in progress, the pre-roll and any partial frame.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.pre.clear();
        self.active = None;
    }

    /// Ends the utterance in progress now, without waiting for the trailing
    /// silence: the user said they had finished (a press on the voice
    /// animation). Confirmed speech comes out as an utterance (pre-roll,
    /// speech, and what was heard since, up to the tail); a candidate below
    /// the minimum voice is discarded, as the trailing silence would have
    /// done. `None` when nothing was being heard. The pre-roll is emptied
    /// (its audio is the utterance's end, not the start of the next one);
    /// the partial frame and the scorer's context stay, so the detector
    /// goes on with the stream as if it had not stopped.
    pub fn flush(&mut self) -> Option<VadEvent> {
        let confirmed = self.active.as_ref()?.confirmed;
        let ev = if confirmed {
            self.finish(false)
        } else {
            self.discard()
        };
        self.pre.clear();
        Some(ev)
    }

    /// Scores and processes 16 kHz samples; returns what happened, in order.
    pub fn feed(&mut self, samples: &[f32], scorer: &mut dyn SpeechScorer) -> Vec<VadEvent> {
        let mut events = Vec::new();
        let mut rest = samples;
        while !rest.is_empty() {
            let take = (VAD_FRAME_SAMPLES - self.pending.len()).min(rest.len());
            self.pending.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.pending.len() == VAD_FRAME_SAMPLES {
                let frame = std::mem::take(&mut self.pending);
                let p = scorer.score(&frame);
                events.extend(self.push_frame(&frame, p));
                self.pending = frame;
                self.pending.clear();
            }
        }
        events
    }

    /// Processes one frame of [`VAD_FRAME_SAMPLES`] samples and its speech
    /// probability; returns at most one event.
    pub fn push_frame(&mut self, frame: &[f32], prob: f32) -> Option<VadEvent> {
        let o = self.opts;
        let frame_start = self.pos;
        self.pos += frame.len() as u64;
        let p = if prob.is_finite() { prob } else { 0.0 };
        let Some(a) = self.active.as_mut() else {
            if p >= o.start_threshold {
                let mut buf = Vec::with_capacity(self.pre.len() + 16 * VAD_FRAME_SAMPLES);
                buf.extend(self.pre.drain(..));
                let start = frame_start - buf.len() as u64;
                buf.extend_from_slice(frame);
                self.active = Some(Active {
                    confirmed: false,
                    voiced_end: buf.len(),
                    buf,
                    start,
                    voiced_frames: 1,
                    strong_frames: usize::from(p >= o.confirm_threshold),
                    silence: 0,
                });
                return self.confirm_if_enough();
            }
            self.pre.extend(frame.iter().copied());
            let excess = self.pre.len().saturating_sub(self.pre_max);
            self.pre.drain(..excess);
            return None;
        };
        a.buf.extend_from_slice(frame);
        if p >= o.confirm_threshold {
            a.strong_frames += 1;
        }
        if p >= o.keep_threshold {
            a.voiced_frames += 1;
            a.silence = 0;
            a.voiced_end = a.buf.len();
        } else {
            a.silence += frame.len();
        }
        if a.confirmed && a.buf.len() >= secs_to_samples(o.max_utterance_secs) {
            return Some(self.finish(true));
        }
        if a.silence >= secs_to_samples(o.trailing_silence_secs) {
            return Some(if a.confirmed {
                self.finish(false)
            } else {
                self.discard()
            });
        }
        self.confirm_if_enough()
    }

    fn voiced_secs(a: &Active) -> f32 {
        a.voiced_frames as f32 * FRAME_SECS
    }

    fn confirm_if_enough(&mut self) -> Option<VadEvent> {
        let min = self.opts.min_speech_secs;
        let a = self.active.as_mut()?;
        let strong = a.strong_frames.min(a.voiced_frames) as f32 * FRAME_SECS;
        if !a.confirmed && strong + 1e-4 >= min {
            a.confirmed = true;
            return Some(VadEvent::SpeechStarted);
        }
        None
    }

    /// Back to idle; the end of `buf` becomes the next pre-roll.
    fn idle_from(&mut self, buf: &[f32]) {
        self.pre.clear();
        let from = buf.len().saturating_sub(self.pre_max);
        self.pre.extend(buf[from..].iter().copied());
    }

    fn discard(&mut self) -> VadEvent {
        let Some(a) = self.active.take() else {
            return VadEvent::Discarded { voiced_secs: 0.0 };
        };
        let voiced_secs = Self::voiced_secs(&a);
        self.idle_from(&a.buf);
        VadEvent::Discarded { voiced_secs }
    }

    fn finish(&mut self, truncated: bool) -> VadEvent {
        let Some(mut a) = self.active.take() else {
            return VadEvent::Discarded { voiced_secs: 0.0 };
        };
        let voiced_secs = Self::voiced_secs(&a);
        let speech_end_sample = a.start + a.voiced_end as u64;
        let end_wait_secs = if truncated {
            0.0
        } else {
            (a.buf.len() - a.voiced_end) as f32 / VAD_SAMPLE_RATE as f32
        };
        if truncated {
            // Speech goes on: nothing to keep for a pre-roll.
            self.pre.clear();
        } else {
            self.idle_from(&a.buf);
            let keep = (a.voiced_end + secs_to_samples(self.opts.tail_secs)).min(a.buf.len());
            a.buf.truncate(keep);
        }
        VadEvent::Utterance(Utterance {
            samples: a.buf,
            start_sample: a.start,
            speech_end_sample,
            voiced_secs,
            end_wait_secs,
            truncated,
        })
    }
}

// ------------------------------------------------------------ energy scorer

/// High-pass cut-off for the analysis: below it there is hum, rumble and
/// desk bumps, no speech.
const HP_HZ: f32 = 80.0;
/// Frames of history (about 0.5 s) used to tell steady noise from speech.
const HISTORY_FRAMES: usize = 16;
/// Below this spread of frame levels (dB), the signal is steady: a fan, hiss,
/// a hum. Speech moves by 10 dB or more between syllables and pauses.
const STEADY_SPREAD_DB: f32 = 3.0;
/// Noise floor rise per frame: about 0.6 dB/s, so a long sentence does not
/// lift it. A steady signal is learned at once instead (see `score`).
const FLOOR_RISE_SLOW_DB: f32 = 0.02;
/// Share of the gap closed per frame when the level falls below the floor.
const FLOOR_FALL: f32 = 0.3;
/// SNR (dB over the floor) mapped linearly to probability 0..1. The middle,
/// 8 dB, is "clearly louder than the room" for a frame of 32 ms.
const SNR_ZERO_DB: f32 = 4.0;
const SNR_FULL_DB: f32 = 12.0;
/// Nothing below this (dBFS, frame power) is speech, whatever the floor:
/// digital silence would otherwise make dither look loud.
const ABSOLUTE_FLOOR_DB: f32 = -80.0;

/// Speech probability from energy over an adaptive noise floor. It works at
/// any input level (a quiet microphone at -45 dBFS is as good as a loud one
/// as long as the speech stands out of the room noise) and learns a steady
/// noise as floor within a couple of seconds, so a fan does not count as
/// speech. It cannot tell speech from other sounds of the same shape (music,
/// a TV): that is what the neural scorer is for.
#[derive(Debug, Clone)]
pub struct EnergyScorer {
    hp_a: f32,
    hp_x: f32,
    hp_y: f32,
    floor: Option<f32>,
    history: VecDeque<f32>,
}

impl Default for EnergyScorer {
    fn default() -> Self {
        Self::new()
    }
}

impl EnergyScorer {
    pub fn new() -> Self {
        let dt = 1.0 / VAD_SAMPLE_RATE as f32;
        let rc = 1.0 / (std::f32::consts::TAU * HP_HZ);
        Self {
            hp_a: rc / (rc + dt),
            hp_x: 0.0,
            hp_y: 0.0,
            floor: None,
            history: VecDeque::with_capacity(HISTORY_FRAMES + 1),
        }
    }

    /// The current noise floor estimate (dBFS, frame power), if any.
    pub fn noise_floor_db(&self) -> Option<f32> {
        self.floor
    }

    fn frame_db(&mut self, frame: &[f32]) -> f32 {
        let mut sum = 0.0f64;
        for &x in frame {
            let x = if x.is_finite() { x } else { 0.0 };
            let y = self.hp_a * (self.hp_y + x - self.hp_x);
            self.hp_x = x;
            self.hp_y = y;
            sum += f64::from(y) * f64::from(y);
        }
        let power = sum / frame.len().max(1) as f64;
        (10.0 * (power + 1e-12).log10()) as f32
    }

    fn history_min(&self) -> f32 {
        self.history.iter().copied().fold(f32::MAX, f32::min)
    }

    fn spread(&self) -> f32 {
        let (lo, hi) = self
            .history
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        if self.history.len() < HISTORY_FRAMES {
            f32::MAX
        } else {
            hi - lo
        }
    }
}

impl SpeechScorer for EnergyScorer {
    fn score(&mut self, frame: &[f32]) -> f32 {
        let db = self.frame_db(frame);
        self.history.push_back(db);
        if self.history.len() > HISTORY_FRAMES {
            self.history.pop_front();
        }
        let steady = self.spread() < STEADY_SPREAD_DB;
        let floor = match self.floor {
            None => db,
            Some(f) if db < f => f + (db - f) * FLOOR_FALL,
            // A steady signal is noise: the floor jumps to it (whatever
            // speech is, it is not 0.5 s within 3 dB).
            Some(f) if steady => (f + FLOOR_RISE_SLOW_DB)
                .max(self.history_min() - 1.0)
                .min(db),
            Some(f) => (f + FLOOR_RISE_SLOW_DB).min(db),
        };
        self.floor = Some(floor);
        if db < ABSOLUTE_FLOOR_DB {
            return 0.0;
        }
        ((db - floor - SNR_ZERO_DB) / (SNR_FULL_DB - SNR_ZERO_DB)).clamp(0.0, 1.0)
    }

    fn reset(&mut self) {
        // The floor is kept: the room did not change because the stream
        // paused. The filter and the history restart.
        self.hp_x = 0.0;
        self.hp_y = 0.0;
        self.history.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal::{Noise, add_speech, db_to_amp};

    const R: u32 = VAD_SAMPLE_RATE;

    /// Speech-like bursts whose RMS over the voiced syllables is about
    /// `rms_db` (the syllable shape of `add_speech` has a peak 9 dB over it).
    fn speech(out: &mut [f32], from: f32, to: f32, rms_db: f32) {
        add_speech(out, R, from, to, db_to_amp(rms_db + 9.0));
    }

    fn noise(secs: f32, db: f32, seed: u64) -> Vec<f32> {
        let mut s = vec![0.0; (secs * R as f32) as usize];
        Noise(seed).fill(&mut s, db_to_amp(db));
        s
    }

    fn run(signal: &[f32], opts: VadOptions) -> Vec<VadEvent> {
        let mut d = VoiceDetector::new(opts);
        let mut sc = EnergyScorer::new();
        // Odd chunk sizes, as a device delivers them.
        signal
            .chunks(441)
            .flat_map(|c| d.feed(c, &mut sc))
            .collect()
    }

    fn utterances(ev: &[VadEvent]) -> Vec<&Utterance> {
        ev.iter()
            .filter_map(|e| match e {
                VadEvent::Utterance(u) => Some(u),
                _ => None,
            })
            .collect()
    }

    fn secs(sample: u64) -> f32 {
        sample as f32 / R as f32
    }

    #[test]
    fn finds_speech_at_normal_and_very_low_levels() {
        for (speech_db, noise_db) in [(-20.0, -60.0), (-45.0, -65.0), (-45.0, -60.0)] {
            let mut s = noise(6.0, noise_db, 3);
            speech(&mut s, 2.0, 3.5, speech_db);
            let ev = run(&s, VadOptions::default());
            let u = utterances(&ev);
            assert_eq!(u.len(), 1, "speech {speech_db} over {noise_db}: {ev:?}");
            let start = secs(u[0].start_sample);
            let end = secs(u[0].speech_end_sample);
            assert!((1.65..2.05).contains(&start), "start {start}");
            assert!((3.3..3.6).contains(&end), "end {end}");
            assert!(!u[0].truncated);
            assert!(u[0].voiced_secs > 0.8, "{}", u[0].voiced_secs);
            // The wait is the trailing silence, to the frame.
            assert!(
                (u[0].end_wait_secs - 0.7).abs() < 0.04,
                "{}",
                u[0].end_wait_secs
            );
            assert_eq!(ev.first(), Some(&VadEvent::SpeechStarted));
        }
    }

    #[test]
    fn the_utterance_in_progress_can_be_looked_at() {
        let mut s = noise(5.0, -60.0, 3);
        speech(&mut s, 1.0, 4.0, -20.0);
        let mut d = VoiceDetector::new(VadOptions::default());
        let mut sc = EnergyScorer::new();
        assert!(d.in_progress().is_none());
        // Up to 2.5 s: confirmed, about 1.5 s voiced, not ended.
        for c in s[..(2.5 * R as f32) as usize].chunks(441) {
            d.feed(c, &mut sc);
        }
        let (audio, voiced) = d.in_progress().expect("in progress");
        assert!(voiced > 1.0 && voiced < 1.6, "{voiced}");
        assert!(audio.len() as f32 / R as f32 > 1.4);
        // Looking took nothing: the utterance still ends whole.
        let ev: Vec<VadEvent> = s[(2.5 * R as f32) as usize..]
            .chunks(441)
            .flat_map(|c| d.feed(c, &mut sc))
            .collect();
        let u = utterances(&ev);
        assert_eq!(u.len(), 1);
        assert!(u[0].voiced_secs > 2.5);
    }

    #[test]
    fn pre_roll_keeps_the_first_syllable() {
        let mut s = noise(4.0, -60.0, 5);
        speech(&mut s, 1.0, 2.0, -25.0);
        let ev = run(&s, VadOptions::default());
        let u = utterances(&ev)[0];
        // The utterance starts about 300 ms before the first voiced frame.
        let first_voiced = 1.0;
        let start = secs(u.start_sample);
        assert!(
            start <= first_voiced - 0.25 && start >= first_voiced - 0.4,
            "{start}"
        );
        // The samples are the stream's own: the onset is inside them.
        let onset = ((first_voiced - start) * R as f32) as usize;
        let energy = |a: usize, b: usize| u.samples[a..b].iter().map(|x| x * x).sum::<f32>();
        assert!(energy(onset, onset + 1600) > 100.0 * energy(0, 1600));
        // And it ends with the tail, not with the whole trailing silence.
        let end = secs(u.start_sample) + u.duration_secs();
        assert!((end - secs(u.speech_end_sample) - 0.2).abs() < 0.04);
    }

    #[test]
    fn clicks_and_short_noises_are_discarded() {
        let mut s = noise(5.0, -60.0, 9);
        // Three clicks of 5 ms and a 100 ms knock, well apart.
        for t in [1.0f32, 2.0, 3.0] {
            let i = (t * R as f32) as usize;
            for x in &mut s[i..i + 80] {
                *x += 0.5;
            }
        }
        speech(&mut s, 4.0, 4.1, -20.0);
        let ev = run(&s, VadOptions::default());
        assert!(utterances(&ev).is_empty(), "{ev:?}");
        assert!(!ev.contains(&VadEvent::SpeechStarted));
        assert!(ev.iter().any(|e| matches!(e, VadEvent::Discarded { .. })));
    }

    #[test]
    fn steady_noise_never_triggers() {
        // Hiss at a quiet, a normal and a loud (fan) level, and a mains hum.
        for db in [-70.0, -55.0, -35.0] {
            let ev = run(&noise(30.0, db, 2), VadOptions::default());
            assert!(ev.is_empty(), "{db}: {ev:?}");
        }
        let hum: Vec<f32> = (0..(20 * R) as usize)
            .map(|i| 0.01 * (std::f32::consts::TAU * 100.0 * i as f32 / R as f32).sin())
            .collect();
        assert!(run(&hum, VadOptions::default()).is_empty());
    }

    #[test]
    fn a_fan_that_starts_is_learned() {
        // Quiet room, then a fan 25 dB louder. Its onset looks like a loud
        // sound until it has been steady for half a second: at most one
        // short utterance (which the transcript filter then rejects), then
        // nothing however long it runs.
        let mut s = noise(2.0, -65.0, 1);
        s.extend(noise(30.0, -40.0, 2));
        let ev = run(&s, VadOptions::default());
        let u = utterances(&ev);
        assert!(u.len() <= 1, "{ev:?}");
        assert!(u.iter().all(|u| u.duration_secs() < 1.5));
        // Speech over the fan is found.
        let t0 = s.len() as f32 / R as f32;
        s.extend(noise(4.0, -40.0, 4));
        speech(&mut s, t0 + 1.0, t0 + 2.5, -22.0);
        let ev = run(&s, VadOptions::default());
        let last = utterances(&ev)
            .into_iter()
            .last()
            .map(|u| secs(u.start_sample));
        assert!(last.is_some_and(|t| t > t0), "{ev:?}");
    }

    #[test]
    fn pauses_inside_a_sentence_do_not_cut_it() {
        let mut s = noise(9.0, -60.0, 11);
        // Three phrases with 400 and 600 ms pauses, then 2 s of silence.
        speech(&mut s, 1.0, 2.5, -30.0);
        speech(&mut s, 2.9, 4.0, -30.0);
        speech(&mut s, 4.6, 6.0, -30.0);
        let ev = run(&s, VadOptions::default());
        let u = utterances(&ev);
        assert_eq!(u.len(), 1, "{ev:?}");
        assert!(secs(u[0].speech_end_sample) > 5.8);
        // A shorter trailing silence cuts at the 600 ms pause only.
        let quick = VadOptions {
            trailing_silence_secs: 0.5,
            ..VadOptions::default()
        };
        assert_eq!(utterances(&run(&s, quick)).len(), 2);
    }

    #[test]
    fn back_to_back_utterances() {
        let mut s = noise(12.0, -60.0, 13);
        let spans = [(1.0, 2.0), (3.0, 4.5), (5.5, 6.0), (7.5, 10.0)];
        for (a, b) in spans {
            speech(&mut s, a, b, -28.0);
        }
        let ev = run(&s, VadOptions::default());
        let u = utterances(&ev);
        assert_eq!(u.len(), 4, "{ev:?}");
        for (u, (a, _)) in u.iter().zip(spans) {
            let start = secs(u.start_sample);
            assert!(start < a && start > a - 0.45, "{start} vs {a}");
        }
        let started = ev.iter().filter(|e| **e == VadEvent::SpeechStarted).count();
        assert_eq!(started, 4);
    }

    #[test]
    fn max_length_cuts_and_goes_on() {
        let mut s = noise(14.0, -60.0, 17);
        speech(&mut s, 1.0, 13.0, -25.0);
        let opts = VadOptions {
            max_utterance_secs: 5.0,
            ..VadOptions::default()
        };
        let ev = run(&s, opts);
        let u = utterances(&ev);
        assert_eq!(u.len(), 3, "{ev:?}");
        assert!(u[0].truncated && u[1].truncated && !u[2].truncated);
        assert!((u[0].duration_secs() - 5.0).abs() < 0.05);
        assert_eq!(u[0].end_wait_secs, 0.0);
        // Contiguous: nothing lost or doubled between the pieces.
        assert_eq!(
            u[1].start_sample,
            u[0].start_sample + u[0].samples.len() as u64
        );
    }

    #[test]
    fn reset_drops_the_utterance_in_progress() {
        let mut s = noise(4.0, -60.0, 19);
        speech(&mut s, 1.0, 3.0, -25.0);
        let mut d = VoiceDetector::new(VadOptions::default());
        let mut sc = EnergyScorer::new();
        let half = (2 * R) as usize;
        let ev = d.feed(&s[..half], &mut sc);
        assert_eq!(ev, [VadEvent::SpeechStarted]);
        assert!(d.in_speech());
        d.reset();
        sc.reset();
        assert!(!d.in_speech());
        // The rest of the speech starts a new utterance: nothing from before.
        let ev = d.feed(&s[half..], &mut sc);
        let u = utterances(&ev);
        assert_eq!(u.len(), 1);
        assert!(secs(u[0].start_sample) >= 2.0 - 0.31);
    }

    /// Scores fixed by a closure of time: the detector alone, exactly.
    struct Scripted<F: FnMut(f32) -> f32 + Send>(F, f32);
    impl<F: FnMut(f32) -> f32 + Send> SpeechScorer for Scripted<F> {
        fn score(&mut self, _: &[f32]) -> f32 {
            let t = self.1;
            self.1 += FRAME_SECS;
            (self.0)(t)
        }
        fn reset(&mut self) {}
    }

    #[test]
    fn hysteresis_and_minimum_speech() {
        let mut d = VoiceDetector::new(VadOptions::default());
        // 0.6 opens, 0.4 keeps, 0.2 is silence. 0.2 s at 0.6 is too short.
        let mut sc = Scripted(
            |t| match t {
                t if (1.0..1.2).contains(&t) => 0.6,
                t if (3.0..3.1).contains(&t) => 0.6,
                t if (3.1..4.0).contains(&t) => 0.4,
                _ => 0.2,
            },
            0.0,
        );
        let ev = d.feed(&vec![0.0; 6 * R as usize], &mut sc);
        assert!(matches!(ev[0], VadEvent::Discarded { voiced_secs } if voiced_secs < 0.25));
        assert_eq!(ev[1], VadEvent::SpeechStarted);
        let VadEvent::Utterance(u) = &ev[2] else {
            panic!("{ev:?}")
        };
        assert!((secs(u.speech_end_sample) - 4.0).abs() < 0.04);
        assert_eq!(ev.len(), 3);
    }

    #[test]
    fn a_stricter_confirmation_needs_more_strong_voice() {
        // 0.55 for 0.5 s, then 0.7 for 0.5 s.
        let script = |t: f32| match t {
            t if (1.0..1.5).contains(&t) => 0.55,
            t if (1.5..2.0).contains(&t) => 0.7,
            _ => 0.1,
        };
        let mut d = VoiceDetector::new(VadOptions::default());
        let mut sc = Scripted(script, 0.0);
        let mut at = None;
        for (i, c) in vec![0.0; 3 * R as usize].chunks(512).enumerate() {
            if d.feed(c, &mut sc).contains(&VadEvent::SpeechStarted) {
                at = Some(i as f32 * FRAME_SECS);
            }
        }
        // At rest: confirmed 0.25 s after the start.
        assert!(at.is_some_and(|t| (t - 1.22).abs() < 0.05), "{at:?}");
        let mut d = VoiceDetector::new(VadOptions::default());
        d.set_confirmation(0.5, 0.65, 0.35);
        let mut sc = Scripted(script, 0.0);
        let mut events = Vec::new();
        let mut at = None;
        for (i, c) in vec![0.0; 3 * R as usize].chunks(512).enumerate() {
            let ev = d.feed(c, &mut sc);
            if ev.contains(&VadEvent::SpeechStarted) {
                at = Some(i as f32 * FRAME_SECS);
            }
            events.extend(ev);
        }
        // Strict: only the 0.7 frames count, 0.35 s of them; the utterance
        // still starts with the first frames (and the pre-roll).
        assert!(at.is_some_and(|t| (t - 1.82).abs() < 0.05), "{at:?}");
        let u = utterances(&events)[0];
        assert!(secs(u.start_sample) < 1.0 && secs(u.start_sample) > 0.65);
    }

    #[test]
    fn flush_ends_the_utterance_at_once_and_goes_on() {
        // Voice from 1.0 to 1.6 s, the press at 1.6 s (no trailing silence
        // yet), then voice again from 3.0 to 4.0 s. (1.58: the scripted
        // clock sums frame lengths in f32, and 50 of them fall just under
        // 1.6.)
        let script = |t: f32| match t {
            t if (1.0..1.58).contains(&t) => 0.8,
            t if (3.0..4.0).contains(&t) => 0.8,
            _ => 0.1,
        };
        let mut d = VoiceDetector::new(VadOptions::default());
        let mut sc = Scripted(script, 0.0);
        let s = vec![0.0; 6 * R as usize];
        let press = (1.6 * R as f32) as usize;
        assert_eq!(d.feed(&s[..press], &mut sc), [VadEvent::SpeechStarted]);
        let Some(VadEvent::Utterance(u)) = d.flush() else {
            panic!("no utterance")
        };
        // The first voiced frame starts at 1.024 s: the pre-roll is kept.
        let start = secs(u.start_sample);
        assert!((start - (1.024 - 0.3)).abs() < 0.01, "{start}");
        assert!((secs(u.speech_end_sample) - 1.6).abs() < 0.04);
        assert!(!u.truncated);
        assert!(u.voiced_secs > 0.5, "{}", u.voiced_secs);
        assert_eq!(u.samples.len() as u64, u.speech_end_sample - u.start_sample);
        // Nothing left: no second utterance, nothing heard.
        assert!(!d.in_speech() && !d.hears_voice());
        assert_eq!(d.flush(), None);
        // The detector goes on: the next speech is found, with a pre-roll
        // of its own that holds nothing of the first.
        let ev = d.feed(&s[press..], &mut sc);
        assert_eq!(ev.first(), Some(&VadEvent::SpeechStarted), "{ev:?}");
        let next = utterances(&ev);
        assert_eq!(next.len(), 1, "{ev:?}");
        let start = secs(next[0].start_sample);
        assert!((2.65..3.0).contains(&start), "{start}");
        assert!(next[0].start_sample >= u.start_sample + u.samples.len() as u64);
    }

    #[test]
    fn flush_drops_too_little_voice() {
        // 0.1 s of voice: under the minimum, never confirmed.
        let mut d = VoiceDetector::new(VadOptions::default());
        let mut sc = Scripted(|t| if (1.0..1.1).contains(&t) { 0.8 } else { 0.1 }, 0.0);
        let s = vec![0.0; 3 * R as usize];
        let press = (1.15 * R as f32) as usize;
        assert!(d.feed(&s[..press], &mut sc).is_empty());
        assert!(d.hears_voice() && !d.in_speech());
        assert!(
            matches!(d.flush(), Some(VadEvent::Discarded { voiced_secs }) if voiced_secs < 0.25)
        );
        assert!(!d.hears_voice());
        // Nothing comes of it later.
        assert!(d.feed(&s[press..], &mut sc).is_empty());
        // Idle: nothing to flush.
        assert_eq!(d.flush(), None);
    }

    #[test]
    fn nan_scores_are_silence() {
        let mut d = VoiceDetector::new(VadOptions::default());
        let mut sc = Scripted(|_| f32::NAN, 0.0);
        assert!(d.feed(&vec![0.0; R as usize], &mut sc).is_empty());
    }
}
