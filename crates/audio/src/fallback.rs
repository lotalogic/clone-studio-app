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

//! A chosen device that stops working: detection and the fallback to the
//! system default, as pure state machines fed by their caller (no device,
//! no clock of their own), plus a short probe of an input device.
//!
//! Two parts:
//! - [`InputHealth`] watches the capture a listener receives: no callbacks
//!   at all, or nothing but digital silence, for a bounded time;
//! - [`Fallback`] decides, per device kind, when to leave the chosen device
//!   for the system default and when to come back to it, from periodic
//!   observations (is the chosen device listed, which device is the default,
//!   what [`InputHealth`] says).
//!
//! The user's choice is never rewritten here: a fallback is a state of the
//! session, and the caller resolves "the chosen device, unless fallen back".
//!
//! Nothing looks at device names: a device is its id.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};

use crate::device::{Direction, resolve};
use crate::error::{AudioError, Result};

/// A chunk whose peak is at or under this is digital silence: 2^-20,
/// about -120 dBFS. Below the last bit of a 16-bit converter (2^-15,
/// -90 dBFS) by 30 dB, and below the thermal noise of any analogue
/// microphone chain, 24-bit converters included (their noise floor sits
/// around -100 to -110 dBFS, several of their last bits): a working
/// microphone in a quiet room never produces 20 ms this clean. What does is
/// a stream fed zeros by the system (a Bluetooth link gone idle, a device
/// powered off under an open stream, a microphone muted in hardware).
pub const DIGITAL_SILENCE_PEAK: f32 = 1.0 / (1u32 << 20) as f32;

/// Nothing but digital silence this long on a device that is not the system
/// default: the device is taken as dead. Long, because some headsets gate
/// their microphone to zeros while nobody speaks (noise suppression in the
/// headset): 20 s of a quiet room on such a device are possible, which is
/// why the rule also needs the system default to be another device (the
/// system moved away from it: macOS does when a Bluetooth headset drops).
pub const SILENT_SECS: f64 = 20.0;

/// No capture callback at all this long while the listener is attached: a
/// working stream calls back every 10 to 40 ms, so 3 s is 75 periods or
/// more, beyond any scheduling hiccup.
pub const NO_AUDIO_SECS: f64 = 3.0;

/// Consecutive observations where the chosen device is missing from the
/// system's list before it is taken as gone: one listing can miss a device
/// while a Bluetooth link renegotiates (one poll is about 2 s).
pub const GONE_OBSERVATIONS: u32 = 2;

/// The chosen device must be listed this long, without a gap, before a
/// return is tried: a Bluetooth headset coming back lists, drops and lists
/// again within a few seconds while it reconnects.
pub const RETURN_STABLE_SECS: f64 = 5.0;

/// While fallen back from a device that is still listed (silent, no
/// audio), or after a probe that failed, the next probe waits this long.
/// Probing opens the device's microphone for a moment, which on a Bluetooth
/// headset switches it to its call profile: not something to do often.
pub const PROBE_EVERY_SECS: f64 = 60.0;

/// How long a probe listens.
pub const PROBE_SECS: f64 = 1.5;

/// Automatic switches (a fallback, a return, following the default) counted
/// over [`SWITCH_WINDOW_SECS`]; at the bound no return is tried until the
/// window has room again. A fallback is never held back by it (staying on a
/// dead device is worse than one more switch), so a device that flaps can
/// cause at most two fallbacks and two returns per minute.
pub const MAX_SWITCHES: usize = 4;
pub const SWITCH_WINDOW_SECS: f64 = 60.0;

/// Why the chosen device is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackWhy {
    /// Not in the system's list any more.
    Gone,
    /// Its stream reported a fatal error, or could not open.
    Failed,
    /// Its stream delivered no callback for [`NO_AUDIO_SECS`].
    NoAudio,
    /// Its stream delivered only digital silence for [`SILENT_SECS`].
    Silent,
}

impl FallbackWhy {
    pub fn as_str(self) -> &'static str {
        match self {
            FallbackWhy::Gone => "gone",
            FallbackWhy::Failed => "failed",
            FallbackWhy::NoAudio => "no-audio",
            FallbackWhy::Silent => "silent",
        }
    }
}

/// What [`InputHealth`] found wrong with the device listened to.
#[derive(Debug, Clone, PartialEq)]
pub struct Dead {
    pub why: FallbackWhy,
    /// The device listened to.
    pub device: String,
    /// How long it has been so.
    pub secs: f64,
    /// Chunks received since the listener attached.
    pub chunks: u64,
}

/// The health of one capture stream, fed by the listener with every chunk
/// it receives. Checks only while attached: a suspended listener (a
/// recording has the microphone) or a stopped one (the user's pause) is not
/// judged.
#[derive(Debug, Default, Clone)]
pub struct InputHealth {
    device: Option<String>,
    attached_at: Option<Instant>,
    last_chunk: Option<Instant>,
    /// Start of the current run of digital-silence chunks.
    silent_since: Option<Instant>,
    chunks: u64,
}

impl InputHealth {
    pub fn new() -> Self {
        Self::default()
    }

    /// Samples start flowing from `device` (a listener's `Started`).
    pub fn attached(&mut self, now: Instant, device: &str) {
        *self = Self {
            device: Some(device.to_string()),
            attached_at: Some(now),
            ..Self::default()
        };
    }

    /// Nothing is expected (suspended for a recording, or stopped).
    pub fn detached(&mut self) {
        *self = Self::default();
    }

    /// The device listened to, while attached.
    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    /// One chunk of samples, received at `now`.
    pub fn chunk(&mut self, now: Instant, samples: &[f32]) {
        if self.device.is_none() {
            return;
        }
        self.chunks += 1;
        self.last_chunk = Some(now);
        let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        // NaN is not silence: `>` is false for it, so test the silence side.
        if peak <= DIGITAL_SILENCE_PEAK {
            self.silent_since.get_or_insert(now);
        } else {
            self.silent_since = None;
        }
    }

    /// What is wrong with the stream at `now`, if anything.
    pub fn verdict(&self, now: Instant) -> Option<Dead> {
        let device = self.device.clone()?;
        let since_audio = self.last_chunk.or(self.attached_at)?;
        let quiet_for = now.saturating_duration_since(since_audio).as_secs_f64();
        if quiet_for >= NO_AUDIO_SECS {
            return Some(Dead {
                why: FallbackWhy::NoAudio,
                device,
                secs: quiet_for,
                chunks: self.chunks,
            });
        }
        let silent_for = self
            .silent_since
            .map(|s| now.saturating_duration_since(s).as_secs_f64())?;
        (silent_for >= SILENT_SECS).then_some(Dead {
            why: FallbackWhy::Silent,
            device,
            secs: silent_for,
            chunks: self.chunks,
        })
    }
}

/// One periodic look at the devices of a kind.
#[derive(Debug, Clone, Copy)]
pub struct Observation<'a> {
    /// The user's choice (`None`: follow the system default).
    pub chosen: Option<&'a str>,
    /// The chosen device is in the system's list.
    pub present: bool,
    /// The system default's id now, if known.
    pub default_id: Option<&'a str>,
    /// What [`InputHealth`] says of the device listened to (inputs only).
    pub dead: Option<&'a Dead>,
}

/// What the caller should do after an observation.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Nothing,
    /// Leave the chosen device: use the system default now.
    FallBack(FallbackWhy),
    /// Open the chosen device for [`PROBE_SECS`] and report with
    /// [`Fallback::probed`].
    Probe(String),
    /// Use the chosen device again.
    Return,
    /// No device chosen, and the stream opened on what was the default is
    /// dead while the default is now another device: open again (on the
    /// default of now).
    FollowDefault,
    /// The switch bound is reached: no return is tried for now (said once
    /// per window, for the log).
    Bounded,
    /// The chosen input delivers only digital silence, but the system
    /// default never was that device this session, so the system did not
    /// move away from it: kept (a microphone muted by its own button looks
    /// the same, and listening through another one would not respect the
    /// mute). Said once per run of silence, for the log.
    SilentKept,
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    OnChosen,
    FellBack {
        chosen: String,
        why: FallbackWhy,
        since: Instant,
        /// Listed without a gap since then.
        present_since: Option<Instant>,
        next_probe: Instant,
        probing: bool,
    },
}

/// The fallback of one device kind. See the module's doc.
#[derive(Debug, Clone)]
pub struct Fallback {
    can_probe: bool,
    state: State,
    absent: u32,
    switches: VecDeque<Instant>,
    bound_said: bool,
    /// The chosen device was the system default at a look this session:
    /// the system moving the default away from it is what tells a dead
    /// device from a muted one.
    was_default: Option<String>,
    silent_said: bool,
}

impl Fallback {
    /// For an input (`can_probe`: a return is checked by listening first)
    /// or an output (a return follows the device's presence alone).
    pub fn new(can_probe: bool) -> Self {
        Self {
            can_probe,
            state: State::OnChosen,
            absent: 0,
            switches: VecDeque::new(),
            bound_said: false,
            was_default: None,
            silent_said: false,
        }
    }

    /// Why the chosen device is not used now, if it is not.
    pub fn fallen_back(&self) -> Option<FallbackWhy> {
        match &self.state {
            State::OnChosen => None,
            State::FellBack { why, .. } => Some(*why),
        }
    }

    /// The chosen device that was left, while fallen back.
    pub fn left(&self) -> Option<&str> {
        match &self.state {
            State::OnChosen => None,
            State::FellBack { chosen, .. } => Some(chosen),
        }
    }

    /// The device to use: `chosen`, unless fallen back from it (`None`:
    /// the system default).
    pub fn effective<'a>(&self, chosen: Option<&'a str>) -> Option<&'a str> {
        match (&self.state, chosen) {
            (State::FellBack { chosen: left, .. }, Some(c)) if left == c => None,
            _ => chosen,
        }
    }

    /// The user chose a device (the same one again included): any fallback
    /// ends, the next observation judges the choice afresh.
    pub fn user_chose(&mut self) {
        self.state = State::OnChosen;
        self.absent = 0;
        self.bound_said = false;
    }

    /// Switches in the window ending at `now`.
    fn recent(&mut self, now: Instant) -> usize {
        let window = Duration::from_secs_f64(SWITCH_WINDOW_SECS);
        while self
            .switches
            .front()
            .is_some_and(|&t| now.saturating_duration_since(t) >= window)
        {
            self.switches.pop_front();
        }
        self.switches.len()
    }

    fn record(&mut self, now: Instant) {
        self.recent(now);
        self.switches.push_back(now);
    }

    fn may_switch(&mut self, now: Instant) -> bool {
        let ok = self.recent(now) < MAX_SWITCHES;
        if ok {
            self.bound_said = false;
        }
        ok
    }

    fn bounded(&mut self) -> Action {
        if self.bound_said {
            Action::Nothing
        } else {
            self.bound_said = true;
            Action::Bounded
        }
    }

    fn fall_back(&mut self, now: Instant, chosen: &str, why: FallbackWhy) -> Action {
        self.record(now);
        let still_listed = matches!(why, FallbackWhy::NoAudio | FallbackWhy::Silent);
        self.state = State::FellBack {
            chosen: chosen.to_string(),
            why,
            since: now,
            present_since: still_listed.then_some(now),
            // A device that left the list is tried as soon as it is back
            // and stable; one that is listed but dead, not before a while.
            next_probe: if still_listed {
                now + Duration::from_secs_f64(PROBE_EVERY_SECS)
            } else {
                now
            },
            probing: false,
        };
        self.absent = 0;
        Action::FallBack(why)
    }

    /// The chosen device failed under use (its stream's fatal error, or it
    /// could not be opened): fall back at once.
    pub fn failed(&mut self, now: Instant, chosen: Option<&str>, why: FallbackWhy) -> Action {
        match (chosen, &self.state) {
            (Some(c), State::OnChosen) => self.fall_back(now, c, why),
            _ => Action::Nothing,
        }
    }

    /// One periodic observation.
    pub fn observe(&mut self, now: Instant, o: Observation<'_>) -> Action {
        let Some(chosen) = o.chosen else {
            self.state = State::OnChosen;
            self.absent = 0;
            // Following the default: a stream opened on what was the default
            // and dead since the default moved is opened again.
            return match o.dead {
                Some(d) if o.default_id.is_some_and(|def| def != d.device) => {
                    if self.may_switch(now) {
                        self.record(now);
                        Action::FollowDefault
                    } else {
                        self.bounded()
                    }
                }
                _ => Action::Nothing,
            };
        };
        // Fallen back from another device: the user chose since.
        if self.left().is_some_and(|l| l != chosen) {
            self.user_chose();
        }
        match &mut self.state {
            State::OnChosen => {
                if o.default_id == Some(chosen) {
                    self.was_default = Some(chosen.to_string());
                } else if self.was_default.as_deref().is_some_and(|w| w != chosen) {
                    self.was_default = None;
                }
                if !o.present {
                    self.absent += 1;
                    return if self.absent >= GONE_OBSERVATIONS {
                        self.fall_back(now, chosen, FallbackWhy::Gone)
                    } else {
                        Action::Nothing
                    };
                }
                self.absent = 0;
                match o.dead {
                    // Only the stream on the chosen device, and only when
                    // the default is another device: falling back to the
                    // same device would change nothing.
                    Some(d)
                        if d.device == chosen && o.default_id.is_some_and(|def| def != chosen) =>
                    {
                        let why = d.why;
                        if why == FallbackWhy::Silent && self.was_default.as_deref() != Some(chosen)
                        {
                            if self.silent_said {
                                return Action::Nothing;
                            }
                            self.silent_said = true;
                            return Action::SilentKept;
                        }
                        self.silent_said = false;
                        self.fall_back(now, chosen, why)
                    }
                    _ => {
                        self.silent_said = false;
                        Action::Nothing
                    }
                }
            }
            State::FellBack {
                present_since,
                next_probe,
                probing,
                ..
            } => {
                if *probing {
                    return Action::Nothing;
                }
                if !o.present {
                    *present_since = None;
                    return Action::Nothing;
                }
                let since = match present_since {
                    Some(s) => *s,
                    None => {
                        // Back in the list: tried once stable, whatever
                        // the earlier wait.
                        *present_since = Some(now);
                        *next_probe = now;
                        now
                    }
                };
                if now.saturating_duration_since(since).as_secs_f64() < RETURN_STABLE_SECS
                    || now < *next_probe
                {
                    return Action::Nothing;
                }
                if !self.may_switch(now) {
                    return self.bounded();
                }
                if self.can_probe {
                    if let State::FellBack {
                        next_probe,
                        probing,
                        ..
                    } = &mut self.state
                    {
                        *probing = true;
                        *next_probe = now + Duration::from_secs_f64(PROBE_EVERY_SECS);
                    }
                    Action::Probe(chosen.to_string())
                } else {
                    self.come_back(now)
                }
            }
        }
    }

    fn come_back(&mut self, now: Instant) -> Action {
        self.record(now);
        self.state = State::OnChosen;
        self.absent = 0;
        Action::Return
    }

    /// The probe asked by [`Action::Probe`] ended: `alive` when it heard
    /// audio (see [`InputProbe::alive`]).
    pub fn probed(&mut self, now: Instant, alive: bool) -> Action {
        let State::FellBack { probing, .. } = &mut self.state else {
            return Action::Nothing;
        };
        if !*probing {
            return Action::Nothing;
        }
        *probing = false;
        if alive && self.may_switch(now) {
            self.come_back(now)
        } else {
            Action::Nothing
        }
    }

    /// When the fallback began, while fallen back.
    pub fn since(&self) -> Option<Instant> {
        match &self.state {
            State::OnChosen => None,
            State::FellBack { since, .. } => Some(*since),
        }
    }
}

/// What a probe of an input heard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputProbe {
    pub callbacks: u32,
    pub frames: u64,
    pub peak: f32,
}

impl InputProbe {
    /// Called back, with something louder than digital silence.
    pub fn alive(&self) -> bool {
        self.callbacks > 0 && self.peak > DIGITAL_SILENCE_PEAK
    }
}

/// Opens input `id` on a thread of its own for `secs`, apart from the
/// engine's streams (another device may be listened to meanwhile), and
/// says whether it delivered audio. A device that does not answer within
/// `secs` plus 2 s counts as dead (its thread ends whenever the host lets
/// it). Blocking.
pub fn probe_input(id: &str, secs: f64) -> Result<InputProbe> {
    let (device, _) = resolve(Direction::Input, Some(id))?;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let wait = Duration::from_secs_f64(secs.max(0.1));
    std::thread::Builder::new()
        .name("cs-audio-probe".into())
        .spawn(move || {
            let _ = tx.send(run_probe(&device, wait));
        })?;
    match rx.recv_timeout(wait + Duration::from_secs(2)) {
        Ok(r) => r,
        Err(_) => Ok(InputProbe {
            callbacks: 0,
            frames: 0,
            peak: 0.0,
        }),
    }
}

fn run_probe(device: &cpal::Device, wait: Duration) -> Result<InputProbe> {
    use cpal::{FromSample, Sample, SampleFormat, SizedSample};
    let supported = device.default_input_config()?;
    let config = supported.config();
    let callbacks = Arc::new(AtomicU32::new(0));
    let frames = Arc::new(AtomicU64::new(0));
    // The peak's f32 bits: non-negative floats order like their bits.
    let peak = Arc::new(AtomicU32::new(0));
    fn build<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        callbacks: Arc<AtomicU32>,
        frames: Arc<AtomicU64>,
        peak: Arc<AtomicU32>,
    ) -> Result<cpal::Stream>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let channels = u64::from(config.channels.max(1));
        let data = move |data: &[T], _: &cpal::InputCallbackInfo| {
            callbacks.fetch_add(1, Ordering::Relaxed);
            frames.fetch_add(data.len() as u64 / channels, Ordering::Relaxed);
            let p = data
                .iter()
                .fold(0.0f32, |m, s| m.max(f32::from_sample(*s).abs()));
            if p.is_finite() {
                peak.fetch_max(p.to_bits(), Ordering::Relaxed);
            }
        };
        Ok(device.build_input_stream::<T, _, _>(*config, data, |_| {}, None)?)
    }
    let (c, f, p) = (callbacks.clone(), frames.clone(), peak.clone());
    let stream = match supported.sample_format() {
        SampleFormat::I16 => build::<i16>(device, &config, c, f, p),
        SampleFormat::I32 => build::<i32>(device, &config, c, f, p),
        SampleFormat::U16 => build::<u16>(device, &config, c, f, p),
        SampleFormat::F32 => build::<f32>(device, &config, c, f, p),
        SampleFormat::F64 => build::<f64>(device, &config, c, f, p),
        other => Err(AudioError::UnsupportedFormat(other.to_string())),
    }?;
    stream.play()?;
    std::thread::sleep(wait);
    drop(stream);
    Ok(InputProbe {
        callbacks: callbacks.load(Ordering::Relaxed),
        frames: frames.load(Ordering::Relaxed),
        peak: f32::from_bits(peak.load(Ordering::Relaxed)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, secs: f64) -> Instant {
        base + Duration::from_secs_f64(secs)
    }

    /// 20 ms chunks from `from` to `to` seconds, of `level` peak.
    fn feed(h: &mut InputHealth, base: Instant, from: f64, to: f64, level: f32) {
        let mut t = from;
        while t < to {
            h.chunk(at(base, t), &[level, -level, 0.0]);
            t += 0.02;
        }
    }

    #[test]
    fn digital_silence_for_long_is_dead_and_a_quiet_room_is_not() {
        let b = Instant::now();
        let mut h = InputHealth::new();
        h.attached(b, "headset");
        feed(&mut h, b, 0.0, 19.5, 0.0);
        assert_eq!(h.verdict(at(b, 19.5)), None, "under the bound");
        feed(&mut h, b, 19.5, 20.2, 0.0);
        let d = h.verdict(at(b, 20.2)).unwrap();
        assert_eq!((d.why, d.device.as_str()), (FallbackWhy::Silent, "headset"));

        // A quiet room: noise at -100 dBFS (1e-5) is alive, for minutes.
        let mut h = InputHealth::new();
        h.attached(b, "built-in");
        feed(&mut h, b, 0.0, 120.0, 1e-5);
        assert_eq!(h.verdict(at(b, 120.0)), None);

        // A 24-bit converter's last bit is still silence; one chunk of
        // noise restarts the count.
        let mut h = InputHealth::new();
        h.attached(b, "usb");
        feed(&mut h, b, 0.0, 15.0, 1.0 / (1u32 << 23) as f32);
        feed(&mut h, b, 15.0, 15.02, 0.01);
        feed(&mut h, b, 15.02, 30.0, 0.0);
        assert_eq!(h.verdict(at(b, 30.0)), None, "15 s of silence since");
    }

    #[test]
    fn no_callbacks_are_dead_after_three_seconds() {
        let b = Instant::now();
        let mut h = InputHealth::new();
        h.attached(b, "headset");
        assert_eq!(h.verdict(at(b, 2.9)), None);
        assert_eq!(h.verdict(at(b, 3.1)).unwrap().why, FallbackWhy::NoAudio);
        // Flowing, then stopping.
        feed(&mut h, b, 3.1, 10.0, 0.01);
        assert_eq!(h.verdict(at(b, 12.0)), None);
        assert_eq!(h.verdict(at(b, 13.1)).unwrap().why, FallbackWhy::NoAudio);
    }

    #[test]
    fn a_suspended_or_stopped_listener_is_never_judged() {
        let b = Instant::now();
        let mut h = InputHealth::new();
        h.attached(b, "headset");
        h.detached();
        assert_eq!(h.verdict(at(b, 600.0)), None);
        h.chunk(at(b, 1.0), &[0.0]);
        assert_eq!(h.verdict(at(b, 600.0)), None, "chunks while detached");
    }

    fn obs<'a>(
        chosen: Option<&'a str>,
        present: bool,
        default_id: Option<&'a str>,
        dead: Option<&'a Dead>,
    ) -> Observation<'a> {
        Observation {
            chosen,
            present,
            default_id,
            dead,
        }
    }

    fn dead(why: FallbackWhy, device: &str) -> Dead {
        Dead {
            why,
            device: device.into(),
            secs: 20.0,
            chunks: 1000,
        }
    }

    #[test]
    fn a_device_gone_falls_back_after_two_looks_and_returns_after_a_good_probe() {
        let b = Instant::now();
        let mut f = Fallback::new(true);
        let o = |p| obs(Some("hs"), p, Some("mac"), None);
        assert_eq!(f.observe(b, o(false)), Action::Nothing, "one look");
        assert_eq!(
            f.observe(at(b, 2.0), o(false)),
            Action::FallBack(FallbackWhy::Gone)
        );
        assert_eq!(f.effective(Some("hs")), None, "the default now");
        assert_eq!(f.effective(Some("other")), Some("other"));
        // Back, not stable yet.
        assert_eq!(f.observe(at(b, 10.0), o(true)), Action::Nothing);
        assert_eq!(f.observe(at(b, 12.0), o(false)), Action::Nothing);
        assert_eq!(f.observe(at(b, 14.0), o(true)), Action::Nothing);
        assert_eq!(f.observe(at(b, 18.0), o(true)), Action::Nothing);
        assert_eq!(
            f.observe(at(b, 19.0), o(true)),
            Action::Probe("hs".into()),
            "listed 5 s without a gap"
        );
        assert_eq!(f.observe(at(b, 20.0), o(true)), Action::Nothing, "probing");
        assert_eq!(f.probed(at(b, 20.5), true), Action::Return);
        assert_eq!(f.effective(Some("hs")), Some("hs"));
        assert_eq!(f.fallen_back(), None);
    }

    #[test]
    fn a_probe_that_hears_nothing_waits_a_minute() {
        let b = Instant::now();
        let mut f = Fallback::new(true);
        let o = |p| obs(Some("hs"), p, Some("mac"), None);
        f.observe(b, o(false));
        f.observe(at(b, 2.0), o(false));
        f.observe(at(b, 4.0), o(true));
        assert_eq!(f.observe(at(b, 9.0), o(true)), Action::Probe("hs".into()));
        assert_eq!(f.probed(at(b, 10.5), false), Action::Nothing);
        assert_eq!(f.observe(at(b, 40.0), o(true)), Action::Nothing);
        assert_eq!(f.observe(at(b, 69.5), o(true)), Action::Probe("hs".into()));
    }

    #[test]
    fn a_dead_stream_falls_back_only_when_the_default_is_another_device() {
        let b = Instant::now();
        let d = dead(FallbackWhy::Silent, "hs");
        let mut f = Fallback::new(true);
        // The chosen device is the default: nothing to fall back to. The
        // system then moves its default away from it (a Bluetooth headset
        // that stopped delivering audio).
        assert_eq!(
            f.observe(b, obs(Some("hs"), true, Some("hs"), Some(&d))),
            Action::Nothing
        );
        // A verdict on another device (the listener was elsewhere).
        let other = dead(FallbackWhy::Silent, "mac");
        assert_eq!(
            f.observe(b, obs(Some("hs"), true, Some("mac"), Some(&other))),
            Action::Nothing
        );
        assert_eq!(
            f.observe(b, obs(Some("hs"), true, Some("mac"), Some(&d))),
            Action::FallBack(FallbackWhy::Silent)
        );
        // Still listed: no probe for a minute, then one.
        let o = obs(Some("hs"), true, Some("mac"), None);
        assert_eq!(f.observe(at(b, 30.0), o), Action::Nothing);
        assert_eq!(f.observe(at(b, 60.0), o), Action::Probe("hs".into()));
        assert_eq!(f.probed(at(b, 61.5), false), Action::Nothing);
        // Gone and back: tried as soon as it is stable again.
        assert_eq!(
            f.observe(at(b, 70.0), obs(Some("hs"), false, Some("mac"), None)),
            Action::Nothing
        );
        assert_eq!(f.observe(at(b, 72.0), o), Action::Nothing);
        assert_eq!(f.observe(at(b, 77.0), o), Action::Probe("hs".into()));
    }

    #[test]
    fn a_silent_device_the_default_never_was_is_kept_as_muted() {
        let b = Instant::now();
        let d = dead(FallbackWhy::Silent, "usb");
        let mut f = Fallback::new(true);
        let o = obs(Some("usb"), true, Some("mac"), Some(&d));
        assert_eq!(f.observe(b, o), Action::SilentKept);
        assert_eq!(f.observe(at(b, 2.0), o), Action::Nothing, "said once");
        assert_eq!(f.fallen_back(), None);
        // No callbacks at all is not a mute: it falls back.
        let n = dead(FallbackWhy::NoAudio, "usb");
        assert_eq!(
            f.observe(at(b, 4.0), obs(Some("usb"), true, Some("mac"), Some(&n))),
            Action::FallBack(FallbackWhy::NoAudio)
        );
    }

    #[test]
    fn a_failed_stream_falls_back_at_once() {
        let b = Instant::now();
        let mut f = Fallback::new(true);
        assert_eq!(
            f.failed(b, Some("hs"), FallbackWhy::Failed),
            Action::FallBack(FallbackWhy::Failed)
        );
        assert_eq!(
            f.failed(b, Some("hs"), FallbackWhy::Failed),
            Action::Nothing
        );
        // No device chosen: nothing to fall back from.
        let mut g = Fallback::new(true);
        assert_eq!(g.failed(b, None, FallbackWhy::Failed), Action::Nothing);
    }

    #[test]
    fn an_output_returns_on_presence_alone() {
        let b = Instant::now();
        let mut f = Fallback::new(false);
        let o = |p| obs(Some("hs-out"), p, Some("speakers"), None);
        f.observe(b, o(false));
        assert_eq!(
            f.observe(at(b, 2.0), o(false)),
            Action::FallBack(FallbackWhy::Gone)
        );
        f.observe(at(b, 4.0), o(true));
        assert_eq!(f.observe(at(b, 9.0), o(true)), Action::Return);
    }

    #[test]
    fn a_flapping_device_is_bounded() {
        let b = Instant::now();
        let mut f = Fallback::new(false);
        let mut t = 0.0;
        let mut returns = 0;
        let mut bounded = 0;
        let mut fallbacks = 0;
        // Gone 4 s, listed 8 s, over and over, for one minute.
        while t < 60.0 {
            for _ in 0..2 {
                if let Action::FallBack(_) = f.observe(at(b, t), obs(Some("hs"), false, None, None))
                {
                    fallbacks += 1;
                }
                t += 2.0;
            }
            for _ in 0..4 {
                match f.observe(at(b, t), obs(Some("hs"), true, None, None)) {
                    Action::Return => returns += 1,
                    Action::Bounded => bounded += 1,
                    _ => {}
                }
                t += 2.0;
            }
        }
        assert!(
            fallbacks + returns <= MAX_SWITCHES + 1,
            "{fallbacks} + {returns}"
        );
        assert_eq!(returns, 2);
        assert_eq!(bounded, 1, "said once per window");
        // Once the window has room, a return again.
        let mut later = None;
        for i in 0..60 {
            let tt = 60.0 + i as f64;
            if f.observe(at(b, tt), obs(Some("hs"), true, None, None)) == Action::Return {
                later = Some(tt);
                break;
            }
        }
        assert!(later.is_some());
    }

    #[test]
    fn a_user_choice_ends_the_fallback() {
        let b = Instant::now();
        let mut f = Fallback::new(true);
        f.failed(b, Some("hs"), FallbackWhy::Failed);
        f.user_chose();
        assert_eq!(f.fallen_back(), None);
        assert_eq!(f.effective(Some("hs")), Some("hs"));
        // Another device chosen meanwhile (seen by the next observation).
        f.failed(b, Some("hs"), FallbackWhy::Failed);
        assert_eq!(
            f.observe(at(b, 1.0), obs(Some("usb"), true, Some("mac"), None)),
            Action::Nothing
        );
        assert_eq!(f.fallen_back(), None);
        // Following the default again.
        f.failed(b, Some("hs"), FallbackWhy::Failed);
        f.observe(at(b, 2.0), obs(None, false, Some("mac"), None));
        assert_eq!(f.fallen_back(), None);
    }

    #[test]
    fn following_the_default_reopens_a_dead_stream_on_the_new_default() {
        let b = Instant::now();
        let mut f = Fallback::new(true);
        let d = dead(FallbackWhy::Silent, "hs");
        assert_eq!(
            f.observe(b, obs(None, false, Some("mac"), Some(&d))),
            Action::FollowDefault
        );
        // The default is that device: nothing.
        assert_eq!(
            f.observe(b, obs(None, false, Some("hs"), Some(&d))),
            Action::Nothing
        );
    }
}
