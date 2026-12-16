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

//! Acoustic echo cancellation for hands-free listening on loudspeakers.
//!
//! Without it the microphone hears the assistant's own voice, so the
//! detector must be deaf while the app plays anything (half-duplex). With it,
//! what the app sends to the speakers (the far end, or *render*) is
//! subtracted from what the microphone captures (the near end), and the
//! user can be heard over the answer.
//!
//! Two parts, kept apart so each can be tested alone:
//!
//! - an [`EchoCanceller`] works on 10 ms frames at [`AEC_SAMPLE_RATE`]:
//!   render frames in, capture frames cleaned in place. [`Aec3`] is WebRTC's
//!   AEC3 (linear adaptive filter, delay estimator and residual echo
//!   suppressor) through `sonora`, a pure Rust port of WebRTC's audio
//!   processing module: no C/C++ to build next to transcribe.cpp's ggml;
//! - [`EchoPath`] puts the two streams on one clock. Render blocks come from
//!   the output callback with the time their first sample reaches the
//!   speaker, capture chunks from the input callback with the time their
//!   first sample was captured (both `Instant`s, turned into seconds by the
//!   caller); before each capture frame it feeds AEC3 the render frames up
//!   to that time plus [`RENDER_LEAD_SECS`], zeros when nothing plays. AEC3's
//!   own delay estimator finds the rest (the room, timestamps that are off).
//!
//! Only echo cancellation is enabled: no noise suppression, no automatic
//! gain, no high-pass. They would change what Silero and the speech-to-text
//! model hear (both were tuned and measured on the raw microphone), and the
//! app already copes with quiet microphones (the detector works down to
//! -45 dBFS). With nothing playing the canceller is then bit-transparent,
//! only delayed by AEC3's two 64-sample blocks (8 ms). AEC3's residual echo
//! suppressor is part of AEC3 and stays on: it removes the echo the linear
//! filter misses (the loudspeaker's distortion, the reverberation beyond
//! the filter), which matters most to a voice detector.
//!
//! Latency added to the microphone: those 8 ms, up to one 10 ms frame
//! waiting for the next chunk, and, only while something plays and its
//! render is late, up to [`MAX_HOLD_SECS`].

use std::collections::VecDeque;
use std::time::Instant;

use crate::error::Result;
use crate::render_tap::RenderBlock;
use crate::stream_resample::StreamResampler;

/// Rate the canceller works at: the detector's and the transcription's, so
/// the cleaned signal goes on without another resampling. AEC3 runs a
/// single band at 16 kHz, its cheapest configuration.
pub const AEC_SAMPLE_RATE: u32 = 16_000;
/// One AEC3 frame: 10 ms.
pub const AEC_FRAME_SAMPLES: usize = (AEC_SAMPLE_RATE / 100) as usize;

/// Render is fed this far ahead of the capture it may be heard in. AEC3
/// can only cancel an echo whose render it has already seen; timestamps
/// that miss a device latency make the echo look later, never earlier, but
/// a margin keeps it causal anyway, and the delay estimator finds the true
/// delay within its range (hundreds of ms; the offline simulation covered
/// 20 to 120 ms of delay the timestamps did not report).
pub const RENDER_LEAD_SECS: f64 = 0.02;
/// Longest a capture frame waits for its render while something plays:
/// the latency AEC may add to the microphone, at worst.
pub const MAX_HOLD_SECS: f64 = 0.06;
/// Within one stream (a playback, the microphone since it started), sample
/// counting places the samples: stamps jitter (by a resampler's chunk, by
/// the host), counting does not, and AEC3 resets its delay estimate at any
/// jump. A stamp this far from where the count says is a real break (lost
/// audio, a clock that drifted that much): the stream is placed on its
/// stamps again.
const REANCHOR_SECS: f64 = 0.05;
/// Render history kept beyond what was fed, for a capture clock that
/// jumps back (a resumed listener).
const RENDER_KEEP_SECS: f64 = 0.5;
/// Gaps in the render stream shorter than this are filled with silence;
/// longer ones restart the history (nothing played meanwhile).
const RENDER_MAX_GAP_SECS: f64 = 2.0;

/// What the canceller reports about the echo, when it knows.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EchoMetrics {
    /// Echo return loss enhancement, dB: how much echo was removed.
    pub erle_db: Option<f64>,
    /// Echo return loss, dB: how much quieter the echo is than the render.
    pub erl_db: Option<f64>,
    /// The estimated delay of the echo, ms (render fed to echo heard).
    pub delay_ms: Option<i32>,
}

/// An echo canceller over 10 ms frames of [`AEC_FRAME_SAMPLES`] samples at
/// [`AEC_SAMPLE_RATE`]. Calls come in stream order: the render frames that
/// precede a capture frame, then that capture frame.
pub trait EchoCanceller: Send {
    /// One frame of what the speakers play.
    fn render(&mut self, frame: &[f32]);
    /// One frame of the microphone, cleaned in place.
    fn capture(&mut self, frame: &mut [f32]);
    /// The delay between render fed and capture, as known from timestamps
    /// (a hint: AEC3 estimates it anyway).
    fn set_delay_hint_ms(&mut self, _ms: i32) {}
    fn metrics(&mut self) -> EchoMetrics {
        EchoMetrics::default()
    }
    /// Forget the echo path (a device changed).
    fn reset(&mut self);
}

/// The few AEC3 parameters that matter for a laptop in a room, kept here
/// to be tuned after trials on real hardware. `Default` is the app's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aec3Tuning {
    /// Length of the linear adaptive filter, in 4 ms blocks (WebRTC: 13,
    /// 52 ms). Echo later than that is left to the residual suppressor.
    pub filter_blocks: usize,
    /// The suppressor's model of the echo tail's decay, in [0, 1) (WebRTC:
    /// 0.83); higher assumes a longer reverberation.
    pub tail: f32,
}

impl Aec3Tuning {
    /// WebRTC's own defaults.
    pub const WEBRTC: Self = Self {
        filter_blocks: 13,
        tail: 0.83,
    };
}

impl Default for Aec3Tuning {
    fn default() -> Self {
        Self::WEBRTC
    }
}

/// WebRTC AEC3 (through `sonora`), echo cancellation only.
pub struct Aec3 {
    apm: sonora::AudioProcessing,
    tuning: Aec3Tuning,
    out: Vec<f32>,
    delay_hint_ms: i32,
}

impl std::fmt::Debug for Aec3 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Aec3").finish_non_exhaustive()
    }
}

impl Default for Aec3 {
    fn default() -> Self {
        Self::new()
    }
}

impl Aec3 {
    pub fn new() -> Self {
        Self::with_tuning(Aec3Tuning::default())
    }

    pub fn with_tuning(tuning: Aec3Tuning) -> Self {
        Self {
            apm: Self::build(tuning),
            tuning,
            out: vec![0.0; AEC_FRAME_SAMPLES],
            delay_hint_ms: 0,
        }
    }

    fn build(t: Aec3Tuning) -> sonora::AudioProcessing {
        let config = sonora::Config {
            echo_canceller: Some(sonora::config::EchoCanceller {
                // No high-pass: it is the one thing that would change the
                // microphone when nothing plays (its phase shift alone made
                // Whisper read the same take differently in the offline
                // test); the laptop's speaker plays nothing that low, so
                // the echo path model loses nothing.
                enforce_high_pass_filtering: false,
                ..Default::default()
            }),
            // No noise suppression, no gain control: see the module doc.
            noise_suppression: None,
            gain_controller2: None,
            ..Default::default()
        };
        let mut aec3 = sonora::config::EchoCanceller3Config::default();
        aec3.filter.refined.length_blocks = t.filter_blocks;
        aec3.filter.coarse.length_blocks = t.filter_blocks;
        aec3.ep_strength.default_len = t.tail;
        aec3.ep_strength.nearend_len = t.tail;
        let stream = sonora::StreamConfig::new(AEC_SAMPLE_RATE, 1);
        sonora::AudioProcessing::builder()
            .config(config)
            .echo_canceller3_config(aec3)
            .capture_config(stream)
            .render_config(stream)
            .build()
    }
}

impl EchoCanceller for Aec3 {
    fn render(&mut self, frame: &[f32]) {
        debug_assert_eq!(frame.len(), AEC_FRAME_SAMPLES);
        // The render output is the input, unmodified (no render processing
        // is enabled); it is only needed by the API.
        let mut out = [0.0f32; AEC_FRAME_SAMPLES];
        let _ = self.apm.process_render_f32(&[frame], &mut [&mut out[..]]);
    }

    fn capture(&mut self, frame: &mut [f32]) {
        debug_assert_eq!(frame.len(), AEC_FRAME_SAMPLES);
        // Must be set before every capture frame when AEC runs.
        let _ = self.apm.set_stream_delay_ms(self.delay_hint_ms);
        let ok = self
            .apm
            .process_capture_f32(&[&*frame], &mut [&mut self.out[..]])
            .is_ok();
        if ok {
            frame.copy_from_slice(&self.out);
        }
    }

    fn set_delay_hint_ms(&mut self, ms: i32) {
        self.delay_hint_ms = ms.clamp(0, 500);
    }

    fn metrics(&mut self) -> EchoMetrics {
        let s = self.apm.statistics();
        EchoMetrics {
            erle_db: s.echo_return_loss_enhancement,
            erl_db: s.echo_return_loss,
            delay_ms: s.delay_ms.or(s.delay_median_ms),
        }
    }

    fn reset(&mut self) {
        self.apm = Self::build(self.tuning);
    }
}

/// Sample index on the canceller's clock for a time in seconds.
fn index_of(t: f64) -> i64 {
    (t * AEC_SAMPLE_RATE as f64).round() as i64
}

/// Follows a stream's position from its chunks' stamps: contiguous while
/// they agree with the samples counted, re-anchored when they do not.
#[derive(Debug, Clone, Default)]
struct Timeline {
    /// Index of the next sample, once anchored.
    next: Option<i64>,
}

impl Timeline {
    /// Where a chunk stamped `t` starts.
    /// `new_stream`: placed on its stamp whatever came before.
    fn place(&mut self, t: f64, new_stream: bool) -> i64 {
        let stamped = index_of(t);
        let tol = index_of(REANCHOR_SECS);
        match self.next {
            Some(n) if !new_stream && (stamped - n).abs() <= tol => n,
            _ => stamped,
        }
    }

    fn advance(&mut self, start: i64, len: usize) {
        self.next = Some(start + len as i64);
    }
}

/// Aligns render and capture and runs an [`EchoCanceller`] over them.
/// Both streams come at [`AEC_SAMPLE_RATE`] (the caller resamples), each
/// chunk with the time of its first sample, in seconds on one clock.
pub struct EchoPath {
    aec: Box<dyn EchoCanceller>,
    /// Render history at the canceller's rate; `render[0]` is at
    /// `render_start`.
    render: VecDeque<f32>,
    render_start: i64,
    render_line: Timeline,
    /// Render fed to the canceller up to (excluding) this index.
    fed: Option<i64>,
    capture_line: Timeline,
    /// Capture samples waiting for a whole frame, starting at `pending_at`.
    pending: Vec<f32>,
    pending_at: i64,
    frame: Vec<f32>,
    lead: i64,
    /// Render energy (sum of squares) fed over the last second of frames,
    /// to say whether anything plays.
    render_energy: VecDeque<f32>,
}

impl std::fmt::Debug for EchoPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EchoPath")
            .field("render_start", &self.render_start)
            .field("render_len", &self.render.len())
            .field("fed", &self.fed)
            .finish_non_exhaustive()
    }
}

/// Frames of render energy kept for [`EchoPath::render_active`]: 1 s.
const ENERGY_FRAMES: usize = 100;
/// Mean power (per sample) above which render counts as sound: -70 dBFS.
const RENDER_ACTIVE_POWER: f32 = 1e-7;

impl EchoPath {
    pub fn new(aec: Box<dyn EchoCanceller>) -> Self {
        let lead = index_of(RENDER_LEAD_SECS);
        let mut aec = aec;
        aec.set_delay_hint_ms((RENDER_LEAD_SECS * 1000.0).round() as i32);
        Self {
            aec,
            render: VecDeque::new(),
            render_start: 0,
            render_line: Timeline::default(),
            fed: None,
            capture_line: Timeline::default(),
            pending: Vec::with_capacity(AEC_FRAME_SAMPLES),
            pending_at: 0,
            frame: vec![0.0; AEC_FRAME_SAMPLES],
            lead,
            render_energy: VecDeque::with_capacity(ENERGY_FRAMES + 1),
        }
    }

    /// WebRTC AEC3.
    pub fn aec3() -> Self {
        Self::new(Box::new(Aec3::new()))
    }

    /// Render that reaches the speaker from `t` (seconds) on. `new_stream`:
    /// the first samples of a playback (placed on their stamp); otherwise
    /// they follow the previous ones.
    pub fn push_render(&mut self, samples: &[f32], t: f64, new_stream: bool) {
        if samples.is_empty() {
            return;
        }
        let start = self.render_line.place(t, new_stream);
        let end = self.render_start + self.render.len() as i64;
        let mut samples = samples;
        let mut at = start;
        if self.render.is_empty() {
            self.render_start = start;
        } else if start > end {
            if start - end > index_of(RENDER_MAX_GAP_SECS) {
                self.render.clear();
                self.render_start = start;
            } else {
                self.render
                    .extend(std::iter::repeat_n(0.0, (start - end) as usize));
            }
        } else if start < end {
            // Overlaps what is already there (a clock stepped back): keep
            // the history, drop the overlapping part of the new block.
            let skip = ((end - start) as usize).min(samples.len());
            samples = &samples[skip..];
            at = end;
        }
        self.render.extend(samples.iter().copied());
        self.render_line.advance(at, samples.len());
        self.trim_render();
    }

    fn trim_render(&mut self) {
        // Never more than the gap limit plus the keep (no capture for long).
        let cap = (index_of(RENDER_MAX_GAP_SECS + RENDER_KEEP_SECS)) as usize;
        let over_keep = self.fed.map_or(0, |fed| {
            (fed - index_of(RENDER_KEEP_SECS) - self.render_start).max(0) as usize
        });
        let over_cap = self.render.len().saturating_sub(cap);
        let drop = over_keep.max(over_cap).min(self.render.len());
        self.render.drain(..drop);
        self.render_start += drop as i64;
    }

    fn render_sample(&self, i: i64) -> f32 {
        let k = i - self.render_start;
        if k < 0 {
            return 0.0;
        }
        self.render.get(k as usize).copied().unwrap_or(0.0)
    }

    /// Feeds render up to (excluding) `upto`, whole frames.
    fn feed_render(&mut self, upto: i64) {
        let max_catch_up = index_of(0.2);
        let fed = match self.fed {
            // Far behind (the first frame, or after a pause): skip ahead.
            Some(f) if upto - f <= max_catch_up => f,
            _ => upto - AEC_FRAME_SAMPLES as i64,
        };
        let mut f = fed;
        let mut buf = [0.0f32; AEC_FRAME_SAMPLES];
        while f + AEC_FRAME_SAMPLES as i64 <= upto {
            let mut energy = 0.0f32;
            for (k, s) in buf.iter_mut().enumerate() {
                *s = self.render_sample(f + k as i64);
                energy += *s * *s;
            }
            self.aec.render(&buf);
            self.render_energy.push_back(energy);
            if self.render_energy.len() > ENERGY_FRAMES {
                self.render_energy.pop_front();
            }
            f += AEC_FRAME_SAMPLES as i64;
        }
        self.fed = Some(f);
        self.trim_render();
    }

    /// End (excluding) of the render received so far, if any.
    fn render_end(&self) -> Option<i64> {
        (!self.render.is_empty()).then(|| self.render_start + self.render.len() as i64)
    }

    /// Captured audio whose first sample was captured at `t` (seconds).
    /// Returns the cleaned audio of the whole frames that could be
    /// processed, in order. A partial frame waits for the next chunk; while
    /// something plays, a frame also waits for the render it may contain
    /// (it usually is there already: the output runs ahead of the speaker),
    /// at most [`MAX_HOLD_SECS`].
    pub fn process(&mut self, samples: &[f32], t: f64) -> Vec<f32> {
        let mut out = Vec::with_capacity(samples.len() + AEC_FRAME_SAMPLES);
        if !samples.is_empty() {
            let start = self.capture_line.place(t, false);
            if self.pending.is_empty() {
                self.pending_at = start;
            } else if start != self.pending_at + self.pending.len() as i64 {
                // A re-anchored capture: what waits goes out as it is.
                out.append(&mut self.pending);
                self.pending_at = start;
            }
            self.capture_line.advance(start, samples.len());
            self.pending.extend_from_slice(samples);
        }
        let frame = AEC_FRAME_SAMPLES as i64;
        let max_hold = index_of(MAX_HOLD_SECS) as usize;
        let mut done = 0usize;
        while self.pending.len() - done >= AEC_FRAME_SAMPLES {
            let at = self.pending_at + done as i64;
            let need = at + frame + self.lead;
            // Playback runs into this frame but its render has not all
            // arrived yet: wait for it, unless waiting too long already.
            let waiting = self.render_end().is_some_and(|end| end > at && end < need);
            if waiting && self.pending.len() - done <= max_hold {
                break;
            }
            self.feed_render(need);
            self.frame
                .copy_from_slice(&self.pending[done..done + AEC_FRAME_SAMPLES]);
            self.aec.capture(&mut self.frame);
            out.extend_from_slice(&self.frame);
            done += AEC_FRAME_SAMPLES;
        }
        self.pending.drain(..done);
        self.pending_at += done as i64;
        out
    }

    /// Something audible was played within the last second of render fed.
    pub fn render_active(&self) -> bool {
        self.render_energy
            .iter()
            .any(|e| *e / AEC_FRAME_SAMPLES as f32 > RENDER_ACTIVE_POWER)
    }

    pub fn metrics(&mut self) -> EchoMetrics {
        self.aec.metrics()
    }

    /// Forgets both streams and the echo path (a device changed).
    pub fn reset(&mut self) {
        self.aec.reset();
        self.aec
            .set_delay_hint_ms((RENDER_LEAD_SECS * 1000.0).round() as i32);
        self.forget_streams();
    }

    /// Forgets both streams but keeps the echo path model (the listener
    /// paused: same devices, same room).
    pub fn forget_streams(&mut self) {
        self.render.clear();
        self.render_line = Timeline::default();
        self.capture_line = Timeline::default();
        self.fed = None;
        self.pending.clear();
        self.render_energy.clear();
    }
}

/// When the first of `out_len` samples a resampler just gave starts, for an
/// input chunk of `len` samples at `rate` starting at `at` (seconds): the
/// output ends where the input consumed so far does, the samples still
/// waiting inside the resampler excluded (up to one of its chunks, 10 ms,
/// which would otherwise jitter the stamps). The resampler's own constant
/// delay is left in: AEC3's delay estimator absorbs it.
fn out_start(at: f64, len: usize, rate: u32, r: &StreamResampler, out_len: usize) -> f64 {
    let rate = f64::from(rate.max(1));
    let end = at + (len as f64 - r.pending_input() as f64) / rate;
    end - out_len as f64 / f64::from(AEC_SAMPLE_RATE)
}

/// The hands-free listener's echo-cancelling front end: device-rate
/// microphone chunks and render blocks in, echo-free audio at
/// [`AEC_SAMPLE_RATE`] out (what the detector and the transcription get).
/// Resamples both streams and turns their `Instant`s into the
/// [`EchoPath`]'s clock.
pub struct EchoCleaner {
    path: EchoPath,
    origin: Instant,
    capture: Option<StreamResampler>,
    render: Option<StreamResampler>,
    /// The playback the last render block came from.
    render_stream: Option<u64>,
}

impl std::fmt::Debug for EchoCleaner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EchoCleaner")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl EchoCleaner {
    pub fn new(aec: Box<dyn EchoCanceller>, origin: Instant) -> Self {
        Self {
            path: EchoPath::new(aec),
            origin,
            capture: None,
            render: None,
            render_stream: None,
        }
    }

    /// WebRTC AEC3.
    pub fn aec3(origin: Instant) -> Self {
        Self::new(Box::new(Aec3::new()), origin)
    }

    fn secs(&self, t: Instant) -> f64 {
        // Before the origin (a stamp computed backwards): negative.
        match t.checked_duration_since(self.origin) {
            Some(d) => d.as_secs_f64(),
            None => -self.origin.duration_since(t).as_secs_f64(),
        }
    }

    /// The microphone (re)started at `sample_rate`: everything is reset,
    /// the echo path included (it may be another device).
    pub fn start(&mut self, sample_rate: u32) -> Result<()> {
        self.capture = Some(StreamResampler::new(sample_rate, AEC_SAMPLE_RATE)?);
        self.render = None;
        self.render_stream = None;
        self.path.reset();
        Ok(())
    }

    /// The same microphone started again at `sample_rate` (the listener
    /// resumed after a recording): both streams restart, but the echo path
    /// model is kept when the rate is unchanged, so the canceller does not
    /// have to converge again (a cold canceller leaks the first words of the
    /// next answer). Another rate is treated as another device.
    pub fn resume(&mut self, sample_rate: u32) -> Result<()> {
        match self.capture.as_ref() {
            Some(r) if r.input_rate() == sample_rate => {
                self.pause();
                Ok(())
            }
            _ => self.start(sample_rate),
        }
    }

    /// What was played (from the render tap), in order.
    pub fn push_render(&mut self, blocks: &[RenderBlock]) -> Result<()> {
        for b in blocks {
            if b.samples.is_empty() || b.sample_rate == 0 {
                continue;
            }
            let reuse = self
                .render
                .as_ref()
                .is_some_and(|r| r.input_rate() == b.sample_rate);
            if !reuse {
                self.render = Some(StreamResampler::new(b.sample_rate, AEC_SAMPLE_RATE)?);
            }
            let at = self.secs(b.at);
            // A new playback (the next sentence, another clip): what the
            // resampler still holds belongs to the previous one, and would
            // land just before this block.
            let new_stream = self.render_stream != Some(b.stream);
            if new_stream && let Some(r) = self.render.as_mut() {
                r.reset();
            }
            self.render_stream = Some(b.stream);
            let Some(r) = self.render.as_mut() else {
                continue;
            };
            let out = r.push(&b.samples)?;
            let t = out_start(at, b.samples.len(), b.sample_rate, r, out.len());
            self.path.push_render(&out, t, new_stream);
        }
        Ok(())
    }

    /// A microphone chunk at the rate given to [`start`](Self::start),
    /// `captured` being when its first sample was. Returns the cleaned
    /// audio at [`AEC_SAMPLE_RATE`] (see [`EchoPath::process`]).
    pub fn capture(&mut self, samples: &[f32], captured: Instant) -> Result<Vec<f32>> {
        let at = self.secs(captured);
        let Some(r) = self.capture.as_mut() else {
            return Ok(Vec::new());
        };
        let pcm = r.push(samples)?;
        let t = out_start(at, samples.len(), r.input_rate(), r, pcm.len());
        Ok(self.path.process(&pcm, t))
    }

    /// See [`EchoPath::render_active`].
    pub fn render_active(&self) -> bool {
        self.path.render_active()
    }

    pub fn metrics(&mut self) -> EchoMetrics {
        self.path.metrics()
    }

    /// The listener paused: both streams restart from nothing (the echo
    /// path model is kept: same devices).
    pub fn pause(&mut self) {
        if let Some(r) = self.capture.as_mut() {
            r.reset();
        }
        self.render = None;
        self.render_stream = None;
        self.path.forget_streams();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_signal::{Noise, db_to_amp};

    const R: usize = AEC_SAMPLE_RATE as usize;

    fn power_db(s: &[f32]) -> f64 {
        let p =
            s.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>() / s.len().max(1) as f64;
        10.0 * (p + 1e-20).log10()
    }

    /// Speech-like: syllables of random length (100 to 300 ms) and pause,
    /// a gliding pitch around `pitch` Hz with harmonics, and some breath
    /// noise; RMS over the whole signal about `rms_db`. Two calls with other
    /// seeds and pitches are uncorrelated, as two voices are.
    fn voice(out: &mut [f32], from: f32, to: f32, pitch: f32, rms_db: f32, seed: u64) {
        let mut n = Noise(seed);
        let a = (from * R as f32) as usize;
        let b = ((to * R as f32) as usize).min(out.len());
        let mut sig = vec![0.0f32; b - a];
        let mut i = 0;
        let mut phase = 0.0f32;
        while i < sig.len() {
            let syl = ((0.1 + 0.2 * (n.next() * 0.5 + 0.5)) * R as f32) as usize;
            let gap = ((0.03 + 0.12 * (n.next() * 0.5 + 0.5)) * R as f32) as usize;
            let f0 = pitch * (1.0 + 0.2 * n.next());
            let glide = 0.3 * n.next();
            for k in 0..syl.min(sig.len() - i) {
                let x = k as f32 / syl as f32;
                let env = (std::f32::consts::PI * x).sin();
                let f = f0 * (1.0 + glide * x);
                phase += std::f32::consts::TAU * f / R as f32;
                let v = phase.sin()
                    + 0.6 * (2.0 * phase).sin()
                    + 0.4 * (3.0 * phase).sin()
                    + 0.2 * (5.0 * phase).sin()
                    + 0.3 * n.next();
                sig[i + k] = env * v;
            }
            i += syl + gap;
        }
        let rms = (sig.iter().map(|x| x * x).sum::<f32>() / sig.len().max(1) as f32).sqrt();
        let g = db_to_amp(rms_db) / rms.max(1e-9);
        for (o, v) in out[a..b].iter_mut().zip(sig) {
            *o += g * v;
        }
    }

    fn far_end(secs: f32, seed: u64) -> Vec<f32> {
        let mut s = vec![0.0f32; (secs * R as f32) as usize];
        voice(&mut s, 0.0, secs, 120.0, -20.0, seed);
        s
    }

    /// The loudspeaker-to-microphone path: a delay and a short decaying
    /// impulse response, then a level.
    fn room(render: &[f32], delay: usize, gain_db: f32, seed: u64) -> Vec<f32> {
        let mut ir = vec![0.0f32; 1600];
        let mut n = Noise(seed);
        for (k, h) in ir.iter_mut().enumerate() {
            // ~0.25 s RT60: -60 dB over 4000 samples.
            *h = n.next() * 10f32.powf(-3.0 * k as f32 / 4000.0);
        }
        ir[0] = 1.0;
        let norm = ir.iter().map(|h| h * h).sum::<f32>().sqrt();
        let g = db_to_amp(gain_db) / norm;
        let mut out = vec![0.0f32; render.len()];
        for (i, &x) in render.iter().enumerate() {
            if x == 0.0 {
                continue;
            }
            for (k, h) in ir.iter().enumerate() {
                if let Some(o) = out.get_mut(i + delay + k) {
                    *o += g * h * x;
                }
            }
        }
        out
    }

    /// Feeds both streams in 20 ms chunks with exact stamps; returns the
    /// cleaned capture.
    fn run(path: &mut EchoPath, render: &[f32], mic: &[f32]) -> Vec<f32> {
        let chunk = 320;
        let mut out = Vec::new();
        // The output runs 60 ms ahead of the speaker, as a device does.
        let ahead = 3 * chunk;
        path.push_render(&render[..ahead.min(render.len())], 0.0, true);
        for (i, c) in mic.chunks(chunk).enumerate() {
            let a = i * chunk + ahead;
            if a < render.len() {
                let r = &render[a..(a + chunk).min(render.len())];
                path.push_render(r, a as f64 / R as f64, false);
            }
            out.extend(path.process(c, (i * chunk) as f64 / R as f64));
        }
        out
    }

    #[test]
    fn aec3_removes_a_synthetic_echo() {
        let secs = 12.0;
        let render = far_end(secs, 1);
        let mut mic = room(&render, 480, -10.0, 2);
        Noise(3).fill(&mut mic, db_to_amp(-65.0));
        let mut path = EchoPath::aec3();
        let out = run(&mut path, &render, &mic);
        assert!(out.len() + index_of(MAX_HOLD_SECS) as usize + AEC_FRAME_SAMPLES >= mic.len());
        // After 4 s of convergence.
        let a = 4 * R;
        let erle = power_db(&mic[a..out.len()]) - power_db(&out[a..]);
        eprintln!("ERLE {erle:.1} dB, {:?}", path.metrics());
        assert!(erle > 20.0, "ERLE {erle:.1} dB");
        assert!(path.render_active());
    }

    #[test]
    fn near_end_speech_survives_double_talk_and_silence_is_transparent() {
        let secs = 10.0;
        let render = far_end(secs, 4);
        let mut user = vec![0.0f32; render.len()];
        voice(&mut user, 6.0, 8.0, 210.0, -24.0, 77);
        let echo = room(&render, 320, -10.0, 5);
        let mic: Vec<f32> = echo.iter().zip(&user).map(|(e, u)| e + u).collect();
        let mut path = EchoPath::aec3();
        let out = run(&mut path, &render, &mic);
        // During double talk the user stays much louder than the echo left.
        let (a, b) = (6 * R + R / 4, 8 * R - R / 4);
        let kept = power_db(&out[a..b]) - power_db(&user[a..b]);
        eprintln!("double talk: user speech {kept:.1} dB");
        assert!(kept > -6.0, "user speech lost {kept:.1} dB");

        // No render at all: the voice goes through nearly unchanged.
        let mut path = EchoPath::aec3();
        let mut alone = vec![0.0f32; 4 * R];
        voice(&mut alone, 1.0, 3.0, 210.0, -24.0, 78);
        let out = run(&mut path, &vec![0.0; alone.len()], &alone);
        let delta = power_db(&out[R..3 * R]) - power_db(&alone[R..3 * R]);
        assert!(delta.abs() < 1.0, "{delta:.2} dB");
        assert!(!path.render_active());
    }

    type Log = std::sync::Arc<std::sync::Mutex<Vec<(char, f32)>>>;

    /// Records what reaches the canceller, to check the alignment alone.
    struct Spy {
        log: Log,
    }
    impl EchoCanceller for Spy {
        fn render(&mut self, frame: &[f32]) {
            self.log.lock().unwrap().push(('r', frame[0]));
        }
        fn capture(&mut self, frame: &mut [f32]) {
            self.log.lock().unwrap().push(('c', frame[0]));
            for s in frame.iter_mut() {
                *s *= 0.5;
            }
        }
        fn reset(&mut self) {}
    }

    fn spy() -> (EchoPath, Log) {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        (EchoPath::new(Box::new(Spy { log: log.clone() })), log)
    }

    #[test]
    fn render_leads_capture_by_the_lead_whatever_the_chunking() {
        let (mut path, log) = spy();
        // Render: each sample's value is its time index; capture the same.
        let n = R;
        let ramp: Vec<f32> = (0..n).map(|i| i as f32).collect();
        // Render arrives in odd blocks, ahead of time, with jittery stamps
        // (the first one exact: it anchors the stream).
        let mut i = 0;
        let mut k = 0;
        while i < n {
            let len = [441, 128, 512, 37][k % 4].min(n - i);
            let jitter = match k {
                0 => 0.0,
                k if k % 3 == 0 => 0.002,
                _ => -0.001,
            };
            path.push_render(&ramp[i..i + len], i as f64 / R as f64 + jitter, k == 0);
            i += len;
            k += 1;
        }
        // Capture comes in 20 ms chunks, behind the render.
        let mut out = Vec::new();
        for c in (0..n - 1600).step_by(320) {
            out.extend(path.process(&ramp[c..c + 320], c as f64 / R as f64));
        }
        let log = log.lock().unwrap();
        // Every capture frame at index c follows render frames up to c +
        // frame + lead: the first render sample of the last render frame
        // before a capture frame is at c + lead.
        let lead = index_of(RENDER_LEAD_SECS) as f32;
        let mut last_render = None;
        let mut captures = 0;
        for &(kind, v) in log.iter() {
            match kind {
                'r' => last_render = Some(v),
                _ => {
                    captures += 1;
                    if captures > 1 {
                        assert_eq!(last_render, Some(v + lead), "capture at {v}");
                    }
                }
            }
        }
        assert!(captures >= 80, "{captures}");
        // Output keeps the samples' order and count, processed.
        assert_eq!(out.len() % AEC_FRAME_SAMPLES, 0);
        assert_eq!(out[1], 0.5);
        assert!(out.windows(2).all(|w| w[1] > w[0]));
    }

    #[test]
    fn without_render_the_canceller_gets_silence_frames() {
        let (mut path, log) = spy();
        let out = path.process(&vec![0.1; 1000], 0.0);
        // Six whole frames out, 40 samples wait.
        assert_eq!(out.len(), 960);
        let log = log.lock().unwrap();
        assert!(log.iter().filter(|e| e.0 == 'r').all(|e| e.1 == 0.0));
        assert_eq!(log.iter().filter(|e| e.0 == 'c').count(), 6);
    }

    #[test]
    fn render_gaps_are_silence_and_long_gaps_restart() {
        let (mut path, _) = spy();
        path.push_render(&[1.0; 160], 0.0, true);
        path.push_render(&[2.0; 160], 0.1, true);
        assert_eq!(path.render_sample(0), 1.0);
        assert_eq!(path.render_sample(800), 0.0);
        assert_eq!(path.render_sample(1600), 2.0);
        path.push_render(&[3.0; 160], 10.0, true);
        assert_eq!(path.render.len(), 160);
        assert_eq!(path.render_sample(160_000), 3.0);
        // The same stream, stamped 20 ms early (jitter): it follows on.
        path.push_render(&[4.0; 160], 10.0 - 0.01, false);
        assert_eq!(path.render_sample(160_160), 4.0);
        // Way off (lost audio): placed on its stamp again.
        path.push_render(&[5.0; 160], 11.0, false);
        assert_eq!(path.render_sample(176_000), 5.0);
        assert_eq!(path.render_sample(170_000), 0.0);
    }

    #[test]
    fn history_stays_bounded_without_capture() {
        let (mut path, _) = spy();
        for i in 0..1000 {
            path.push_render(&[0.5; 320], i as f64 * 0.02, i == 0);
        }
        assert!(path.render.len() <= index_of(RENDER_MAX_GAP_SECS + RENDER_KEEP_SECS) as usize);
    }

    #[test]
    fn with_nothing_playing_the_microphone_passes_unchanged() {
        // The app's path: 44.1 kHz chunks of 20 ms, resampled, cleaned.
        let rate = 44_100u32;
        let mut x = vec![0.0f32; 3 * rate as usize];
        Noise(3).fill(&mut x, db_to_amp(-25.0));
        let origin = Instant::now();
        let mut cleaner = EchoCleaner::aec3(origin);
        cleaner.start(rate).unwrap();
        let mut plain = StreamResampler::new(rate, AEC_SAMPLE_RATE).unwrap();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for (k, c) in x.chunks(882).enumerate() {
            let t = std::time::Duration::from_secs_f64((k * 882) as f64 / f64::from(rate));
            a.extend(cleaner.capture(c, origin + t).unwrap());
            b.extend(plain.push(c).unwrap());
        }
        // Sample for sample, AEC3's two 64-sample blocks of delay apart: no
        // filter, no gain, nothing added (the high-pass is off on purpose).
        let lag = 128;
        let n = a.len().min(b.len()) - lag;
        let worst = (0..n)
            .map(|i| (a[i + lag] - b[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
        assert!(!cleaner.render_active());
    }

    #[test]
    fn the_cleaner_removes_echo_across_device_rates() {
        // The app's shape: render blocks of 512 at 48 kHz written 20 ms
        // ahead, capture chunks of 882 at 44.1 kHz, a 30 ms echo path.
        let secs = 12.0f32;
        let render48 = {
            let mut s = vec![0.0f32; (secs * 48_000.0) as usize];
            voice(&mut s, 0.0, secs * 3.0, 120.0, -20.0, 1);
            // `voice` assumes 16 kHz: at 48 kHz the same samples are a
            // higher voice, which is fine for this purpose.
            s
        };
        let render44 = crate::Clip::new(render48.clone(), 48_000)
            .resample(44_100)
            .unwrap()
            .samples;
        let mut mic = vec![0.0f32; render44.len()];
        let d = (0.03 * 44_100.0) as usize;
        for i in d..mic.len() {
            mic[i] = 0.3 * render44[i - d] + 0.1 * render44[i - d / 2];
        }
        Noise(4).fill(&mut mic, db_to_amp(-65.0));
        let origin = Instant::now();
        let at = |s: f64| origin + std::time::Duration::from_secs_f64(s);
        let mut cleaner = EchoCleaner::aec3(origin);
        cleaner.start(44_100).unwrap();
        let mut plain = StreamResampler::new(44_100, AEC_SAMPLE_RATE).unwrap();
        let (mut out, mut raw) = (Vec::new(), Vec::new());
        let mut next = 0usize;
        for (k, c) in mic.chunks(882).enumerate() {
            let t = k as f64 * 0.02;
            let mut blocks = Vec::new();
            while (next as f64 / 48_000.0) < t + 0.04 && next < render48.len() {
                let e = (next + 512).min(render48.len());
                blocks.push(RenderBlock {
                    samples: render48[next..e].to_vec(),
                    sample_rate: 48_000,
                    at: at(next as f64 / 48_000.0),
                    stream: 1,
                });
                next += 512;
            }
            cleaner.push_render(&blocks).unwrap();
            out.extend(cleaner.capture(c, at(t)).unwrap());
            raw.extend(plain.push(c).unwrap());
        }
        let a = 5 * R;
        let n = out.len().min(raw.len()) - R;
        let erle = power_db(&raw[a..n]) - power_db(&out[a..n]);
        eprintln!("through the cleaner: ERLE {erle:.1} dB");
        assert!(erle > 20.0, "ERLE {erle:.1} dB");
    }

    /// Playback in separate streams (one per sentence, 0.6 s apart), the
    /// microphone continuous: the render fed before each capture frame is
    /// the one `RENDER_LEAD_SECS` ahead of it, all along, through both
    /// resamplers. (A resampler kept across streams once put the end of a
    /// sentence just before the next one, and the canceller lost the echo
    /// path a minute in.)
    #[test]
    fn separate_playbacks_stay_aligned_through_the_cleaner() {
        use std::sync::{Arc, Mutex};
        type Diffs = Arc<Mutex<Vec<(f32, f32)>>>;
        struct Spy {
            last_render: f32,
            diffs: Diffs,
        }
        impl EchoCanceller for Spy {
            fn render(&mut self, f: &[f32]) {
                self.last_render = f[0];
            }
            fn capture(&mut self, f: &mut [f32]) {
                self.diffs.lock().unwrap().push((f[0], self.last_render));
            }
            fn reset(&mut self) {}
        }
        // A ramp in 16 kHz sample units, at 48 kHz: what is fed says when.
        let total = 120 * 48_000usize;
        let ramp: Vec<f32> = (0..total).map(|i| (i as f64 / 3.0) as f32 + 1.0).collect();
        let mut spans = Vec::new();
        let mut a = 0usize;
        let lens = [13.0, 13.0, 13.0, 11.0, 13.0, 13.0, 5.0, 9.0];
        for len in lens.iter().cycle() {
            if a >= total {
                break;
            }
            let len = (len * 48_000.0) as usize;
            spans.push((a, (a + len).min(total)));
            a += (len + 28_800).div_ceil(160) * 160;
        }
        let origin = Instant::now();
        let at = |s: f64| origin + std::time::Duration::from_secs_f64(s);
        let diffs: Diffs = Arc::default();
        let spy = Spy {
            last_render: 0.0,
            diffs: diffs.clone(),
        };
        let mut c = EchoCleaner::new(Box::new(spy), origin);
        c.start(48_000).unwrap();
        let mut next = 0usize;
        for (k, ch) in ramp.chunks(960).enumerate() {
            let t = k as f64 * 0.02;
            let mut blocks = Vec::new();
            while (next as f64 / 48_000.0) < t + 0.04 && next < total {
                if let Some(i) = spans.iter().position(|&(a, b)| next >= a && next < b) {
                    let e = (next + 512).min(total);
                    blocks.push(RenderBlock {
                        samples: ramp[next..e].to_vec(),
                        sample_rate: 48_000,
                        at: at(next as f64 / 48_000.0),
                        stream: i as u64,
                    });
                }
                next += 512;
            }
            c.push_render(&blocks).unwrap();
            c.capture(ch, at(t)).unwrap();
        }
        let lead = index_of(RENDER_LEAD_SECS) as f32;
        let d = diffs.lock().unwrap();
        let mut checked = 0;
        for &(cap, ren) in d.iter() {
            // Skip silence, the first second and a resampler's restart
            // (its first output ramps up from zero).
            if cap < 16_000.0 || ren < 0.9 * (cap + lead) {
                continue;
            }
            checked += 1;
            assert!(
                (ren - cap - lead).abs() <= 2.0,
                "at {} s: {}",
                cap / 16_000.0,
                ren - cap
            );
        }
        assert!(checked > 8000, "{checked}");
    }

    /// The listener restarting on the same microphone keeps the echo path
    /// (no reset of the canceller); another rate starts over.
    #[test]
    fn a_resumed_microphone_keeps_the_echo_path() {
        use std::sync::{Arc, Mutex};
        struct Resets(Arc<Mutex<u32>>);
        impl EchoCanceller for Resets {
            fn render(&mut self, _: &[f32]) {}
            fn capture(&mut self, _: &mut [f32]) {}
            fn reset(&mut self) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let n = Arc::new(Mutex::new(0));
        let origin = Instant::now();
        let mut c = EchoCleaner::new(Box::new(Resets(n.clone())), origin);
        c.start(48_000).unwrap();
        assert_eq!(*n.lock().unwrap(), 1);
        c.capture(&[0.1; 960], origin).unwrap();
        c.resume(48_000).unwrap();
        assert_eq!(*n.lock().unwrap(), 1, "same rate: kept");
        // The streams start again: a capture stamped earlier is accepted.
        assert!(!c.capture(&[0.1; 960], origin).unwrap().is_empty());
        c.resume(44_100).unwrap();
        assert_eq!(*n.lock().unwrap(), 2, "another rate: reset");
    }

    /// A 44.1 kHz microphone: its resampler gives a varying number of
    /// samples per chunk. The capture must still advance one frame at a
    /// time, with one render frame before each: AEC3 resets its delay
    /// estimate when a capture frame comes with no render or several (it
    /// once did every 1.6 s, and lost the echo for a second each time).
    #[test]
    fn a_44100_hz_microphone_gets_one_render_frame_per_capture_frame() {
        use std::sync::{Arc, Mutex};
        type Log = Arc<Mutex<Vec<u32>>>;
        struct Count {
            since: u32,
            log: Log,
        }
        impl EchoCanceller for Count {
            fn render(&mut self, _: &[f32]) {
                self.since += 1;
            }
            fn capture(&mut self, _: &mut [f32]) {
                self.log.lock().unwrap().push(self.since);
                self.since = 0;
            }
            fn reset(&mut self) {}
        }
        let log: Log = Arc::default();
        let origin = Instant::now();
        let at = |s: f64| origin + std::time::Duration::from_secs_f64(s);
        let mut c = EchoCleaner::new(
            Box::new(Count {
                since: 0,
                log: log.clone(),
            }),
            origin,
        );
        c.start(44_100).unwrap();
        let mut next = 0usize;
        for k in 0..1500 {
            let t = k as f64 * 0.02;
            let mut blocks = Vec::new();
            while (next as f64 / 48_000.0) < t + 0.04 {
                blocks.push(RenderBlock {
                    samples: vec![0.1; 512],
                    sample_rate: 48_000,
                    at: at(next as f64 / 48_000.0),
                    stream: 1,
                });
                next += 512;
            }
            c.push_render(&blocks).unwrap();
            c.capture(&[0.1; 882], at(t)).unwrap();
        }
        let log = log.lock().unwrap();
        assert!(log.len() > 2900, "{}", log.len());
        let odd: Vec<_> = log
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, n)| **n != 1)
            .collect();
        assert!(odd.is_empty(), "{odd:?}");
    }
}
