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

//! What the output device plays, every program together, as a second
//! reference for the echo canceller: a video or a voice message played by
//! another program is then removed from the microphone the way the
//! assistant's own voice is, and the user can still speak over it.
//!
//! Windows only for now: WASAPI's loopback capture (cpal opens it when an
//! input stream is built on an output device). Elsewhere [`Loopback::start`]
//! returns [`AudioError::Unsupported`]: macOS has Core Audio process taps
//! (14.2 and later) and Linux the PulseAudio / PipeWire "monitor" source,
//! neither built yet.
//!
//! The capture runs on a thread of its own (a cpal stream is not `Send` on
//! every host) and writes into a [`RenderTap`] of its own, the same
//! lock-free ring the output callback uses, so the hands-free listener
//! reads both the same way. WASAPI delivers no packet while nothing plays;
//! a block that does not follow the previous one starts a new stream, so
//! the canceller places it on its own stamp.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::error::{AudioError, Result};
use crate::render_tap::RenderTap;

/// Streams of the loopback are numbered from here: never one of the
/// output's own playback sessions, which count up from 1.
pub const LOOPBACK_STREAM_BASE: u64 = 1 << 63;

/// A block more than this after where the previous one ended starts a new
/// stream (the device was silent meanwhile, or a packet was lost).
pub const LOOPBACK_GAP: Duration = Duration::from_millis(30);

/// Numbers the loopback's blocks into streams: a block that does not follow
/// the previous one (by its stamp) starts the next.
#[derive(Debug, Clone)]
pub struct StreamCounter {
    stream: u64,
    next_at: Option<Instant>,
}

impl Default for StreamCounter {
    fn default() -> Self {
        Self {
            stream: LOOPBACK_STREAM_BASE,
            next_at: None,
        }
    }
}

impl StreamCounter {
    /// The stream of a block of `len` samples at `rate` stamped `at`.
    pub fn block(&mut self, at: Instant, len: usize, rate: u32) -> u64 {
        let follows = self
            .next_at
            .is_some_and(|next| at <= next + LOOPBACK_GAP && next <= at + LOOPBACK_GAP);
        if !follows {
            self.stream = self.stream.wrapping_add(1) | LOOPBACK_STREAM_BASE;
        }
        let secs = len as f64 / f64::from(rate.max(1));
        self.next_at = Some(at + Duration::from_secs_f64(secs));
        self.stream
    }
}

/// How long after the app's own last played block the loopback stays
/// unused: the loopback still carries the end of that sound (the device's
/// latency), which the output's own copy already gave.
pub const OWN_SOUND_HOLD: Duration = Duration::from_millis(300);

/// Which copy of what plays the canceller gets. While the app itself plays
/// (the assistant's voice, a clip), its own copy: exact samples with the
/// stamp of when they reach the speaker, the path the canceller was tuned
/// and measured on. Otherwise the loopback, which carries what other
/// programs play. Never both: the app's sound would be in the reference
/// twice, at two delays, which no single echo path explains.
#[derive(Debug, Default, Clone)]
pub struct ReferenceChoice {
    last_own: Option<Instant>,
}

impl ReferenceChoice {
    /// `own_blocks`: the app's copy had blocks this time. Whether the
    /// loopback's blocks are the reference now.
    pub fn loopback_now(&mut self, own_blocks: bool, now: Instant) -> bool {
        if own_blocks {
            self.last_own = Some(now);
        }
        self.last_own
            .is_none_or(|t| now.saturating_duration_since(t) >= OWN_SOUND_HOLD)
    }
}

/// Whether a stream error means the loopback no longer delivers. WASAPI
/// reports glitches and reroutes through the same callback while the stream
/// keeps running: an overrun, a route change the default device followed,
/// a refused real-time priority or a momentarily busy device are not the end
/// of the capture; anything else is.
pub fn stream_error_is_fatal(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind as K;
    !matches!(
        kind,
        K::Xrun | K::DeviceChanged | K::RealtimeDenied | K::DeviceBusy
    )
}

/// A running loopback capture; stops when dropped.
pub struct Loopback {
    tap: Arc<RenderTap>,
    /// The stream reported an error (the device went away): the caller
    /// goes back to the output's own copy.
    failed: Arc<AtomicBool>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl std::fmt::Debug for Loopback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loopback").field("tap", &self.tap).finish()
    }
}

impl Loopback {
    /// Captures what output `output_id` plays (`None`: the system default).
    /// Returns once the stream runs, or why it cannot.
    pub fn start(output_id: Option<&str>) -> Result<Self> {
        #[cfg(windows)]
        {
            windows_impl::start(output_id)
        }
        #[cfg(not(windows))]
        {
            let _ = output_id;
            Err(AudioError::Unsupported("loopback capture"))
        }
    }

    /// Where the blocks arrive. Enable it to receive them.
    pub fn tap(&self) -> &Arc<RenderTap> {
        &self.tap
    }

    /// Whether the stream reported an error since it started.
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use crate::device::{Direction, resolve};
    use cpal::traits::{DeviceTrait, StreamTrait};
    use cpal::{FromSample, Sample, SampleFormat, SizedSample};

    pub(super) fn start(output_id: Option<&str>) -> Result<Loopback> {
        let tap = Arc::new(RenderTap::new());
        let failed = Arc::new(AtomicBool::new(false));
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
        let id = output_id.map(str::to_string);
        let writer = tap.clone();
        let fail = failed.clone();
        let thread = std::thread::Builder::new()
            .name("cs-loopback".into())
            .spawn(move || {
                let stream = match open(id.as_deref(), writer, fail) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(()));
                // Until the owner drops its end.
                let _ = stop_rx.recv();
                drop(stream);
            })
            .map_err(AudioError::Io)?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Loopback {
                tap,
                failed,
                stop: Some(stop_tx),
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err(AudioError::EngineStopped)
            }
        }
    }

    fn open(
        output_id: Option<&str>,
        tap: Arc<RenderTap>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream> {
        let (device, _) = resolve(Direction::Output, output_id)?;
        let supported = device.default_output_config()?;
        let config = supported.config();
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, tap, failed)?,
            SampleFormat::I16 => build::<i16>(&device, &config, tap, failed)?,
            SampleFormat::I32 => build::<i32>(&device, &config, tap, failed)?,
            other => return Err(AudioError::UnsupportedFormat(other.to_string())),
        };
        stream.play()?;
        Ok(stream)
    }

    fn build<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        tap: Arc<RenderTap>,
        failed: Arc<AtomicBool>,
    ) -> Result<cpal::Stream>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let channels = config.channels.max(1) as usize;
        let inv = 1.0 / channels as f32;
        let rate = config.sample_rate;
        let mut streams = StreamCounter::default();
        let data_cb = move |data: &[T], info: &cpal::InputCallbackInfo| {
            let frames = data.len() / channels;
            let Some(mut w) = tap.writer(frames) else {
                return;
            };
            // When the first frame was mixed for the device: now, minus how
            // long ago the host says it was. The speaker plays it a little
            // later (the device's latency), which the canceller's delay
            // estimator finds: a reference early rather than late.
            let ts = info.timestamp();
            let now = Instant::now();
            let at = now
                .checked_sub(ts.callback.duration_since(ts.capture))
                .unwrap_or(now);
            for frame in data.chunks_exact(channels) {
                let sum: f32 = frame.iter().map(|&s| f32::from_sample(s)).sum();
                w.push(sum * inv);
            }
            w.commit(rate, at, streams.block(at, frames, rate));
        };
        let err_cb = move |e: cpal::Error| {
            if stream_error_is_fatal(e.kind()) {
                failed.store(true, Ordering::Release);
            }
        };
        Ok(device.build_input_stream::<T, _, _>(*config, data_cb, err_cb, None)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glitches_and_reroutes_do_not_end_the_capture() {
        use cpal::ErrorKind as K;
        for k in [K::Xrun, K::DeviceChanged, K::RealtimeDenied, K::DeviceBusy] {
            assert!(!stream_error_is_fatal(k), "{k:?}");
        }
        for k in [K::DeviceNotAvailable, K::StreamInvalidated, K::BackendError] {
            assert!(stream_error_is_fatal(k), "{k:?}");
        }
    }

    #[test]
    fn consecutive_blocks_share_a_stream_and_a_gap_starts_another() {
        let t0 = Instant::now();
        let mut c = StreamCounter::default();
        let a = c.block(t0, 480, 48_000);
        assert_ne!(a & LOOPBACK_STREAM_BASE, 0);
        // The next 10 ms block, a little early or late: the same stream.
        let b = c.block(t0 + Duration::from_millis(12), 480, 48_000);
        assert_eq!(a, b);
        // After a silence of half a second: a new one.
        let d = c.block(t0 + Duration::from_millis(520), 480, 48_000);
        assert_ne!(b, d);
        assert_ne!(d & LOOPBACK_STREAM_BASE, 0);
        // A stamp that steps back past the gap: a new one too.
        let e = c.block(t0, 480, 48_000);
        assert_ne!(d, e);
    }

    #[test]
    fn the_apps_own_copy_wins_while_it_plays_and_a_little_after() {
        let t0 = Instant::now();
        let mut r = ReferenceChoice::default();
        assert!(r.loopback_now(false, t0));
        assert!(!r.loopback_now(true, t0));
        assert!(!r.loopback_now(false, t0 + Duration::from_millis(100)));
        assert!(r.loopback_now(false, t0 + OWN_SOUND_HOLD));
        assert!(!r.loopback_now(true, t0 + Duration::from_secs(2)));
    }

    /// Opens the default output's loopback for two seconds and prints how
    /// many blocks came, their rate and the spread of their stamps (no
    /// sound is played; blocks come only if something plays meanwhile).
    #[cfg(windows)]
    #[test]
    #[ignore = "needs an audio output device"]
    fn loopback_opens_on_the_default_output() {
        let lb = Loopback::start(None).expect("loopback");
        lb.tap().set_enabled(true);
        std::thread::sleep(Duration::from_secs(2));
        let mut blocks = Vec::new();
        lb.tap().drain(&mut blocks);
        let rate = blocks.first().map(|b| b.sample_rate);
        let lag: Vec<f64> = blocks
            .iter()
            .map(|b| b.at.elapsed().as_secs_f64())
            .collect();
        println!(
            "blocks {} rate {:?} streams {} failed {}",
            blocks.len(),
            rate,
            blocks
                .iter()
                .map(|b| b.stream)
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            lb.failed()
        );
        if let (Some(a), Some(b)) = (lag.first(), lag.last()) {
            println!("first block {a:.3} s ago, last {b:.3} s ago");
        }
        assert!(!lb.failed());
    }

    #[cfg(not(windows))]
    #[test]
    fn other_systems_say_unsupported() {
        assert!(matches!(
            Loopback::start(None),
            Err(AudioError::Unsupported(_))
        ));
    }
}
