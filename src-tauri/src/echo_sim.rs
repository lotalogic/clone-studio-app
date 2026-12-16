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

//! Offline evidence for voice interruption on loudspeakers (AGENTS.md,
//! "Hands-free conversation"). No microphone, no speaker: the loudspeaker
//! to microphone path is simulated, and the app's own pipeline runs on it
//! (render tap blocks and capture chunks with their stamps, cs-audio's
//! `EchoCleaner`, the detector with Silero and the turn-taking's
//! confirmation, Whisper for the transcripts).
//!
//! The room: the assistant's speech leaves a 48 kHz output, goes through a
//! mildly non-linear loudspeaker (soft clipping), an unknown extra delay
//! (what timestamps miss: 20 to 120 ms), a synthetic impulse response
//! (direct path, early reflections and an exponentially decaying noise
//! tail, RT60 0.2 to 0.5 s), laptop coloration (200 Hz to 8 kHz), a clock
//! drift of 20 ppm, and reaches a 44.1 kHz microphone at -6 to -20 dB
//! relative to the user's speech (-26 dBFS), over a -60 dBFS noise floor.
//! The user (another voice, its own small room) speaks over it.
//!
//! A simulation is not a real room: it says whether the design holds, and
//! where to start tuning; the constants are in cs-agent `handsfree.rs`
//! (`OVER_ECHO`) and cs-audio `aec.rs`.
//!
//! ```sh
//! CS_ECHO_SIM_DIR=…/sim \
//! CS_ECHO_SIM_GENERATED=~/Library/Application\ Support/com.clonestudio.app/generated \
//! CS_ECHO_SIM_MODELS=~/Library/Application\ Support/com.clonestudio.app/models \
//! cargo test -p clone-studio --features cs-engine/metal echo_sim -- --ignored --nocapture
//! ```
//!
//! `CS_ECHO_SIM_DIR` holds `assistant/*.wav` and `user/*.wav`, each with its
//! text in a `.txt` next to it (made with macOS `say -o`, which plays
//! nothing); `CS_ECHO_SIM_GENERATED` (optional, read only) adds the app's own
//! generated clips as more of the assistant's speech.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cs_agent::handsfree::{Confirmation, Interruption, Moment, NORMAL, OVER_ECHO, TurnTaking};
use cs_audio::{
    Aec3, Aec3Tuning, Clip, EchoCleaner, RenderBlock, StreamResampler, VAD_SAMPLE_RATE, VadEvent,
    VadOptions, VoiceDetector,
};
use cs_engine::SileroVad;

use crate::handsfree::SileroScorer;

const OUT_RATE: u32 = 48_000;
const IN_RATE: u32 = 44_100;
/// Output callback size (frames): ~10.7 ms at 48 kHz.
const RENDER_BLOCK: usize = 512;
/// The listener's chunk: 20 ms at 44.1 kHz.
const CAPTURE_CHUNK: usize = 882;
/// How far ahead of a capture chunk's end the render is already written:
/// output buffer plus input latency, on the tight side.
const RENDER_AHEAD_SECS: f64 = 0.02;
/// From the interruption decision to silence at the speaker (the cancel,
/// `stop_playback`, one output buffer).
const STOP_LATENCY_SECS: f64 = 0.05;
/// The user's speech level at the microphone (active speech, dBFS).
const NEAR_DB: f32 = -26.0;
const NOISE_DB: f32 = -60.0;
/// What the app's 150 ms of trailing silence keeps the output open for.
const PLAYBACK_TAIL_SECS: f64 = 0.15;

// ------------------------------------------------------------ signals

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) as f64 / (1u64 << 53) as f64) as f32
    }
    fn sym(&mut self) -> f32 {
        2.0 * self.next() - 1.0
    }
}

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

/// RMS over the 10 ms frames within 30 dB of the loudest: the level of the
/// speech itself, pauses excluded.
fn active_rms(x: &[f32], rate: u32) -> f32 {
    let n = (rate / 100) as usize;
    let frames: Vec<f32> = x
        .chunks(n)
        .map(|c| c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32)
        .collect();
    let max = frames.iter().copied().fold(0.0f32, f32::max);
    let keep: Vec<f32> = frames.into_iter().filter(|p| *p > max * 1e-3).collect();
    (keep.iter().sum::<f32>() / keep.len().max(1) as f32).sqrt()
}

fn power(x: &[f32]) -> f64 {
    x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64
}

/// A second-order section (RBJ cookbook).
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
impl Biquad {
    fn new(kind: &str, f: f32, rate: u32) -> Self {
        let w = std::f32::consts::TAU * f / rate as f32;
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let (b0, b1, b2) = match kind {
            "lp" => ((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0),
            _ => ((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0),
        };
        let a0 = 1.0 + alpha;
        Self {
            b: [b0 / a0, b1 / a0, b2 / a0],
            a: [-2.0 * c / a0, (1.0 - alpha) / a0],
            z: [0.0; 2],
        }
    }
    fn run(&mut self, x: &mut [f32]) {
        for v in x {
            let y = self.b[0] * *v + self.z[0];
            self.z[0] = self.b[1] * *v - self.a[0] * y + self.z[1];
            self.z[1] = self.b[2] * *v - self.a[1] * y;
            *v = y;
        }
    }
}

/// Laptop coloration: 200 Hz to 8 kHz (two sections each side).
fn band_limit(x: &mut [f32], rate: u32) {
    for f in [
        Biquad::new("hp", 200.0, rate),
        Biquad::new("hp", 200.0, rate),
        Biquad::new("lp", 8000.0, rate),
        Biquad::new("lp", 8000.0, rate),
    ] {
        let mut f = f;
        f.run(x);
    }
}

/// Direct path after `delay`, a few early reflections, then exponentially
/// decaying noise reaching -60 dB at `rt60`, scaled so the direct and early
/// sound is `drr_db` above the reverberation (a laptop's speaker a few cm
/// from its microphone: +10 dB or more; 0 dB is a far, boomy room);
/// band-limited.
fn impulse_response(delay_secs: f32, rt60: f32, drr_db: f32, rate: u32, seed: u64) -> Vec<f32> {
    let mut rng = Rng(seed | 1);
    let d = (delay_secs * rate as f32) as usize;
    let len = d + (rt60 * rate as f32) as usize;
    let mut h = vec![0.0f32; len];
    h[d] = 1.0;
    for _ in 0..6 {
        let k = d + (rate as f32 * (0.002 + 0.02 * rng.next())) as usize;
        if k < len {
            h[k] += 0.5 * rng.sym();
        }
    }
    let direct: f32 = h.iter().map(|v| v * v).sum();
    let start = d + (0.005 * rate as f32) as usize;
    let tail: Vec<f32> = (start..len)
        .map(|k| {
            let t = (k - d) as f32 / rate as f32;
            rng.sym() * 10f32.powf(-3.0 * t / rt60)
        })
        .collect();
    let e: f32 = tail.iter().map(|v| v * v).sum();
    let g = (direct * db(-drr_db) * db(-drr_db) / e.max(1e-12)).sqrt();
    for (k, v) in tail.into_iter().enumerate() {
        h[start + k] += g * v;
    }
    band_limit(&mut h, rate);
    h
}

/// Linear convolution by FFT (overlap-add).
fn convolve(x: &[f32], h: &[f32]) -> Vec<f32> {
    use realfft::RealFftPlanner;
    let n = (2 * h.len()).next_power_of_two().max(1 << 14);
    let step = n - h.len() + 1;
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let mut hb = vec![0.0f32; n];
    hb[..h.len()].copy_from_slice(h);
    let mut hf = fwd.make_output_vec();
    fwd.process(&mut hb, &mut hf).unwrap();
    let mut out = vec![0.0f32; x.len() + h.len()];
    let mut buf = fwd.make_input_vec();
    let mut spec = fwd.make_output_vec();
    for (i, block) in x.chunks(step).enumerate() {
        buf.fill(0.0);
        buf[..block.len()].copy_from_slice(block);
        fwd.process(&mut buf, &mut spec).unwrap();
        for (s, g) in spec.iter_mut().zip(&hf) {
            *s *= *g;
        }
        inv.process(&mut spec, &mut buf).unwrap();
        let a = i * step;
        for (k, v) in buf.iter().enumerate() {
            if let Some(o) = out.get_mut(a + k) {
                *o += v / n as f32;
            }
        }
    }
    out.truncate(x.len());
    out
}

/// The capture clock runs `ppm` fast against the playback clock: input
/// sample `p` (global index, `x[0]` being `start`) is heard at output index
/// `p * (1 + ppm)`. Returns the global index of the first output sample.
fn drift(x: &[f32], start: usize, ppm: f64) -> (usize, Vec<f32>) {
    let step = 1.0 / (1.0 + ppm * 1e-6);
    let first = (start as f64 / step).ceil() as usize;
    let last = ((start + x.len()) as f64 / step) as usize;
    let out = (first..last)
        .map(|i| {
            let p = i as f64 * step - start as f64;
            let k = p.max(0.0) as usize;
            let f = (p - k as f64) as f32;
            let a = x.get(k).copied().unwrap_or(0.0);
            let b = x.get(k + 1).copied().unwrap_or(0.0);
            a + f * (b - a)
        })
        .collect();
    (first, out)
}

/// A small loudspeaker pushed a little: tanh, normalised to unit slope.
fn soft_clip(x: &mut [f32], drive: f32) {
    for v in x {
        *v = (drive * *v).tanh() / drive;
    }
}

fn load(path: &Path, rate: u32) -> Vec<f32> {
    Clip::load_wav(path)
        .and_then(|c| c.resample(rate))
        .map(|c| c.samples)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn wavs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.retain(|p| p.extension().is_some_and(|x| x == "wav"));
    v.sort();
    v
}

struct Speech {
    /// At the output rate (assistant) or the input rate (user).
    samples: Vec<f32>,
    text: String,
}

fn assistant_speech(dir: &Path, generated: Option<&Path>) -> Vec<Speech> {
    let mut out = Vec::new();
    for p in wavs(&dir.join("assistant")) {
        let text = std::fs::read_to_string(p.with_extension("txt")).unwrap_or_default();
        out.push(Speech {
            samples: load(&p, OUT_RATE),
            text,
        });
    }
    if let Some(g) = generated {
        for p in wavs(g) {
            let text = std::fs::read_to_string(p.with_extension("json"))
                .ok()
                .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
                .and_then(|v| v["text"].as_str().map(str::to_string))
                .unwrap_or_default();
            // A clip the app could not finish writing is skipped.
            let Ok(samples) = Clip::load_wav(&p)
                .and_then(|c| c.resample(OUT_RATE))
                .map(|c| c.samples)
            else {
                continue;
            };
            if samples.len() > OUT_RATE as usize {
                out.push(Speech { samples, text });
            }
        }
    }
    // The same speech level for all, as one voice would be.
    for s in &mut out {
        let g = db(-20.0) / active_rms(&s.samples, OUT_RATE).max(1e-6);
        s.samples.iter_mut().for_each(|v| *v *= g);
    }
    out
}

fn user_speech(dir: &Path) -> Vec<Speech> {
    wavs(&dir.join("user"))
        .into_iter()
        .map(|p| {
            let mut s = load(&p, IN_RATE);
            // The user's own small room: direct path dominant.
            let h = impulse_response(0.0, 0.25, 6.0, IN_RATE, 99);
            let direct: Vec<f32> = h.iter().map(|v| v * 0.4).collect();
            let mut wet = convolve(&s, &direct);
            for (w, d) in wet.iter_mut().zip(&s) {
                *w += 0.8 * d;
            }
            s = wet;
            band_limit(&mut s, IN_RATE);
            let g = db(NEAR_DB) / active_rms(&s, IN_RATE).max(1e-6);
            s.iter_mut().for_each(|v| *v *= g);
            Speech {
                samples: s,
                text: std::fs::read_to_string(p.with_extension("txt")).unwrap_or_default(),
            }
        })
        .collect()
}

// ------------------------------------------------------------ the room

#[derive(Debug, Clone, Copy)]
struct Room {
    delay_ms: f32,
    rt60: f32,
    /// Direct and early sound over reverberation, dB.
    drr_db: f32,
    /// Echo level relative to the user's speech, dB.
    echo_db: f32,
    nonlinear: bool,
    drift_ppm: f64,
}

impl Room {
    fn label(&self) -> String {
        format!(
            "echo {:>3} dB, delay {:>3} ms, RT60 {:.1} s, DRR {:>2} dB{}",
            self.echo_db,
            self.delay_ms,
            self.rt60,
            self.drr_db,
            if self.nonlinear { ", clip" } else { "" }
        )
    }
}

/// A stretch of conversation: the assistant's clips back to back, the user
/// speaking over some of them.
struct Session {
    /// What the app plays, at the output rate; zeros between clips.
    render: Vec<f32>,
    /// Output open (clip start, clip end + tail), in render samples.
    spans: Vec<(usize, usize)>,
    /// Text of each span's clip.
    span_text: Vec<String>,
    /// The user's speech at the microphone, at the input rate.
    user: Vec<f32>,
    /// User events: (onset at the microphone in input samples, index into
    /// the user clips, span index it overlaps).
    events: Vec<(usize, usize, usize)>,
}

/// The loudspeaker path for one clip, `render[a..b]` (output rate, `a` a
/// multiple of 160: 160 samples at 48 kHz are exactly 147 at 44.1 kHz), to
/// the microphone (input rate), before level scaling. Returns where it
/// starts at the microphone and the samples. Computed clip by clip so an
/// interrupted clip's echo can be replaced by the echo of what it did play.
fn clip_echo(render: &[f32], a: usize, b: usize, room: &Room, h: &[f32]) -> (usize, Vec<f32>) {
    let mut r = render[a..b].to_vec();
    r.extend(std::iter::repeat_n(0.0, (OUT_RATE / 10) as usize));
    if room.nonlinear {
        // About 1.5 dB of compression at the speech's peaks (-6 dBFS).
        soft_clip(&mut r, 1.5);
    }
    let r = Clip::new(r, OUT_RATE).resample(IN_RATE).unwrap().samples;
    let (start, r) = drift(&r, a / 160 * 147, room.drift_ppm);
    let mut padded = r;
    padded.extend(std::iter::repeat_n(0.0, h.len()));
    (start, convolve(&padded, h))
}

fn add_at(dst: &mut Vec<f32>, start: usize, src: &[f32], gain: f32) {
    if dst.len() < start + src.len() {
        dst.resize(start + src.len(), 0.0);
    }
    for (d, v) in dst[start..].iter_mut().zip(src) {
        *d += gain * v;
    }
}

// ------------------------------------------------------------ the pipeline

/// The app's tuning, or `CS_ECHO_SIM_TUNING=blocks,tail` to try another.
fn tuning() -> Aec3Tuning {
    std::env::var("CS_ECHO_SIM_TUNING")
        .ok()
        .and_then(|v| {
            let (b, t) = v.split_once(',')?;
            Some(Aec3Tuning {
                filter_blocks: b.trim().parse().ok()?,
                tail: t.trim().parse().ok()?,
            })
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Variant {
    /// No echo cancellation (what barge-in on loudspeakers was before).
    Raw(Confirmation),
    Aec(Confirmation),
}

impl Variant {
    fn label(&self) -> String {
        let (name, c) = match self {
            Self::Raw(c) => ("no AEC", c),
            Self::Aec(c) => ("AEC   ", c),
        };
        format!(
            "{name} start {:.2} confirm {:.2} min {:.2} s",
            c.start_threshold, c.confirm_threshold, c.min_speech_secs
        )
    }
}

#[derive(Debug, Default)]
struct RunResult {
    /// Times (s) speech was confirmed while the output was open.
    starts_playing: Vec<f64>,
    /// All confirmations.
    starts: Vec<f64>,
    utterances: Vec<cs_audio::Utterance>,
    /// Echo power at the microphone (16 kHz) and after the canceller,
    /// summed over the open output, echo only.
    echo_in: f64,
    echo_out: f64,
    /// Seconds spent in the canceller (render + capture), and audio seconds.
    aec_secs: f64,
    audio_secs: f64,
    /// Interruptions: (time, span).
    interrupted: Vec<(f64, usize)>,
}

/// Runs the app's listener pipeline over a session. With `interrupt`, a
/// confirmation while a clip plays stops that clip `STOP_LATENCY_SECS`
/// later, as the app does (its echo stops too).
#[allow(clippy::too_many_arguments)]
fn run(
    s: &Session,
    room: &Room,
    variant: Variant,
    silero: &Path,
    interrupt: bool,
    echo_only: bool,
    seed: u64,
) -> RunResult {
    let h = impulse_response(
        room.delay_ms / 1000.0,
        room.rt60,
        room.drr_db,
        IN_RATE,
        seed,
    );
    let mut echo = Vec::new();
    let mut clip_echoes = Vec::new();
    for &(a, b) in &s.spans {
        let (start, e) = clip_echo(&s.render, a, b, room, &h);
        add_at(&mut echo, start, &e, 1.0);
        clip_echoes.push((start, e));
    }
    // Scale: the echo's speech level relative to the user's.
    let g = db(NEAR_DB + room.echo_db) / active_rms(&echo, IN_RATE).max(1e-9);
    echo.iter_mut().for_each(|v| *v *= g);
    let n = echo.len().max(s.user.len()).max(s.render.len() * 147 / 160);
    echo.resize(n, 0.0);
    echo.resize(n, 0.0);
    let mut noise = Rng(seed ^ 0xABCD);
    let noise_amp = db(NOISE_DB) * 3f32.sqrt();
    let mut render = s.render.clone();
    let mut spans = s.spans.clone();

    let origin = Instant::now();
    let at = |secs: f64| origin + Duration::from_secs_f64(secs.max(0.0));
    let mut cleaner = EchoCleaner::new(Box::new(Aec3::with_tuning(tuning())), origin);
    cleaner.start(IN_RATE).unwrap();
    let mut plain = StreamResampler::new(IN_RATE, VAD_SAMPLE_RATE).unwrap();
    let mut echo_rs = StreamResampler::new(IN_RATE, VAD_SAMPLE_RATE).unwrap();
    let mut scorer = SileroScorer::new(SileroVad::load(silero).unwrap());
    let mut detector = VoiceDetector::new(VadOptions::default());
    let mut turns = TurnTaking::new(Interruption::Speakers);
    let mut next_block = 0usize;
    let mut res = RunResult::default();
    let mut blocks = Vec::new();

    let span_at =
        |spans: &[(usize, usize)], i: usize| spans.iter().position(|&(a, b)| i >= a && i < b);
    for k in 0..n / CAPTURE_CHUNK {
        let a = k * CAPTURE_CHUNK;
        let t0 = a as f64 / f64::from(IN_RATE);
        let t_end = t0 + CAPTURE_CHUNK as f64 / f64::from(IN_RATE);
        // Render written by now, while the output is open.
        blocks.clear();
        while (next_block as f64 / f64::from(OUT_RATE)) < t_end + RENDER_AHEAD_SECS
            && next_block < render.len()
        {
            if let Some(si) = span_at(&spans, next_block) {
                let e = (next_block + RENDER_BLOCK).min(render.len());
                blocks.push(RenderBlock {
                    samples: render[next_block..e].to_vec(),
                    sample_rate: OUT_RATE,
                    at: at(next_block as f64 / f64::from(OUT_RATE)),
                    // One playback per clip, as the app plays each sentence.
                    stream: si as u64,
                });
            }
            next_block += RENDER_BLOCK;
        }
        let mic: Vec<f32> = (a..a + CAPTURE_CHUNK)
            .map(|i| echo[i] + s.user.get(i).copied().unwrap_or(0.0) + noise_amp * noise.sym())
            .collect();
        let pcm = match variant {
            Variant::Aec(_) => {
                let started = Instant::now();
                cleaner.push_render(&blocks).unwrap();
                let out = cleaner.capture(&mic, at(t0)).unwrap();
                res.aec_secs += started.elapsed().as_secs_f64();
                out
            }
            Variant::Raw(_) => plain.push(&mic).unwrap(),
        };
        res.audio_secs += CAPTURE_CHUNK as f64 / f64::from(IN_RATE);
        let r_idx = (t0 * f64::from(OUT_RATE)) as usize;
        let playing = span_at(&spans, r_idx).is_some();
        if echo_only && matches!(variant, Variant::Aec(_)) {
            let e16 = echo_rs.push(&echo[a..a + CAPTURE_CHUNK]).unwrap();
            if playing {
                res.echo_in += power(&e16) * e16.len() as f64;
                res.echo_out += power(&pcm) * pcm.len() as f64;
            }
        }
        let ear = turns.ear(Moment {
            now: Duration::from_secs_f64(t0),
            turn_audible: true,
            playing,
        });
        let c = match variant {
            // The variant's confirmation over the echo, the normal one at rest.
            Variant::Aec(c) | Variant::Raw(c) if ear != cs_agent::handsfree::Ear::Hearing => c,
            _ => NORMAL,
        };
        detector.set_confirmation(c.start_threshold, c.confirm_threshold, c.min_speech_secs);
        for ev in detector.feed(&pcm, &mut scorer) {
            match ev {
                VadEvent::SpeechStarted => {
                    res.starts.push(t_end);
                    if playing {
                        res.starts_playing.push(t_end);
                    }
                    if interrupt && let Some(si) = span_at(&spans, r_idx) {
                        // Stop the clip: its render ends, and so does what
                        // it would have sent to the room.
                        let stop = ((t_end + STOP_LATENCY_SECS) * f64::from(OUT_RATE)) as usize;
                        let (sa, sb) = spans[si];
                        let stop = stop.clamp(sa, sb);
                        let (start, full) = &clip_echoes[si];
                        add_at(&mut echo, *start, full, -g);
                        render[stop..sb].fill(0.0);
                        let (start, played) = clip_echo(&render, sa, sb, room, &h);
                        add_at(&mut echo, start, &played, g);
                        spans[si] = (sa, stop);
                        res.interrupted.push((t_end, si));
                    }
                }
                VadEvent::Utterance(u) => res.utterances.push(u),
                VadEvent::Discarded { .. } => {}
            }
        }
    }
    res
}

// ------------------------------------------------------------ scoring

fn words(t: &str) -> Vec<String> {
    cs_engine::stt::junk::normalise(t)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Word error rate of `hyp` against `reference`.
fn wer(reference: &str, hyp: &str) -> f64 {
    let r = words(reference);
    let h = words(hyp);
    let mut d: Vec<usize> = (0..=h.len()).collect();
    for i in 1..=r.len() {
        let mut prev = d[0];
        d[0] = i;
        for j in 1..=h.len() {
            let cur = d[j];
            d[j] = if r[i - 1] == h[j - 1] {
                prev
            } else {
                1 + prev.min(d[j]).min(d[j - 1])
            };
            prev = cur;
        }
    }
    d[h.len()] as f64 / r.len().max(1) as f64
}

/// Words of the assistant's text in the transcript that the user did not
/// say (longer than 3 letters, so "de", "la" do not count).
fn leaked(transcript: &str, user: &str, assistant: &str) -> Vec<String> {
    let u = words(user);
    let a = words(assistant);
    words(transcript)
        .into_iter()
        .filter(|w| w.len() > 3 && !u.contains(w) && a.contains(w))
        .collect()
}

fn speech_onset(x: &[f32], rate: u32) -> usize {
    let n = (rate / 100) as usize;
    let p: Vec<f32> = x
        .chunks(n)
        .map(|c| c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32)
        .collect();
    let max = p.iter().copied().fold(0.0f32, f32::max);
    p.iter().position(|v| *v > max * 0.01).unwrap_or(0) * n
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var(var)
        .ok()
        .map(|v| PathBuf::from(v.replacen('~', &std::env::var("HOME").unwrap_or_default(), 1)))
}

#[test]
#[ignore]
fn echo_sim() {
    let dir = env_path("CS_ECHO_SIM_DIR").expect("CS_ECHO_SIM_DIR");
    let generated = env_path("CS_ECHO_SIM_GENERATED");
    let models = env_path("CS_ECHO_SIM_MODELS").expect("CS_ECHO_SIM_MODELS");
    let silero = models.join("vad").join("ggml-silero-v6.2.0.bin");
    let assistant = assistant_speech(&dir, generated.as_deref());
    let users = user_speech(&dir);
    assert!(!assistant.is_empty() && !users.is_empty());
    let total: f64 = assistant
        .iter()
        .map(|s| s.samples.len() as f64 / f64::from(OUT_RATE))
        .sum();
    println!(
        "assistant: {} clips, {total:.0} s; user: {} clips",
        assistant.len(),
        users.len()
    );
    let only = std::env::var("CS_ECHO_SIM_ONLY").unwrap_or_default();

    let strict = |s: f32, c: f32, m: f32| Confirmation {
        start_threshold: s,
        confirm_threshold: c,
        min_speech_secs: m,
    };
    let all = [
        Variant::Raw(NORMAL),
        Variant::Raw(OVER_ECHO),
        Variant::Aec(NORMAL),
        Variant::Aec(OVER_ECHO),
        Variant::Aec(strict(0.6, 0.5, 0.35)),
        Variant::Aec(strict(0.7, 0.6, 0.4)),
    ];
    // `CS_ECHO_SIM_VARIANTS=2,4`: only those (indexes into `all`).
    let variants: Vec<Variant> = match std::env::var("CS_ECHO_SIM_VARIANTS") {
        Ok(v) => v
            .split(',')
            .filter_map(|i| all.get(i.trim().parse::<usize>().ok()?).copied())
            .collect(),
        Err(_) => all.to_vec(),
    };
    println!("tuning: {:?}", tuning());
    let rooms_a: Vec<Room> = {
        let mut v = Vec::new();
        for echo_db in [0.0, -6.0, -12.0, -20.0] {
            for delay_ms in [20.0, 60.0, 120.0] {
                for (rt60, drr_db, nonlinear) in
                    [(0.2, 10.0, false), (0.5, 10.0, true), (0.5, 0.0, true)]
                {
                    v.push(Room {
                        delay_ms,
                        rt60,
                        drr_db,
                        echo_db,
                        nonlinear,
                        drift_ppm: 20.0,
                    });
                }
            }
        }
        // `CS_ECHO_SIM_ROOMS=ideal`: a pure delayed echo, no reverberation,
        // distortion or drift, to check the pipeline itself.
        if std::env::var("CS_ECHO_SIM_ROOMS").is_ok_and(|v| v == "ideal") {
            v = vec![Room {
                delay_ms: 20.0,
                rt60: 0.05,
                drr_db: 40.0,
                echo_db: -6.0,
                nonlinear: false,
                drift_ppm: 0.0,
            }];
        }
        v
    };

    // (a) Echo only: the assistant's clips back to back, nobody else.
    if only.is_empty() || only.contains('a') {
        let mut render = Vec::new();
        let mut spans = Vec::new();
        let mut span_text = Vec::new();
        let gap = (0.6 * OUT_RATE as f32) as usize;
        render.extend(std::iter::repeat_n(0.0, gap));
        for s in &assistant {
            render.resize(render.len().div_ceil(160) * 160, 0.0);
            let a = render.len();
            render.extend_from_slice(&s.samples);
            let b = render.len() + (PLAYBACK_TAIL_SECS * f64::from(OUT_RATE)) as usize;
            spans.push((a, b));
            span_text.push(s.text.clone());
            render.extend(std::iter::repeat_n(0.0, gap));
        }
        let session = Session {
            user: vec![],
            events: vec![],
            render,
            spans,
            span_text,
        };
        let minutes = session.render.len() as f64 / f64::from(OUT_RATE) / 60.0;
        println!(
            "\n(a) echo only, {minutes:.1} min per room, false interruptions (count; first 10 s of the session)"
        );
        for &v in &variants {
            let mut total = 0;
            let mut early = 0;
            let mut worst = String::new();
            let mut erle = Vec::new();
            let mut aec = (0.0, 0.0);
            for (i, room) in rooms_a.iter().enumerate() {
                let r = run(&session, room, v, &silero, false, true, 7 + i as u64);
                total += r.starts_playing.len();
                early += r.starts_playing.iter().filter(|t| **t < 10.0).count();
                if !r.starts_playing.is_empty() {
                    // When, and how far into its clip (s).
                    let into = |t: f64| {
                        let i = (t * f64::from(OUT_RATE)) as usize;
                        session
                            .spans
                            .iter()
                            .find(|&&(a, b)| i >= a && i < b)
                            .map_or(-1.0, |&(a, _)| t - a as f64 / f64::from(OUT_RATE))
                    };
                    worst.push_str(&format!(
                        "\n      {}: {} at {:?}",
                        room.label(),
                        r.starts_playing.len(),
                        r.starts_playing
                            .iter()
                            .map(|t| ((t * 10.0).round() / 10.0, (into(*t) * 10.0).round() / 10.0))
                            .collect::<Vec<_>>()
                    ));
                }
                if r.echo_out > 0.0 {
                    erle.push((room.label(), 10.0 * (r.echo_in / r.echo_out).log10()));
                }
                aec.0 += r.aec_secs;
                aec.1 += r.audio_secs;
            }
            let rate = total as f64 / (minutes * rooms_a.len() as f64);
            println!(
                "  {}: {total} in {:.0} min ({rate:.2}/min; {early} in the first 10 s){worst}",
                v.label(),
                minutes * rooms_a.len() as f64
            );
            if matches!(v, Variant::Aec(c) if c == OVER_ECHO) {
                println!("    ERLE over the open output, by room:");
                for (l, e) in &erle {
                    println!("      {l}: {e:.1} dB");
                }
                println!(
                    "    canceller CPU: {:.3} s per s of audio (debug build of the test, sonora at opt-level 3)",
                    aec.0 / aec.1
                );
            }
        }
    }

    // (b) and (d): the user speaks over the assistant, at a random moment.
    let transcriber = cs_engine::Transcriber::new(&models);
    transcriber.restore(None);
    if only.is_empty() || only.contains('b') {
        let mut rng = Rng(12345);
        // Each event: a clip the assistant has been saying (the canceller
        // is warm), then the one the user cuts.
        let long: Vec<&Speech> = assistant
            .iter()
            .filter(|s| s.samples.len() > 5 * OUT_RATE as usize)
            .collect();
        let mut render = Vec::new();
        let mut spans = Vec::new();
        let mut span_text = Vec::new();
        let mut user = Vec::new();
        let mut events = Vec::new();
        fn push_clip(
            render: &mut Vec<f32>,
            spans: &mut Vec<(usize, usize)>,
            span_text: &mut Vec<String>,
            s: &Speech,
        ) {
            render.resize(render.len().div_ceil(160) * 160, 0.0);
            let a = render.len();
            render.extend_from_slice(&s.samples);
            let b = render.len() + (PLAYBACK_TAIL_SECS * f64::from(OUT_RATE)) as usize;
            spans.push((a, b));
            span_text.push(s.text.clone());
            render.extend(std::iter::repeat_n(0.0, (0.5 * OUT_RATE as f32) as usize));
        }
        for round in 0..2 {
            for (ui, u) in users.iter().enumerate() {
                let warm = long[(ui + round) % long.len()];
                let cut = long[(ui + round + 3) % long.len()];
                push_clip(&mut render, &mut spans, &mut span_text, warm);
                push_clip(&mut render, &mut spans, &mut span_text, cut);
                let a = spans.last().map_or(0, |s| s.0);
                let clip_secs = cut.samples.len() as f32 / OUT_RATE as f32;
                let offset = 1.0 + (clip_secs - 3.5).max(0.5) * rng.next();
                let start_in = ((a as f32 / OUT_RATE as f32 + offset) * IN_RATE as f32) as usize;
                if user.len() < start_in + u.samples.len() {
                    user.resize(start_in + u.samples.len(), 0.0);
                }
                for (k, v) in u.samples.iter().enumerate() {
                    user[start_in + k] += v;
                }
                events.push((
                    start_in + speech_onset(&u.samples, IN_RATE),
                    ui,
                    spans.len() - 1,
                ));
                // Room for the rest of the user's words after the stop.
                let need = ((start_in + u.samples.len()) as f64 / f64::from(IN_RATE) + 2.0)
                    * f64::from(OUT_RATE);
                if (render.len() as f64) < need {
                    render.resize(need as usize, 0.0);
                }
            }
        }
        render.resize(render.len() + 2 * OUT_RATE as usize, 0.0);
        let session = Session {
            render,
            spans,
            span_text,
            user,
            events,
        };
        let rooms_b: Vec<Room> = rooms_a
            .iter()
            .copied()
            .filter(|r| r.delay_ms != 60.0)
            .collect();
        println!(
            "\n(b) double talk: {} interruptions per room, {} rooms",
            session.events.len(),
            rooms_b.len()
        );
        for v in variants.iter().filter(|v| matches!(v, Variant::Aec(_))) {
            let mut detected = 0usize;
            let mut delays = Vec::new();
            let mut false_int = 0usize;
            let mut wers = Vec::new();
            let mut leaks = 0usize;
            let mut leak_words = Vec::new();
            let mut total = 0usize;
            let mut by_level = std::collections::BTreeMap::<i32, (usize, usize)>::new();
            let mut by_word = std::collections::BTreeMap::<usize, (usize, usize)>::new();
            let transcribe = *v == Variant::Aec(OVER_ECHO);
            for (i, room) in rooms_b.iter().enumerate() {
                let r = run(&session, room, *v, &silero, true, false, 100 + i as u64);
                let level = room.echo_db as i32;
                for &(onset, ui, si) in &session.events {
                    total += 1;
                    by_level.entry(level).or_insert((0, 0)).1 += 1;
                    let t_on = onset as f64 / f64::from(IN_RATE);
                    by_word.entry(ui).or_insert((0, 0)).1 += 1;
                    let hit = r
                        .starts
                        .iter()
                        .find(|t| **t >= t_on - 0.3 && **t <= t_on + 2.0);
                    if let Some(t) = hit {
                        detected += 1;
                        by_level.entry(level).or_insert((0, 0)).0 += 1;
                        by_word.entry(ui).or_insert((0, 0)).0 += 1;
                        delays.push(t - t_on);
                    }
                    if transcribe {
                        // The utterance that holds the user's onset (16 kHz
                        // positions), pre-roll included.
                        let on16 = (t_on * f64::from(VAD_SAMPLE_RATE)) as u64;
                        let u = r.utterances.iter().find(|u| {
                            u.start_sample <= on16 + 3200
                                && u.start_sample + u.samples.len() as u64 > on16
                        });
                        let text = u
                            .and_then(|u| transcriber.transcribe(&u.samples, Some("fr")).ok())
                            .map(|t| t.text)
                            .unwrap_or_default();
                        wers.push(wer(&users[ui].text, &text));
                        let l = leaked(&text, &users[ui].text, &session.span_text[si]);
                        if !l.is_empty() {
                            leaks += 1;
                            leak_words.push(format!("{:?} in {text:?}", l));
                        }
                        if i == 0 {
                            println!(
                                "      [{}] {:?} -> {:?}",
                                room.label(),
                                users[ui].text,
                                text
                            );
                        }
                    }
                }
                // Confirmations not near any user onset: false interruptions.
                false_int += r
                    .starts
                    .iter()
                    .filter(|t| {
                        !session.events.iter().any(|&(o, _, _)| {
                            let on = o as f64 / f64::from(IN_RATE);
                            **t >= on - 0.3 && **t <= on + 4.0
                        })
                    })
                    .count();
            }
            delays.sort_by(f64::total_cmp);
            let pct = |q: f64| {
                delays
                    .get(((delays.len() as f64 - 1.0) * q).round() as usize)
                    .copied()
                    .unwrap_or(f64::NAN)
            };
            println!(
                "  {}: detected {detected}/{total}, delay from onset median {:.2} s, p90 {:.2} s, max {:.2} s; false {false_int}",
                v.label(),
                pct(0.5),
                pct(0.9),
                pct(1.0)
            );
            println!("    detected by echo level (dB): {by_level:?}");
            println!(
                "    detected by utterance: {:?}",
                by_word
                    .iter()
                    .map(|(u, d)| (users[*u].text.chars().take(18).collect::<String>(), *d))
                    .collect::<Vec<_>>()
            );
            if transcribe {
                let mean = wers.iter().sum::<f64>() / wers.len().max(1) as f64;
                println!(
                    "    (d) interrupting utterances: mean WER {:.2}; assistant words leaked in {leaks}/{}",
                    mean,
                    wers.len()
                );
                for l in leak_words.iter().take(10) {
                    println!("      leak: {l}");
                }
            }
        }
    }

    // (c) The user alone: no playback, through the canceller or not.
    if only.is_empty() || only.contains('c') {
        println!("\n(c) user alone, WER through the canceller vs without");
        let mut w_raw = Vec::new();
        let mut w_aec = Vec::new();
        let mut w_shift = Vec::new();
        let mut delta_db = Vec::new();
        for (i, u) in users.iter().enumerate() {
            let mut noise = Rng(500 + i as u64);
            let mut mic = vec![0.0f32; (0.5 * IN_RATE as f32) as usize];
            mic.extend_from_slice(&u.samples);
            mic.extend(std::iter::repeat_n(0.0, IN_RATE as usize));
            let amp = db(NOISE_DB) * 3f32.sqrt();
            mic.iter_mut().for_each(|v| *v += amp * noise.sym());
            let origin = Instant::now();
            let mut cleaner = EchoCleaner::aec3(origin);
            cleaner.start(IN_RATE).unwrap();
            let mut plain = StreamResampler::new(IN_RATE, VAD_SAMPLE_RATE).unwrap();
            let mut a = Vec::new();
            let mut p = Vec::new();
            for (k, c) in mic.chunks(CAPTURE_CHUNK).enumerate() {
                let t = (k * CAPTURE_CHUNK) as f64 / f64::from(IN_RATE);
                a.extend(
                    cleaner
                        .capture(c, origin + Duration::from_secs_f64(t))
                        .unwrap(),
                );
                p.extend(plain.push(c).unwrap());
            }
            let n = a.len().min(p.len());
            delta_db.push(10.0 * (power(&a[..n]) / power(&p[..n])).log10());
            if let Some(d) = env_path("CS_ECHO_SIM_DUMP") {
                Clip::new(a.clone(), VAD_SAMPLE_RATE)
                    .save_wav(d.join(format!("c{i}-aec.wav")))
                    .unwrap();
                Clip::new(p.clone(), VAD_SAMPLE_RATE)
                    .save_wav(d.join(format!("c{i}-raw.wav")))
                    .unwrap();
            }
            let tr = |s: &[f32]| {
                transcriber
                    .transcribe(s, Some("fr"))
                    .map(|t| t.text)
                    .unwrap_or_default()
            };
            let (ta, tp) = (tr(&a), tr(&p));
            // The canceller delays by 128 samples (AEC3's blocks): the raw
            // take shifted as much says how much of a difference is
            // Whisper's own sensitivity to where the audio starts.
            let mut shifted = vec![0.0f32; 128];
            shifted.extend_from_slice(&p);
            let ts = tr(&shifted);
            w_aec.push(wer(&u.text, &ta));
            w_raw.push(wer(&u.text, &tp));
            w_shift.push(wer(&u.text, &ts));
            println!(
                "      {:?}: raw {tp:?} | raw +8 ms {ts:?} | aec {ta:?}",
                u.text
            );
        }
        let m = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        println!(
            "  mean WER raw {:.3}, raw shifted 8 ms {:.3}, through the canceller {:.3}; level change {:.2} dB on average",
            m(&w_raw),
            m(&w_shift),
            m(&w_aec),
            m(&delta_db)
        );
    }
}
