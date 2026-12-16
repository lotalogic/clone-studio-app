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

//! Stream ownership and the control/notification threads.
//!
//! Three kinds of threads are involved:
//! - the **engine thread** owns every `cpal::Stream` (they are `!Send` on some
//!   hosts) and applies commands sent by [`AudioEngine`] methods;
//! - the **notifier thread** runs every user callback, in order, so that a
//!   callback may call back into the engine without deadlocking it;
//! - the host's **audio threads** run the stream callbacks. They never run user
//!   code: they meter, buffer, and post messages.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::clip::Clip;
use crate::device::{Direction, resolve};
use crate::error::{AudioError, Result};
use crate::level::{Level, LevelMeter};
use crate::render_tap::RenderTap;
use crate::spectrum::{SpectrumFrame, SpectrumStream};

/// Levels per second sent while the microphone is open.
const LEVEL_RATE_HZ: u32 = 30;
/// Silence written after the last sample before reporting the end.
const PLAYBACK_TAIL_SECS: f32 = 0.15;
/// A held playback fades out (and back in) over this long: no click.
const HOLD_RAMP_SECS: f32 = 0.008;
/// Kept after the last sample's time at the speaker (the callback's
/// playback timestamp) before reporting the end: what is written is played
/// only after the device's latency, and dropping the stream earlier throws
/// away the buffers still queued in it. With built-in speakers (latency of
/// a few ms) the written tail alone already covers it; a Bluetooth device
/// reports 100 to 300 ms, which the written tail did not.
#[cfg(not(windows))]
const PLAYBACK_DRAIN_MARGIN_SECS: f64 = 0.03;
/// On WASAPI (shared mode) cpal's playback timestamp counts the frames
/// buffered ahead of the device position, plus `GetStreamLatency`, which
/// reported 0 on the machine it was measured on (2026-11-26: the first
/// callback said "plays now", later ones 22 to 32 ms): the audio engine's
/// period and the device's own latency (a Bluetooth headset's, notably) are
/// not in it. 120 ms more covers them at no cost on a wired output, where the
/// stamp lands about 30 ms after writing and the 150 ms written tail ends the
/// playback later anyway.
#[cfg(windows)]
const PLAYBACK_DRAIN_MARGIN_SECS: f64 = 0.12;
/// Longest wait for the device clock after the last sample (a bogus
/// latency must not keep a playback alive).
const PLAYBACK_DRAIN_MAX_SECS: f64 = 1.0;

type LevelFn = Box<dyn Fn(Level) + Send>;
/// A listener's samples per message: 20 ms at the device rate.
const LISTEN_CHUNK_SECS: f32 = 0.02;
type Task = Box<dyn FnOnce() + Send>;
type ClipFn = Box<dyn FnOnce(Clip) + Send>;
type SpectrumFn = Box<dyn FnMut(SpectrumFrame) + Send>;
type StartFn = Box<dyn FnOnce(Instant) + Send>;
type DoneFn = Box<dyn FnOnce(PlaybackEnd) + Send>;
/// Chunks of a recording queued for its spectrum thread: 160 ms. When the
/// thread falls behind, chunks are dropped, never waited for.
const SPECTRUM_QUEUE: usize = 8;
type Reply<T> = SyncSender<Result<T>>;

/// Owns the audio streams. `Send + Sync`; share it behind an `Arc`.
///
/// Dropping the last handle stops every stream (firing a pending playback
/// `on_done`) and joins the engine thread.
pub struct AudioEngine {
    tx: Sender<Cmd>,
    thread: Option<JoinHandle<()>>,
    tap: Arc<RenderTap>,
    /// Holds the playback in progress (see [`AudioEngine::hold_output`]).
    hold: Arc<Holds>,
}

impl AudioEngine {
    pub fn new() -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (note_tx, note_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("cs-audio-notify".into())
            .spawn(move || run_notifier(note_rx))?;
        let engine_tx = tx.clone();
        let tap = Arc::new(RenderTap::new());
        let engine_tap = tap.clone();
        let hold = Arc::new(Holds::default());
        let engine_hold = hold.clone();
        let thread = std::thread::Builder::new()
            .name("cs-audio-engine".into())
            .spawn(move || Engine::new(engine_tx, note_tx, engine_tap, engine_hold).run(rx))?;
        Ok(AudioEngine {
            tx,
            thread: Some(thread),
            tap,
            hold,
        })
    }

    /// Holds the playback in progress where it is (`true`: it fades out in
    /// a few milliseconds and writes silence without advancing), or lets it
    /// go on from there (`false`). Lock-free, from any thread; a new
    /// playback always starts released. While held, the playback has not
    /// ended (its `on_done` waits), and the echo canceller's copy is the
    /// silence actually written.
    pub fn hold_output(&self, held: bool) {
        self.hold.held.store(held, Ordering::SeqCst);
    }

    pub fn output_held(&self) -> bool {
        self.hold.held.load(Ordering::SeqCst)
    }

    /// The user's pause of the playback in progress: like
    /// [`hold_output`](Self::hold_output) (a fast fade, silence, the
    /// position kept, `on_done` waiting), but a flag of its own, so that
    /// the echo checks releasing their hold never resume a playback the
    /// user paused. A new playback always starts unpaused.
    pub fn pause_output(&self, paused: bool) {
        self.hold.paused.store(paused, Ordering::SeqCst);
    }

    pub fn output_paused(&self) -> bool {
        self.hold.paused.load(Ordering::SeqCst)
    }

    /// A copy of everything this engine plays, with the time it reaches the
    /// speaker: the echo canceller's reference. Disabled (free) until a
    /// consumer enables it.
    pub fn render_tap(&self) -> Arc<RenderTap> {
        self.tap.clone()
    }

    /// Opens the microphone (`None` = system default) and calls `on_level`
    /// about 30 times per second until [`stop_monitor`](Self::stop_monitor).
    ///
    /// Starting a monitor while one runs replaces it (same device: the
    /// stream is kept and only the callback changes). Fails with
    /// [`AudioError::Busy`] while recording.
    pub fn start_monitor(
        &self,
        input_id: Option<&str>,
        on_level: impl Fn(Level) + Send + 'static,
    ) -> Result<()> {
        let input_id = input_id.map(str::to_string);
        self.request(|reply| Cmd::StartMonitor {
            input_id,
            on_level: Box::new(on_level),
            reply,
        })
    }

    /// Stops the monitor. While recording, this only cancels the monitor's
    /// resumption after the recording ends. No-op if nothing runs.
    pub fn stop_monitor(&self) -> Result<()> {
        self.request(|reply| Cmd::StopMonitor { reply })
    }

    /// Records mono at the device's native rate, calling `on_level` about
    /// 30 times per second. After `max_secs` the recording stops by itself
    /// and `on_auto_stop` receives the clip (it also receives the partial
    /// clip if the device fails mid-recording). `on_auto_stop` is dropped
    /// uncalled when [`stop_recording`](Self::stop_recording) ends it first.
    ///
    /// If a monitor runs on the same device, its stream is reused and its
    /// level callback is paused; the monitor resumes when recording ends.
    /// A monitor on another device is stopped for good.
    pub fn start_recording(
        &self,
        input_id: Option<&str>,
        max_secs: f32,
        on_level: impl Fn(Level) + Send + 'static,
        on_auto_stop: impl FnOnce(Clip) + Send + 'static,
    ) -> Result<()> {
        self.start_recording_inner(
            input_id,
            max_secs,
            Box::new(on_level),
            Box::new(on_auto_stop),
            None,
        )
    }

    /// [`start_recording`](Self::start_recording), plus the microphone's
    /// spectrum: `on_spectrum` gets a [`SpectrumFrame`] about 30 times per
    /// second (overlapping ~40 ms windows) until the recording ends, for any
    /// reason. It runs on a thread of its own, fed through a bounded queue
    /// from the audio callback: the analysis never delays capture, and a
    /// slow `on_spectrum` loses frames, not audio.
    pub fn start_recording_with_spectrum(
        &self,
        input_id: Option<&str>,
        max_secs: f32,
        on_level: impl Fn(Level) + Send + 'static,
        on_auto_stop: impl FnOnce(Clip) + Send + 'static,
        on_spectrum: impl FnMut(SpectrumFrame) + Send + 'static,
    ) -> Result<()> {
        self.start_recording_inner(
            input_id,
            max_secs,
            Box::new(on_level),
            Box::new(on_auto_stop),
            Some(Box::new(on_spectrum)),
        )
    }

    fn start_recording_inner(
        &self,
        input_id: Option<&str>,
        max_secs: f32,
        on_level: LevelFn,
        on_auto_stop: ClipFn,
        on_spectrum: Option<SpectrumFn>,
    ) -> Result<()> {
        if !(max_secs.is_finite() && max_secs > 0.0) {
            return Err(AudioError::InvalidArgument(format!(
                "max_secs must be positive, got {max_secs}"
            )));
        }
        let input_id = input_id.map(str::to_string);
        self.request(|reply| Cmd::StartRecording {
            input_id,
            max_secs,
            on_level,
            on_auto_stop,
            on_spectrum,
            reply,
        })
    }

    /// Stops the recording and returns what was captured.
    pub fn stop_recording(&self) -> Result<Clip> {
        self.request(|reply| Cmd::StopRecording { reply })
    }

    pub fn is_recording(&self) -> bool {
        self.request(|reply| Cmd::IsRecording { reply })
            .unwrap_or(false)
    }

    /// Plays `clip` on the output (`None` = system default), resampled to
    /// the device rate and copied to every channel. Returns once the stream
    /// has started. Any previous playback is stopped first (its `on_done`
    /// fires). `on_done` fires exactly once, when the clip has finished or
    /// was stopped, but only if this call returned `Ok`.
    pub fn play(
        &self,
        output_id: Option<&str>,
        clip: Clip,
        on_done: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        self.play_tracked(output_id, clip, |_| {}, move |_| on_done())
    }

    /// [`play`](Self::play), also saying when the sound starts and how it
    /// ended. `on_start` receives the moment the first sample is expected
    /// to reach the device: the first output callback's time plus the
    /// latency the host reports for it (`playback - callback` timestamps);
    /// it is dropped uncalled if playback ends before any callback.
    /// `on_done` receives why it ended.
    pub fn play_tracked(
        &self,
        output_id: Option<&str>,
        clip: Clip,
        on_start: impl FnOnce(Instant) + Send + 'static,
        on_done: impl FnOnce(PlaybackEnd) + Send + 'static,
    ) -> Result<()> {
        self.play_tracked_from(output_id, clip, 0.0, on_start, on_done)
    }

    /// [`play_tracked`](Self::play_tracked), starting `start_secs` into the
    /// clip (clamped to its length; sample-exact at the device's rate): no
    /// fade-in beyond the clip's own, nothing of what lies before is
    /// written. `on_start` still says when the first written sample plays.
    pub fn play_tracked_from(
        &self,
        output_id: Option<&str>,
        clip: Clip,
        start_secs: f64,
        on_start: impl FnOnce(Instant) + Send + 'static,
        on_done: impl FnOnce(PlaybackEnd) + Send + 'static,
    ) -> Result<()> {
        let output_id = output_id.map(str::to_string);
        self.request(|reply| Cmd::Play {
            output_id,
            clip,
            start_secs,
            on_start: Box::new(on_start),
            on_done: Box::new(on_done),
            reply,
        })
    }

    /// Moves the playback in progress to `secs` into its clip (clamped to
    /// its length; sample-exact at the device's rate), whether it plays or
    /// is paused: a fast fade out, the jump, a fade back in (none while
    /// held or paused, which stay so at the new place). Its end is then
    /// judged from the new place: a jump to the end ends it once that last
    /// sample reached the speaker, a jump back from its tail goes on.
    /// False when nothing plays.
    pub fn seek_playback(&self, secs: f64) -> Result<bool> {
        self.request(|reply| Cmd::SeekPlayback { secs, reply })
    }

    /// Stops playback (its `on_done` fires). No-op if nothing plays.
    pub fn stop_playback(&self) -> Result<()> {
        self.request(|reply| Cmd::StopPlayback { reply })
    }

    /// Streams the microphone (`None` = system default) to `events` as mono
    /// samples at the device rate, and its level to `on_level`, until
    /// [`stop_listening`](Self::stop_listening). A recording has precedence:
    /// while one runs (on any device) the listener gets
    /// [`ListenEvent::Suspended`] and no samples, then `Started` again when
    /// it ends; the stream is shared when the device is the same. A monitor
    /// on the same device shares the stream too; starting a monitor on
    /// another device ends the listener ([`ListenEvent::Ended`]), as does a
    /// failing device. Starting a listener replaces the previous one.
    pub fn start_listening(
        &self,
        input_id: Option<&str>,
        on_level: impl Fn(Level) + Send + 'static,
        events: Sender<ListenEvent>,
    ) -> Result<()> {
        let input_id = input_id.map(str::to_string);
        self.request(|reply| Cmd::StartListening {
            input_id,
            on_level: Box::new(on_level),
            events,
            reply,
        })
    }

    /// Ends the listener (no `Ended` event) and releases the microphone
    /// unless a monitor or a recording uses it. No-op if none.
    pub fn stop_listening(&self) -> Result<()> {
        self.request(|reply| Cmd::StopListening { reply })
    }

    fn request<T>(&self, make: impl FnOnce(Reply<T>) -> Cmd) -> Result<T> {
        let (reply, rx) = mpsc::sync_channel(1);
        self.tx
            .send(make(reply))
            .map_err(|_| AudioError::EngineStopped)?;
        rx.recv().map_err(|_| AudioError::EngineStopped)?
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // The notifier is not joined: drop may run inside a user callback,
        // i.e. on the notifier itself. It exits once its queue is drained.
    }
}

/// What silences the playback in progress without ending it: the echo
/// checks' hold and the user's pause, kept apart.
/// Also carries a seek asked of the playback in progress, taken by its
/// next output buffer.
#[derive(Debug)]
struct Holds {
    held: AtomicBool,
    paused: AtomicBool,
    /// The seconds to jump to, as `f64` bits; [`NO_SEEK`] when none.
    seek: AtomicU64,
}

/// No seek asked: a NaN's bits, never those of the finite seconds stored.
const NO_SEEK: u64 = u64::MAX;

impl Default for Holds {
    fn default() -> Self {
        Self {
            held: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            seek: AtomicU64::new(NO_SEEK),
        }
    }
}

impl Holds {
    fn silent(&self) -> bool {
        self.held.load(Ordering::Relaxed) || self.paused.load(Ordering::Relaxed)
    }

    fn ask_seek(&self, secs: f64) {
        self.seek.store(secs.to_bits(), Ordering::SeqCst);
    }

    fn clear_seek(&self) {
        self.seek.store(NO_SEEK, Ordering::SeqCst);
    }

    /// The seek asked since the last buffer, once.
    fn take_seek(&self) -> Option<f64> {
        match self.seek.swap(NO_SEEK, Ordering::AcqRel) {
            NO_SEEK => None,
            bits => Some(f64::from_bits(bits)),
        }
    }
}

/// How a playback ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEnd {
    /// Played to the end.
    Finished,
    /// `stop_playback`, another playback, or the engine shutting down.
    Stopped,
    /// The output device failed.
    Failed,
}

/// What a listener receives (see [`AudioEngine::start_listening`]).
#[derive(Debug, Clone, PartialEq)]
pub enum ListenEvent {
    /// Samples flow, mono, at this rate, from this device (its id). Sent at
    /// the start and after each [`Suspended`](Self::Suspended).
    Started { sample_rate: u32, device_id: String },
    /// About 20 ms of mono samples at the rate of the last `Started`, and
    /// when the first of them was captured (the host's capture timestamp:
    /// what the echo canceller aligns the playback with).
    Samples {
        samples: Vec<f32>,
        captured: Instant,
    },
    /// A recording has the microphone: nothing until `Started` again.
    Suspended,
    /// The listener ended: a monitor moved the input to another device, or
    /// another listener replaced it. Not sent by `stop_listening`.
    Ended(String),
    /// The listener ended because its device failed: the stream reported a
    /// fatal error, or the device could not be opened again after a
    /// recording. Its owner may move to another device.
    Failed(String),
}

enum Cmd {
    StartListening {
        input_id: Option<String>,
        on_level: LevelFn,
        events: Sender<ListenEvent>,
        reply: Reply<()>,
    },
    StopListening {
        reply: Reply<()>,
    },
    StartMonitor {
        input_id: Option<String>,
        on_level: LevelFn,
        reply: Reply<()>,
    },
    StopMonitor {
        reply: Reply<()>,
    },
    StartRecording {
        input_id: Option<String>,
        max_secs: f32,
        on_level: LevelFn,
        on_auto_stop: ClipFn,
        on_spectrum: Option<SpectrumFn>,
        reply: Reply<()>,
    },
    StopRecording {
        reply: Reply<Clip>,
    },
    IsRecording {
        reply: Reply<bool>,
    },
    Play {
        output_id: Option<String>,
        clip: Clip,
        start_secs: f64,
        on_start: StartFn,
        on_done: DoneFn,
        reply: Reply<()>,
    },
    StopPlayback {
        reply: Reply<()>,
    },
    SeekPlayback {
        secs: f64,
        reply: Reply<bool>,
    },
    // Posted by stream callbacks.
    RecordingFull {
        session: u64,
    },
    PlaybackFinished {
        session: u64,
    },
    PlaybackStarted {
        session: u64,
        at: Instant,
    },
    StreamFailed {
        session: u64,
    },
    Shutdown,
}

/// Messages for the notifier thread.
enum Note {
    Level(Level),
    MonitorSink(Option<LevelFn>),
    ListenSink(Option<LevelFn>),
    RecordSink(Option<LevelFn>),
    Run(Task),
}

/// Routes levels to the recording's callback if any, else the listener's,
/// else the monitor's.
fn run_notifier(rx: Receiver<Note>) {
    let mut monitor: Option<LevelFn> = None;
    let mut listen: Option<LevelFn> = None;
    let mut record: Option<LevelFn> = None;
    for note in rx {
        match note {
            Note::Level(l) => {
                if let Some(f) = record.as_ref().or(listen.as_ref()).or(monitor.as_ref()) {
                    f(l);
                }
            }
            Note::MonitorSink(f) => monitor = f,
            Note::ListenSink(f) => listen = f,
            Note::RecordSink(f) => record = f,
            Note::Run(task) => task(),
        }
    }
}

/// Recording buffer shared between the engine and the input callback.
struct RecBuf {
    session: u64,
    samples: Vec<f32>,
    max: usize,
    full_sent: bool,
    spectrum: Option<ChunkTap>,
}

/// Mono samples in chunks to a bounded queue; a full queue drops the chunk.
struct ChunkTap {
    tx: SyncSender<Vec<f32>>,
    buf: Vec<f32>,
    chunk: usize,
}

impl ChunkTap {
    fn push(&mut self, v: f32) {
        self.buf.push(v);
        if self.buf.len() >= self.chunk {
            let full = std::mem::take(&mut self.buf);
            self.buf = match self.tx.try_send(full) {
                // One allocation per 20 ms, as the listener tap does.
                Ok(()) => Vec::with_capacity(self.chunk),
                // Behind or gone: reuse the buffer, the chunk is lost.
                Err(TrySendError::Full(mut v) | TrySendError::Disconnected(mut v)) => {
                    v.clear();
                    v
                }
            };
        }
    }
}

/// The spectrum thread of a recording: ends when the recording's tap (the
/// queue's sender) is dropped.
fn spawn_spectrum(sample_rate: u32, mut on_frame: SpectrumFn) -> Result<SyncSender<Vec<f32>>> {
    let mut stream = SpectrumStream::new(sample_rate)?;
    let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(SPECTRUM_QUEUE);
    std::thread::Builder::new()
        .name("cs-audio-spectrum".into())
        .spawn(move || {
            for chunk in rx {
                for f in stream.push(&chunk) {
                    on_frame(f);
                }
            }
        })?;
    Ok(tx)
}

/// A listener's tap on the input, fed while no recording runs.
struct ListenTap {
    events: Sender<ListenEvent>,
    buf: Vec<f32>,
    chunk: usize,
    /// Capture time of `buf[0]`.
    started: Option<Instant>,
}

#[derive(Default)]
struct Capture {
    recording: Option<RecBuf>,
    listen: Option<ListenTap>,
}

fn lock(c: &Mutex<Capture>) -> MutexGuard<'_, Capture> {
    // A panic in the audio callback must not wedge the engine; the buffer is
    // still structurally valid.
    c.lock().unwrap_or_else(|e| e.into_inner())
}

struct InputSession {
    _stream: cpal::Stream,
    session: u64,
    device_id: String,
    sample_rate: u32,
    capture: Arc<Mutex<Capture>>,
    /// A monitor is attached and stays open after a recording ends.
    monitor: bool,
    recording: Option<ClipFn>,
}

struct ListenSub {
    device_id: String,
    events: Sender<ListenEvent>,
    /// Its tap is on the open input.
    attached: bool,
}

struct OutputSession {
    _stream: cpal::Stream,
    session: u64,
    on_start: Option<StartFn>,
    on_done: DoneFn,
}

struct Engine {
    cmd_tx: Sender<Cmd>,
    note_tx: Sender<Note>,
    tap: Arc<RenderTap>,
    hold: Arc<Holds>,
    next_session: u64,
    input: Option<InputSession>,
    output: Option<OutputSession>,
    listen: Option<ListenSub>,
}

impl Engine {
    fn new(
        cmd_tx: Sender<Cmd>,
        note_tx: Sender<Note>,
        tap: Arc<RenderTap>,
        hold: Arc<Holds>,
    ) -> Self {
        Engine {
            cmd_tx,
            note_tx,
            tap,
            hold,
            next_session: 0,
            input: None,
            output: None,
            listen: None,
        }
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        for cmd in rx {
            match cmd {
                Cmd::StartListening {
                    input_id,
                    on_level,
                    events,
                    reply,
                } => {
                    let _ = reply.send(self.start_listening(input_id.as_deref(), on_level, events));
                }
                Cmd::StopListening { reply } => {
                    self.stop_listening();
                    let _ = reply.send(Ok(()));
                }
                Cmd::StartMonitor {
                    input_id,
                    on_level,
                    reply,
                } => {
                    let _ = reply.send(self.start_monitor(input_id.as_deref(), on_level));
                }
                Cmd::StopMonitor { reply } => {
                    self.stop_monitor();
                    let _ = reply.send(Ok(()));
                }
                Cmd::StartRecording {
                    input_id,
                    max_secs,
                    on_level,
                    on_auto_stop,
                    on_spectrum,
                    reply,
                } => {
                    let r = self.start_recording(
                        input_id.as_deref(),
                        max_secs,
                        on_level,
                        on_auto_stop,
                        on_spectrum,
                    );
                    let _ = reply.send(r);
                }
                Cmd::StopRecording { reply } => {
                    let r = self
                        .finish_recording()
                        .map(|(clip, _)| clip)
                        .ok_or(AudioError::NotRecording);
                    let _ = reply.send(r);
                    self.sync_listen();
                }
                Cmd::IsRecording { reply } => {
                    let r = self.input.as_ref().is_some_and(|i| i.recording.is_some());
                    let _ = reply.send(Ok(r));
                }
                Cmd::Play {
                    output_id,
                    clip,
                    start_secs,
                    on_start,
                    on_done,
                    reply,
                } => {
                    let r = self.play(output_id.as_deref(), clip, start_secs, on_start, on_done);
                    let _ = reply.send(r);
                }
                Cmd::StopPlayback { reply } => {
                    self.stop_playback(PlaybackEnd::Stopped);
                    let _ = reply.send(Ok(()));
                }
                Cmd::SeekPlayback { secs, reply } => {
                    // Through the engine thread, not straight to the flag:
                    // a seek asked as a new playback starts must not land
                    // on that one.
                    let on = self.output.is_some() && secs.is_finite();
                    if on {
                        self.hold.ask_seek(secs.max(0.0));
                    }
                    let _ = reply.send(Ok(on));
                }
                Cmd::RecordingFull { session } => {
                    let current = self.input.as_ref().is_some_and(|i| {
                        i.recording.is_some()
                            && lock(&i.capture)
                                .recording
                                .as_ref()
                                .is_some_and(|r| r.session == session)
                    });
                    if current {
                        self.auto_stop_recording();
                    }
                }
                Cmd::PlaybackStarted { session, at } => {
                    if let Some(o) = self.output.as_mut().filter(|o| o.session == session)
                        && let Some(f) = o.on_start.take()
                    {
                        self.notify(Note::Run(Box::new(move || f(at))));
                    }
                }
                Cmd::PlaybackFinished { session }
                    if self.output.as_ref().is_some_and(|o| o.session == session) =>
                {
                    self.stop_playback(PlaybackEnd::Finished);
                }
                Cmd::StreamFailed { session }
                    if self.output.as_ref().is_some_and(|o| o.session == session) =>
                {
                    self.stop_playback(PlaybackEnd::Failed);
                }
                Cmd::StreamFailed { session }
                    if self.input.as_ref().is_some_and(|i| i.session == session) =>
                {
                    // The device is gone: hand over what was recorded and
                    // close the input, monitor and listener included.
                    if let Some(i) = self.input.as_mut() {
                        i.monitor = false;
                    }
                    self.fail_listen("the microphone stopped working".into());
                    self.auto_stop_recording();
                    self.close_input();
                }
                Cmd::PlaybackFinished { .. } | Cmd::StreamFailed { .. } => {}
                Cmd::Shutdown => break,
            }
        }
        self.stop_playback(PlaybackEnd::Stopped);
        self.end_listen(None);
        self.close_input();
    }

    fn notify(&self, note: Note) {
        let _ = self.note_tx.send(note);
    }

    fn next_session(&mut self) -> u64 {
        self.next_session += 1;
        self.next_session
    }

    fn close_input(&mut self) {
        if let Some(i) = self.input.take() {
            if let Some(sub) = self.listen.as_mut()
                && sub.attached
            {
                sub.attached = false;
                let _ = sub.events.send(ListenEvent::Suspended);
            }
            let monitor = i.monitor;
            // Dropping the stream stops its callback before returning, so no
            // level can be posted after the sink is cleared.
            drop(i);
            if monitor {
                self.notify(Note::MonitorSink(None));
            }
        }
    }

    /// Returns the open input if it is on `device_id`, else closes it and
    /// opens a new one.
    fn ensure_input(&mut self, device: cpal::Device, device_id: String) -> Result<()> {
        if self
            .input
            .as_ref()
            .is_some_and(|i| i.device_id == device_id)
        {
            return Ok(());
        }
        self.close_input();
        let session = self.next_session();
        let capture = Arc::new(Mutex::new(Capture::default()));
        let (stream, sample_rate) = open_input(
            &device,
            session,
            capture.clone(),
            self.cmd_tx.clone(),
            self.note_tx.clone(),
        )?;
        self.input = Some(InputSession {
            _stream: stream,
            session,
            device_id,
            sample_rate,
            capture,
            monitor: false,
            recording: None,
        });
        Ok(())
    }

    fn start_monitor(&mut self, input_id: Option<&str>, on_level: LevelFn) -> Result<()> {
        if self.input.as_ref().is_some_and(|i| i.recording.is_some()) {
            return Err(AudioError::Busy("recording in progress"));
        }
        let (device, device_id) = resolve(Direction::Input, input_id)?;
        if self
            .listen
            .as_ref()
            .is_some_and(|l| l.device_id != device_id)
        {
            // The user picked another microphone: the listener's owner
            // restarts it there.
            self.end_listen(Some("the input device changed".into()));
        }
        self.ensure_input(device, device_id)?;
        if let Some(i) = self.input.as_mut() {
            i.monitor = true;
        }
        self.notify(Note::MonitorSink(Some(on_level)));
        Ok(())
    }

    fn stop_monitor(&mut self) {
        let listening = self.listen.is_some();
        match self.input.as_mut() {
            Some(i) if i.recording.is_some() || listening => {
                i.monitor = false;
                self.notify(Note::MonitorSink(None));
            }
            Some(_) => self.close_input(),
            None => {}
        }
    }

    fn start_recording(
        &mut self,
        input_id: Option<&str>,
        max_secs: f32,
        on_level: LevelFn,
        on_auto_stop: ClipFn,
        on_spectrum: Option<SpectrumFn>,
    ) -> Result<()> {
        if self.input.as_ref().is_some_and(|i| i.recording.is_some()) {
            return Err(AudioError::Busy("already recording"));
        }
        let (device, device_id) = resolve(Direction::Input, input_id)?;
        self.ensure_input(device, device_id)?;
        let session = self.next_session();
        let Some(input) = self.input.as_mut() else {
            // ensure_input returned Ok, so the input is open.
            return Err(AudioError::EngineStopped);
        };
        let max = ((max_secs as f64 * input.sample_rate as f64).ceil() as usize).max(1);
        let spectrum = match on_spectrum {
            None => None,
            Some(f) => {
                let chunk = ((input.sample_rate as f32 * LISTEN_CHUNK_SECS) as usize).max(1);
                Some(ChunkTap {
                    tx: spawn_spectrum(input.sample_rate, f)?,
                    buf: Vec::with_capacity(chunk),
                    chunk,
                })
            }
        };
        // Allocate here, not in the audio callback.
        let buf = RecBuf {
            session,
            samples: Vec::with_capacity(max),
            max,
            full_sent: false,
            spectrum,
        };
        input.recording = Some(on_auto_stop);
        lock(&input.capture).recording = Some(buf);
        self.notify(Note::RecordSink(Some(on_level)));
        self.sync_listen();
        Ok(())
    }

    /// Ends the recording, if any. Closes the input unless a monitor should
    /// resume on it.
    fn finish_recording(&mut self) -> Option<(Clip, ClipFn)> {
        let input = self.input.as_mut()?;
        let on_auto_stop = input.recording.take()?;
        let buf = lock(&input.capture).recording.take();
        let clip = Clip::new(
            buf.map(|b| b.samples).unwrap_or_default(),
            input.sample_rate,
        );
        let keep = input.monitor || self.listen.is_some();
        self.notify(Note::RecordSink(None));
        if !keep {
            self.close_input();
        }
        Some((clip, on_auto_stop))
    }

    fn auto_stop_recording(&mut self) {
        if let Some((clip, on_auto_stop)) = self.finish_recording() {
            self.notify(Note::Run(Box::new(move || on_auto_stop(clip))));
        }
        self.sync_listen();
    }

    fn start_listening(
        &mut self,
        input_id: Option<&str>,
        on_level: LevelFn,
        events: Sender<ListenEvent>,
    ) -> Result<()> {
        let (device, device_id) = resolve(Direction::Input, input_id)?;
        self.end_listen(Some("replaced by another listener".into()));
        let recording = self.input.as_ref().is_some_and(|i| i.recording.is_some());
        if !recording {
            // Fail here, to the caller, rather than through an event.
            self.ensure_input(device, device_id.clone())?;
        }
        self.listen = Some(ListenSub {
            device_id,
            events: events.clone(),
            attached: false,
        });
        self.notify(Note::ListenSink(Some(on_level)));
        if recording {
            let _ = events.send(ListenEvent::Suspended);
        }
        self.sync_listen();
        Ok(())
    }

    fn stop_listening(&mut self) {
        self.end_listen(None);
        let release = self
            .input
            .as_ref()
            .is_some_and(|i| !i.monitor && i.recording.is_none());
        if release {
            self.close_input();
        }
    }

    /// Ends the listener, telling it why if `why` is given. Leaves the input
    /// open (callers close it when nobody else needs it).
    fn end_listen(&mut self, why: Option<String>) {
        let Some(sub) = self.listen.take() else {
            return;
        };
        if sub.attached
            && let Some(i) = self.input.as_ref()
        {
            lock(&i.capture).listen = None;
        }
        self.notify(Note::ListenSink(None));
        if let Some(why) = why {
            let _ = sub.events.send(ListenEvent::Ended(why));
        }
    }

    /// Ends the listener because its device failed ([`ListenEvent::Failed`]).
    fn fail_listen(&mut self, why: String) {
        if let Some(sub) = self.listen.as_ref() {
            let events = sub.events.clone();
            self.end_listen(None);
            let _ = events.send(ListenEvent::Failed(why));
        }
    }

    /// Puts the listener's tap where it belongs: off while a recording runs,
    /// on its device otherwise (opening it again if a recording on another
    /// device closed it).
    fn sync_listen(&mut self) {
        let recording = self.input.as_ref().is_some_and(|i| i.recording.is_some());
        let Some(sub) = self.listen.as_mut() else {
            return;
        };
        if recording {
            if sub.attached {
                sub.attached = false;
                if let Some(i) = self.input.as_ref() {
                    lock(&i.capture).listen = None;
                }
                let _ = sub.events.send(ListenEvent::Suspended);
            }
            return;
        }
        if sub.attached {
            return;
        }
        let device_id = sub.device_id.clone();
        let opened = resolve(Direction::Input, Some(&device_id))
            .and_then(|(device, id)| self.ensure_input(device, id));
        if let Err(e) = opened {
            self.fail_listen(e.to_string());
            return;
        }
        let (Some(input), Some(sub)) = (self.input.as_ref(), self.listen.as_mut()) else {
            return;
        };
        let chunk = ((input.sample_rate as f32 * LISTEN_CHUNK_SECS) as usize).max(1);
        lock(&input.capture).listen = Some(ListenTap {
            events: sub.events.clone(),
            buf: Vec::with_capacity(chunk),
            chunk,
            started: None,
        });
        sub.attached = true;
        let _ = sub.events.send(ListenEvent::Started {
            sample_rate: input.sample_rate,
            device_id: input.device_id.clone(),
        });
    }

    fn play(
        &mut self,
        output_id: Option<&str>,
        clip: Clip,
        start_secs: f64,
        on_start: StartFn,
        on_done: DoneFn,
    ) -> Result<()> {
        self.stop_playback(PlaybackEnd::Stopped);
        let (device, _) = resolve(Direction::Output, output_id)?;
        let session = self.next_session();
        self.hold.held.store(false, Ordering::SeqCst);
        self.hold.paused.store(false, Ordering::SeqCst);
        self.hold.clear_seek();
        let stream = open_output(
            &device,
            session,
            clip,
            start_secs,
            self.cmd_tx.clone(),
            self.tap.clone(),
            self.hold.clone(),
        )?;
        self.output = Some(OutputSession {
            _stream: stream,
            session,
            on_start: Some(on_start),
            on_done,
        });
        Ok(())
    }

    fn stop_playback(&mut self, end: PlaybackEnd) {
        // A stopped playback is not paused any more: the flag would leak
        // into the next one's first buffers (a seek too).
        self.hold.paused.store(false, Ordering::SeqCst);
        self.hold.clear_seek();
        if let Some(o) = self.output.take() {
            drop(o._stream);
            let on_done = o.on_done;
            self.notify(Note::Run(Box::new(move || on_done(end))));
        }
    }
}

fn is_fatal(e: &cpal::Error) -> bool {
    !matches!(
        e.kind(),
        cpal::ErrorKind::Xrun | cpal::ErrorKind::DeviceChanged | cpal::ErrorKind::RealtimeDenied
    )
}

fn error_callback(session: u64, cmd_tx: Sender<Cmd>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |e| {
        if is_fatal(&e) {
            let _ = cmd_tx.send(Cmd::StreamFailed { session });
        }
    }
}

/// Dispatches a generic stream builder over the device's sample format.
macro_rules! with_sample_type {
    ($format:expr, $f:ident ( $($arg:expr),* )) => {
        match $format {
            SampleFormat::I8 => $f::<i8>($($arg),*),
            SampleFormat::I16 => $f::<i16>($($arg),*),
            SampleFormat::I24 => $f::<cpal::I24>($($arg),*),
            SampleFormat::I32 => $f::<i32>($($arg),*),
            SampleFormat::I64 => $f::<i64>($($arg),*),
            SampleFormat::U8 => $f::<u8>($($arg),*),
            SampleFormat::U16 => $f::<u16>($($arg),*),
            SampleFormat::U24 => $f::<cpal::U24>($($arg),*),
            SampleFormat::U32 => $f::<u32>($($arg),*),
            SampleFormat::U64 => $f::<u64>($($arg),*),
            SampleFormat::F32 => $f::<f32>($($arg),*),
            SampleFormat::F64 => $f::<f64>($($arg),*),
            other => Err(AudioError::UnsupportedFormat(other.to_string())),
        }
    };
}

fn open_input(
    device: &cpal::Device,
    session: u64,
    capture: Arc<Mutex<Capture>>,
    cmd_tx: Sender<Cmd>,
    note_tx: Sender<Note>,
) -> Result<(cpal::Stream, u32)> {
    let supported = device.default_input_config()?;
    let config = supported.config();
    let rate = config.sample_rate;
    let stream = with_sample_type!(
        supported.sample_format(),
        build_input(device, &config, session, capture, cmd_tx, note_tx)
    )?;
    stream.play()?;
    Ok((stream, rate))
}

fn build_input<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    session: u64,
    capture: Arc<Mutex<Capture>>,
    cmd_tx: Sender<Cmd>,
    note_tx: Sender<Note>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels.max(1) as usize;
    let inv = 1.0 / channels as f32;
    let mut meter = LevelMeter::for_stream(config.sample_rate, config.channels, LEVEL_RATE_HZ);
    let err_cb = error_callback(session, cmd_tx.clone());
    let rate = f64::from(config.sample_rate.max(1));
    let data_cb = move |data: &[T], info: &cpal::InputCallbackInfo| {
        // When the first frame of this buffer was captured: now, minus how
        // long ago the host says it was.
        let ts = info.timestamp();
        let now = Instant::now();
        let captured = now
            .checked_sub(ts.callback.duration_since(ts.capture))
            .unwrap_or(now);
        let mut cap = lock(&capture);
        let cap = &mut *cap;
        let mut rec = cap.recording.as_mut();
        // A recording has the samples; the listener waits (it is detached
        // by then anyway, this is only belt and braces).
        let mut tap = if rec.is_none() {
            cap.listen.as_mut()
        } else {
            None
        };
        // Buffer sizes vary between callbacks on some hosts; everything below
        // works frame by frame and keeps its state across calls.
        for (j, frame) in data.chunks_exact(channels).enumerate() {
            let mut sum = 0.0f32;
            for &s in frame {
                let v: f32 = s.to_sample();
                sum += v;
                if let Some(level) = meter.push(v) {
                    let _ = note_tx.send(Note::Level(level));
                }
            }
            if let Some(t) = tap.as_deref_mut() {
                if t.buf.is_empty() {
                    t.started = Some(captured + Duration::from_secs_f64(j as f64 / rate));
                }
                t.buf.push(sum * inv);
                if t.buf.len() >= t.chunk {
                    // One small allocation per 20 ms, like the channel's
                    // own node: cheap next to the callback's period.
                    let full = std::mem::replace(&mut t.buf, Vec::with_capacity(t.chunk));
                    let _ = t.events.send(ListenEvent::Samples {
                        samples: full,
                        captured: t.started.take().unwrap_or(captured),
                    });
                }
            }
            if let Some(r) = rec.as_deref_mut() {
                if r.samples.len() < r.max {
                    r.samples.push(sum * inv);
                    if let Some(t) = r.spectrum.as_mut() {
                        t.push(sum * inv);
                    }
                }
                if r.samples.len() >= r.max && !r.full_sent {
                    r.full_sent = true;
                    let _ = cmd_tx.send(Cmd::RecordingFull { session: r.session });
                }
            }
        }
    };
    Ok(device.build_input_stream::<T, _, _>(*config, data_cb, err_cb, None)?)
}

fn open_output(
    device: &cpal::Device,
    session: u64,
    clip: Clip,
    start_secs: f64,
    cmd_tx: Sender<Cmd>,
    tap: Arc<RenderTap>,
    hold: Arc<Holds>,
) -> Result<cpal::Stream> {
    let supported = device.default_output_config()?;
    let config = supported.config();
    let clip = clip.resample(config.sample_rate)?;
    let feed = OutputFeed::new(clip.samples, config.sample_rate).starting_at(start_secs);
    let stream = with_sample_type!(
        supported.sample_format(),
        build_output(device, &config, session, feed, cmd_tx, tap, hold)
    )?;
    stream.play()?;
    Ok(stream)
}

fn build_output<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    session: u64,
    mut feed: OutputFeed,
    cmd_tx: Sender<Cmd>,
    tap: Arc<RenderTap>,
    hold: Arc<Holds>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let rate = config.sample_rate;
    let channels = config.channels.max(1) as usize;
    let mut done_sent = false;
    let mut started_sent = false;
    let mut mono = Vec::new();
    let err_cb = error_callback(session, cmd_tx.clone());
    let data_cb = move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
        let ts = info.timestamp();
        let now = Instant::now();
        // When this buffer's first frame reaches the speaker.
        let plays_at = now + ts.playback.duration_since(ts.callback);
        if !started_sent {
            started_sent = true;
            let _ = cmd_tx.send(Cmd::PlaybackStarted {
                session,
                at: plays_at,
            });
        }
        // Sized once; a host that changes its buffer size reallocates.
        mono.resize(out.len() / channels, 0.0);
        if let Some(secs) = hold.take_seek() {
            feed.seek(secs);
        }
        let finished = feed.fill_held(&mut mono, plays_at, now, hold.silent());
        // The echo canceller's copy: exactly what goes to the device.
        if let Some(mut w) = tap.writer(mono.len()) {
            for &v in &mono {
                w.push(v);
            }
            w.commit(rate, plays_at, session);
        }
        for (frame, &v) in out.chunks_mut(channels).zip(&mono) {
            let t: T = v.to_sample();
            frame.fill(t);
        }
        if finished && !done_sent {
            done_sent = true;
            let _ = cmd_tx.send(Cmd::PlaybackFinished { session });
        }
    };
    Ok(device.build_output_stream::<T, _, _>(*config, data_cb, err_cb, None)?)
}

/// What one playback writes into each output buffer, and when it is over:
/// the clip, then silence until the clip's last sample has reached the
/// speaker (by the callback's playback timestamp) and at least
/// [`PLAYBACK_TAIL_SECS`] of silence was written. Ending on the written
/// samples alone dropped the stream while its last buffers were still
/// queued in the device, which cut the end of every sentence on an output
/// with more latency than the tail.
struct OutputFeed {
    samples: Vec<f32>,
    rate: u32,
    pos: usize,
    /// 0 when held, 1 when playing; ramps between them per sample.
    gain: f32,
    ramp_step: f32,
    tail: usize,
    tail_frames: usize,
    /// When the clip's last sample reaches the speaker, once written.
    last_at: Option<Instant>,
    /// When it was written (for the drain cap).
    written_at: Option<Instant>,
    /// A jump asked (a frame index), made once the sound has faded out.
    seek_to: Option<usize>,
}

impl OutputFeed {
    fn new(samples: Vec<f32>, rate: u32) -> Self {
        Self {
            samples,
            rate,
            pos: 0,
            gain: 1.0,
            ramp_step: 1.0 / (rate.max(1) as f32 * HOLD_RAMP_SECS),
            tail: 0,
            tail_frames: (rate as f32 * PLAYBACK_TAIL_SECS) as usize,
            last_at: None,
            written_at: None,
            seek_to: None,
        }
    }

    /// The frame `secs` into the clip, rounded to the nearest, within it.
    fn frame_of(&self, secs: f64) -> usize {
        let f = (secs.max(0.0) * f64::from(self.rate)).round();
        if f.is_finite() {
            (f as usize).min(self.samples.len())
        } else {
            0
        }
    }

    /// Starts `secs` into the clip: nothing before it is written, and no
    /// fade beyond the clip's own (it is the playback's first sound).
    fn starting_at(mut self, secs: f64) -> Self {
        self.pos = self.frame_of(secs);
        self
    }

    /// Asks a jump to `secs` into the clip: the sound fades out, the
    /// position moves, the sound fades back in (when not held).
    fn seek(&mut self, secs: f64) {
        self.seek_to = Some(self.frame_of(secs));
    }

    /// The jump itself, at a moment of silence; the end is judged again
    /// from the new place (`at`: when the next frame plays).
    fn jump(&mut self, to: usize, at: Instant, now: Instant) {
        self.pos = to;
        self.tail = 0;
        if to >= self.samples.len() {
            self.last_at = Some(at);
            self.written_at = Some(now);
        } else {
            self.last_at = None;
            self.written_at = None;
        }
    }

    /// Fills `out` (mono frames) for a buffer whose first frame plays at
    /// `plays_at`, written at `now`; true once the playback is over.
    #[cfg(test)]
    fn fill(&mut self, out: &mut [f32], plays_at: Instant, now: Instant) -> bool {
        self.fill_held(out, plays_at, now, false)
    }

    /// [`fill`](Self::fill), held (`held`): the clip fades out over
    /// [`HOLD_RAMP_SECS`], then silence is written and the clip does not
    /// advance; released, it fades back in from where it stopped.
    fn fill_held(&mut self, out: &mut [f32], plays_at: Instant, now: Instant, held: bool) -> bool {
        let frame_secs = 1.0 / f64::from(self.rate.max(1));
        for (j, o) in out.iter_mut().enumerate() {
            let target = if held || self.seek_to.is_some() {
                0.0
            } else {
                1.0
            };
            if self.gain < target {
                self.gain = (self.gain + self.ramp_step).min(1.0);
            } else if self.gain > target {
                self.gain = (self.gain - self.ramp_step).max(0.0);
            }
            if self.gain <= 0.0
                && let Some(to) = self.seek_to.take()
            {
                let at = plays_at + Duration::from_secs_f64(j as f64 * frame_secs);
                self.jump(to, at, now);
            }
            if self.gain <= 0.0 && self.pos < self.samples.len() {
                *o = 0.0;
                continue;
            }
            let gain = self.gain;
            *o = match self.samples.get(self.pos) {
                Some(&s) => {
                    self.pos += 1;
                    if self.pos == self.samples.len() {
                        self.last_at =
                            Some(plays_at + Duration::from_secs_f64((j + 1) as f64 * frame_secs));
                        self.written_at = Some(now);
                    }
                    if s.is_finite() {
                        s.clamp(-1.0, 1.0) * gain
                    } else {
                        0.0
                    }
                }
                None => {
                    self.tail += 1;
                    0.0
                }
            };
        }
        // Nothing left from the start (an empty clip, or one started at
        // its end): over once this buffer is heard.
        if self.pos >= self.samples.len() && self.last_at.is_none() && self.seek_to.is_none() {
            self.last_at = Some(plays_at);
            self.written_at = Some(now);
        }
        let (Some(last_at), Some(written_at)) = (self.last_at, self.written_at) else {
            return false;
        };
        let heard = now >= last_at + Duration::from_secs_f64(PLAYBACK_DRAIN_MARGIN_SECS);
        let cap = now.duration_since(written_at).as_secs_f64() >= PLAYBACK_DRAIN_MAX_SECS;
        self.tail >= self.tail_frames && (heard || cap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake device: buffers of `buf` frames at 48 kHz, each played
    /// `latency` after it is written, the clock advancing one buffer per
    /// callback. Returns how many of the clip's samples reached the speaker
    /// before the stream would be dropped, and when (device time) it ended.
    fn run_feed(clip: &[f32], buf: usize, latency: Duration) -> (usize, Duration) {
        let rate = 48_000u32;
        let t0 = Instant::now();
        let mut feed = OutputFeed::new(clip.to_vec(), rate);
        let mut out = vec![0.0f32; buf];
        let mut written = Vec::new();
        for k in 0.. {
            let now = t0 + Duration::from_secs_f64((k * buf) as f64 / f64::from(rate));
            let done = feed.fill(&mut out, now + latency, now);
            written.extend_from_slice(&out);
            if done {
                // Dropped now: only what reached the speaker by `now` was heard.
                let elapsed = now.duration_since(t0);
                let played_frames = ((elapsed.as_secs_f64() - latency.as_secs_f64()).max(0.0)
                    * f64::from(rate)) as usize;
                let heard = written[..played_frames.min(written.len())]
                    .iter()
                    .filter(|&&v| v != 0.0)
                    .count();
                return (heard, elapsed);
            }
            assert!(k < 100_000, "never finished");
        }
        unreachable!()
    }

    #[test]
    fn playback_ends_after_the_last_sample_reached_the_speaker() {
        // 0.5 s of non-zero samples, as consecutive sentences: each is a new
        // stream; every sample given must be played before the end is said.
        let clip = vec![0.25f32; 24_000];
        for latency_ms in [0u64, 12, 100, 150, 250, 400] {
            let latency = Duration::from_millis(latency_ms);
            let mut heard_total = 0;
            for _ in 0..3 {
                let (heard, ended) = run_feed(&clip, 512, latency);
                assert_eq!(heard, clip.len(), "latency {latency_ms} ms: tail cut");
                assert!(ended >= Duration::from_millis(500) + latency);
                // Not much later than needed: tail or drain margin plus a buffer.
                let slack = ended.as_secs_f64() - 0.5;
                let need = (PLAYBACK_TAIL_SECS as f64)
                    .max(latency.as_secs_f64() + PLAYBACK_DRAIN_MARGIN_SECS);
                assert!(
                    slack <= need + 512.0 / 48_000.0 + 1e-6,
                    "{latency_ms}: {slack}"
                );
                heard_total += heard;
            }
            assert_eq!(heard_total, 3 * clip.len());
        }
        // A bogus latency does not hold the stream forever.
        let (_, ended) = run_feed(&clip, 512, Duration::from_secs(30));
        assert!(ended < Duration::from_secs_f64(0.5 + PLAYBACK_DRAIN_MAX_SECS + 0.05));
        // An empty clip still ends.
        let (heard, _) = run_feed(&[], 512, Duration::from_millis(20));
        assert_eq!(heard, 0);
    }

    /// The user's pause: the position is kept while paused (silence, the
    /// playback not over), and once resumed the clip ends as late as the
    /// pause lasted, every sample played.
    #[test]
    fn a_paused_playback_keeps_its_place_and_ends_after_the_rest() {
        let rate = 48_000u32;
        let buf = 480; // 10 ms
        let clip = vec![0.25f32; 48_000]; // 1 s
        let t0 = Instant::now();
        let mut feed = OutputFeed::new(clip.clone(), rate);
        let mut out = vec![0.0f32; buf];
        let mut heard = 0usize;
        let mut ended = None;
        for k in 0..1000u32 {
            let now = t0 + Duration::from_millis(u64::from(k) * 10);
            // Paused from 0.3 s to 0.8 s.
            let paused = (30..80).contains(&k);
            let done = feed.fill_held(&mut out, now, now, paused);
            heard += out.iter().filter(|&&v| v != 0.0).count();
            if paused && k > 32 {
                assert!(out.iter().all(|&v| v == 0.0), "silence while paused");
                assert!(!done, "a paused playback is not over");
            }
            if done {
                ended = Some(Duration::from_millis(u64::from(k) * 10));
                break;
            }
        }
        // Every sample but those faded during the two ramps.
        let ramp = (rate as f32 * HOLD_RAMP_SECS) as usize * 2 + 2;
        assert!(heard + ramp >= clip.len(), "{heard}");
        let ended = ended.expect("ended");
        // 1 s of sound plus the 0.5 s pause plus the tail.
        assert!(ended >= Duration::from_millis(1_500), "{ended:?}");
        assert!(
            ended
                <= Duration::from_millis(1_500)
                    + Duration::from_secs_f32(PLAYBACK_TAIL_SECS)
                    + Duration::from_millis(60),
            "{ended:?}"
        );
    }

    #[test]
    fn engine_is_send_sync() {
        fn check<T: Send + Sync>() {}
        check::<AudioEngine>();
    }

    #[test]
    fn engine_without_streams() {
        let engine = AudioEngine::new().unwrap();
        assert!(matches!(
            engine.stop_recording(),
            Err(AudioError::NotRecording)
        ));
        assert!(!engine.is_recording());
        engine.stop_monitor().unwrap();
        engine.stop_playback().unwrap();
        engine.stop_listening().unwrap();
        let (tx, _rx) = mpsc::channel();
        assert!(matches!(
            engine.start_listening(Some("no-such-device"), |_| {}, tx),
            Err(AudioError::DeviceNotFound(_) | AudioError::Backend(_))
        ));
        assert!(matches!(
            engine.start_recording(None, 0.0, |_| {}, |_| {}),
            Err(AudioError::InvalidArgument(_))
        ));
        // Enumeration itself can fail on a machine with no audio host (CI);
        // either way no stream may be opened for an unknown id.
        assert!(matches!(
            engine.start_monitor(Some("no-such-device"), |_| {}),
            Err(AudioError::DeviceNotFound(_) | AudioError::Backend(_))
        ));
        assert!(matches!(
            engine.play(Some("no-such-device"), Clip::new(vec![0.0], 48_000), || {}),
            Err(AudioError::DeviceNotFound(_) | AudioError::Backend(_))
        ));
        drop(engine);
    }

    /// Needs a microphone: `cargo test -p cs-audio -- --ignored`.
    #[test]
    #[ignore]
    fn recording_reuses_monitor_and_monitor_resumes() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        let engine = AudioEngine::new().unwrap();
        let mon = Arc::new(AtomicUsize::new(0));
        let rec = Arc::new(AtomicUsize::new(0));
        let m = mon.clone();
        engine
            .start_monitor(None, move |_| {
                m.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(mon.load(Ordering::SeqCst) > 0);
        let r = rec.clone();
        engine
            .start_recording(
                None,
                10.0,
                move |_| {
                    r.fetch_add(1, Ordering::SeqCst);
                },
                |_| panic!("must not auto-stop"),
            )
            .unwrap();
        assert!(engine.is_recording());
        assert!(matches!(
            engine.start_monitor(None, |_| {}),
            Err(AudioError::Busy(_))
        ));
        std::thread::sleep(Duration::from_millis(100));
        let mon_before = mon.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(400));
        let clip = engine.stop_recording().unwrap();
        assert!(clip.duration_secs() > 0.3, "{}", clip.duration_secs());
        assert!(rec.load(Ordering::SeqCst) > 5);
        // At most one level queued before the switch reaches the monitor.
        assert!(mon.load(Ordering::SeqCst) <= mon_before + 1);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            mon.load(Ordering::SeqCst) > mon_before + 3,
            "monitor resumed"
        );
        engine.stop_monitor().unwrap();
    }

    /// Needs an output device; plays a short tone.
    #[test]
    #[ignore]
    fn new_playback_stops_previous_and_on_done_fires_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;
        let engine = AudioEngine::new().unwrap();
        let done = Arc::new(AtomicUsize::new(0));
        let quiet = Clip::new(vec![0.0; 48_000 * 5], 48_000);
        let d = done.clone();
        engine
            .play(None, quiet, move || {
                d.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
        let (tx, rx) = mpsc::channel();
        engine
            .play(None, crate::test_tone(), move || tx.send(()).unwrap())
            .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        engine.stop_playback().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(done.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn chunk_tap_drops_rather_than_blocks() {
        let (tx, rx) = mpsc::sync_channel(1);
        let mut tap = ChunkTap {
            tx,
            buf: Vec::with_capacity(4),
            chunk: 4,
        };
        // Three chunks into a queue of one, nobody reading: never blocks.
        for i in 0..12 {
            tap.push(i as f32);
        }
        assert_eq!(rx.try_recv().unwrap(), [0.0, 1.0, 2.0, 3.0]);
        assert!(rx.try_recv().is_err());
        tap.push(1.0);
        assert_eq!(
            tap.buf,
            [1.0],
            "the dropped chunk's buffer is reused, empty"
        );
        drop(rx);
        for _ in 0..8 {
            tap.push(0.0);
        }
    }

    #[test]
    fn spectrum_thread_ends_with_its_tap() {
        let (out_tx, out_rx) = mpsc::channel();
        let tx = spawn_spectrum(
            48_000,
            Box::new(move |f| {
                let _ = out_tx.send(f);
            }),
        )
        .unwrap();
        tx.send(vec![0.0; 1600 * 3]).unwrap();
        drop(tx);
        // The thread drains its queue, then ends, dropping `out_tx`.
        let frames: Vec<_> = out_rx.iter().collect();
        assert_eq!(frames.len(), 3);
    }

    #[test]
    fn notifier_routes_levels() {
        let (tx, rx) = mpsc::channel();
        let (out_tx, out_rx) = mpsc::channel::<&'static str>();
        let h = std::thread::spawn(move || run_notifier(rx));
        let m = out_tx.clone();
        tx.send(Note::Level(Level::SILENCE)).unwrap(); // no sink: dropped
        tx.send(Note::MonitorSink(Some(Box::new(move |_| {
            m.send("monitor").unwrap()
        }))))
        .unwrap();
        tx.send(Note::Level(Level::SILENCE)).unwrap();
        let r = out_tx.clone();
        tx.send(Note::RecordSink(Some(Box::new(move |_| {
            r.send("record").unwrap()
        }))))
        .unwrap();
        tx.send(Note::Level(Level::SILENCE)).unwrap();
        let l = out_tx.clone();
        tx.send(Note::ListenSink(Some(Box::new(move |_| {
            l.send("listen").unwrap()
        }))))
        .unwrap();
        tx.send(Note::Level(Level::SILENCE)).unwrap();
        tx.send(Note::RecordSink(None)).unwrap();
        tx.send(Note::Level(Level::SILENCE)).unwrap();
        tx.send(Note::ListenSink(None)).unwrap();
        tx.send(Note::Level(Level::SILENCE)).unwrap();
        tx.send(Note::Run(Box::new(move || out_tx.send("task").unwrap())))
            .unwrap();
        drop(tx);
        h.join().unwrap();
        let got: Vec<_> = out_rx.iter().collect();
        assert_eq!(
            got,
            ["monitor", "record", "record", "listen", "monitor", "task"]
        );
    }

    #[test]
    fn a_held_playback_stops_advancing_and_goes_on_from_there() {
        let rate = 48_000u32;
        let clip: Vec<f32> = (0..4800).map(|i| 0.5 + (i as f32) * 0.0).collect();
        let mut feed = OutputFeed::new(clip, rate);
        let t0 = Instant::now();
        let mut out = vec![0.0f32; 480];
        feed.fill_held(&mut out, t0, t0, false);
        let before = feed.pos;
        assert_eq!(before, 480);
        // Held: a fade of 8 ms (384 frames), then silence without advancing.
        assert!(!feed.fill_held(&mut out, t0, t0, true));
        let faded = feed.pos;
        assert!(faded > before && faded < before + 480, "{faded}");
        assert!(out[0] > 0.4 && out[479] == 0.0);
        for w in out.windows(2) {
            assert!((w[0] - w[1]).abs() <= 0.5 / 384.0 + 1e-4, "a click");
        }
        for _ in 0..10 {
            assert!(!feed.fill_held(&mut out, t0, t0, true));
            assert!(out.iter().all(|v| *v == 0.0));
        }
        assert_eq!(feed.pos, faded);
        // Released: from where it stopped, fading in.
        feed.fill_held(&mut out, t0, t0, false);
        assert_eq!(feed.pos, faded + 480);
        assert!(out[0] < 0.01 && out[479] > 0.49);
    }

    /// A clip whose every sample is distinct, to read where it plays from.
    fn ramp_clip(n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.1 + i as f32 * 1e-6).collect()
    }

    #[test]
    fn a_seek_while_paused_lands_on_the_exact_frame_and_stays_paused() {
        let rate = 48_000u32;
        let clip = ramp_clip(48_000);
        let mut feed = OutputFeed::new(clip.clone(), rate);
        let t0 = Instant::now();
        let mut out = vec![0.0f32; 480];
        feed.fill_held(&mut out, t0, t0, false);
        // Paused (faded out, silent), then moved: no sound, the exact frame.
        feed.fill_held(&mut out, t0, t0, true);
        feed.fill_held(&mut out, t0, t0, true);
        feed.seek(0.5);
        assert!(!feed.fill_held(&mut out, t0, t0, true));
        assert!(out.iter().all(|v| *v == 0.0), "still silent");
        assert_eq!(feed.pos, 24_000);
        assert!(!feed.fill_held(&mut out, t0, t0, true));
        assert_eq!(feed.pos, 24_000, "a paused playback does not advance");
        // Resumed: fades in from that frame, then plays it as it is.
        feed.fill_held(&mut out, t0, t0, false);
        assert!(out[0] < 0.001);
        assert!((out[0] - clip[24_000] / 384.0).abs() < 1e-6, "{}", out[0]);
        assert_eq!(out[400], clip[24_400]);
        assert_eq!(feed.pos, 24_480);
    }

    #[test]
    fn a_seek_while_playing_fades_out_jumps_and_fades_in_without_a_click() {
        let rate = 48_000u32;
        let clip = vec![0.5f32; 48_000];
        let mut feed = OutputFeed::new(clip, rate);
        let t0 = Instant::now();
        let mut out = vec![0.0f32; 480];
        feed.fill_held(&mut out, t0, t0, false);
        feed.seek(0.25);
        let mut all = Vec::new();
        for _ in 0..3 {
            assert!(!feed.fill_held(&mut out, t0, t0, false));
            all.extend_from_slice(&out);
        }
        assert!(all.contains(&0.0), "it went silent for the jump");
        for w in all.windows(2) {
            assert!((w[0] - w[1]).abs() <= 0.5 / 384.0 + 1e-4, "a click");
        }
        assert_eq!(*all.last().unwrap(), 0.5, "back at full level");
        // 0.25 s, then whatever was written since, gain above zero.
        let advanced = all.iter().rev().take_while(|v| **v > 0.0).count();
        assert_eq!(feed.pos, 12_000 + advanced);
    }

    #[test]
    fn a_seek_near_the_end_ends_it_and_a_seek_back_from_the_tail_goes_on() {
        let rate = 48_000u32;
        let buf = 480;
        let t0 = Instant::now();
        let at = |k: u32| t0 + Duration::from_millis(u64::from(k) * 10);
        // 1 s clip, moved to 0.98 s after 0.1 s: over in well under a second.
        let mut feed = OutputFeed::new(vec![0.3f32; 48_000], rate);
        let mut out = vec![0.0f32; buf];
        let mut ended = None;
        for k in 0..200u32 {
            if k == 10 {
                feed.seek(0.98);
            }
            if feed.fill_held(&mut out, at(k), at(k), false) {
                ended = Some(k);
                break;
            }
        }
        let k = ended.expect("ended");
        let tail_ms = (PLAYBACK_TAIL_SECS * 1000.0) as u32;
        assert!(
            k * 10 >= 100 + 20 && k * 10 <= 100 + 20 + tail_ms + 40,
            "{k}"
        );
        // Moved past the end: over too.
        let mut feed = OutputFeed::new(vec![0.3f32; 48_000], rate);
        feed.seek(5.0);
        let mut ended = None;
        for k in 0..200u32 {
            if feed.fill_held(&mut out, at(k), at(k), false) {
                ended = Some(k);
                break;
            }
        }
        assert!(ended.expect("ended") * 10 <= tail_ms + 40);
        // A 0.2 s clip played out, moved back to its start from the tail:
        // it plays again before it ends.
        let mut feed = OutputFeed::new(vec![0.3f32; 9_600], rate);
        for k in 0..21u32 {
            assert!(!feed.fill_held(&mut out, at(k), at(k), false));
        }
        assert_eq!(feed.pos, 9_600);
        feed.seek(0.0);
        let mut heard = 0;
        let mut ended = None;
        for k in 21..200u32 {
            let done = feed.fill_held(&mut out, at(k), at(k), false);
            heard += out.iter().filter(|v| **v != 0.0).count();
            if done {
                ended = Some(k);
                break;
            }
        }
        assert!(heard >= 9_600 - 384, "{heard}");
        assert!(ended.expect("ended") * 10 >= 210 + 200, "{ended:?}");
    }

    #[test]
    fn a_playback_started_further_in_writes_from_there_without_a_fade() {
        let rate = 48_000u32;
        let clip = ramp_clip(48_000);
        let mut feed = OutputFeed::new(clip.clone(), rate).starting_at(0.5);
        let t0 = Instant::now();
        let mut out = vec![0.0f32; 480];
        feed.fill_held(&mut out, t0, t0, false);
        assert_eq!(out[0], clip[24_000]);
        assert_eq!(out[479], clip[24_479]);
        // Started at (or past) the end: nothing written, over after the tail.
        let mut feed = OutputFeed::new(clip, rate).starting_at(9.0);
        let mut done = false;
        for k in 0..100u32 {
            let now = t0 + Duration::from_millis(u64::from(k) * 10);
            if feed.fill_held(&mut out, now, now, false) {
                done = true;
                break;
            }
            assert!(out.iter().all(|v| *v == 0.0));
        }
        assert!(done);
    }

    #[test]
    fn a_seek_is_taken_once_and_cleared_by_a_new_playback() {
        let h = Holds::default();
        assert_eq!(h.take_seek(), None);
        h.ask_seek(1.25);
        assert_eq!(h.take_seek(), Some(1.25));
        assert_eq!(h.take_seek(), None);
        h.ask_seek(0.0);
        h.clear_seek();
        assert_eq!(h.take_seek(), None);
    }
}
