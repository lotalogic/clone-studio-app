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

//! Hands-free conversation: the microphone stays open, utterances are
//! detected by themselves and each one runs a voice turn (see "assistant:
//! hands-free" in api.ts). Wiring only: the audio tap is cs-audio's
//! (`start_listening`), the detector cs-audio's `VoiceDetector` over
//! cs-engine's Silero VAD, the turn-taking rules cs-agent's `handsfree`,
//! and the turn itself `assistant::hands_free_turn`.
//!
//! One listener thread per session: it resamples the device's audio to
//! 16 kHz (on loudspeakers through the echo canceller, cs-audio's
//! `EchoCleaner`, with what the app plays as its reference), scores and
//! segments it, applies the turn-taking gate, and hands each utterance to
//! the async runtime. Audio that is not part of an utterance is dropped as
//! it goes; nothing is written to disk.

use cs_agent::handsfree::{Ear, Interruption, Moment, OnSpeech, TurnState, TurnTaking};
use cs_audio::{
    AEC_SAMPLE_RATE, EchoCleaner, ListenEvent, RenderBlock, RenderTap, SpectrumStream,
    SpeechScorer, StreamResampler, VAD_SAMPLE_RATE, VadEvent, VadOptions, VoiceDetector,
};
use cs_engine::models::DownloadProgress;
use cs_engine::{Junk, SileroVad};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::assistant;
use crate::commands::{Direction, blocking, emit, level_emitter, on_device};
use crate::error::{Error, Result};
use crate::presence;
use crate::settings::Settings;
use crate::state::AppState;

pub const EV_HANDS_FREE: &str = "assistant://hands-free";
pub const EV_HANDS_FREE_NOTE: &str = "assistant://hands-free-note";

/// How often the listener looks at its stop flag when no audio comes.
const POLL: Duration = Duration::from_millis(100);
/// How long a press waits for the listener to hand over the utterance in
/// progress (it looks between audio chunks, every 10 to 100 ms).
const FINISH_WAIT: Duration = Duration::from_millis(500);
/// How long after a running loopback failed it is opened again.
const LOOPBACK_RETRY: Duration = Duration::from_secs(10);

/// A press's request to end the utterance in progress now, answered with
/// whether one was handed over as a piece.
type FinishSlot = Arc<Mutex<Option<tokio::sync::oneshot::Sender<bool>>>>;

/// `HandsFreeState` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HfState {
    Off,
    Starting,
    Waiting,
    Hearing,
    Busy,
    Paused,
    /// Asleep: the microphone is open for the wake command only.
    Sleeping,
}

/// What put the assistant to sleep or woke it (`HandsFreeNote.by`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransitionBy {
    Voice,
    Click,
}

/// `HandsFreeStatus.download` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDto {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

/// `HandsFreeStatus` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandsFreeStatus {
    pub state: HfState,
    pub mic_open: bool,
    /// The assistant sleeps (state `sleeping`, or `busy`/`paused` while
    /// asleep).
    pub asleep: bool,
    /// The interruption mode applied (`HandsFreeStatus.interruption`).
    pub interruption: Interruption,
    /// Off because the user paused it with a press on the voice animation
    /// (app or stage): nothing turns it back on by itself until the next
    /// press or start.
    pub user_paused: bool,
    pub error: Option<String>,
    pub download: Option<DownloadDto>,
}

/// `HandsFreeNote` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum NoteDto {
    Rejected {
        reason: Junk,
        text: String,
        voiced_secs: f32,
        at: u64,
    },
    Stopped {
        text: String,
        at: u64,
    },
    Interrupted {
        turn_id: String,
        at: u64,
    },
    Dropped {
        at: u64,
    },
    Slept {
        by: TransitionBy,
        at: u64,
    },
    Woke {
        by: TransitionBy,
        at: u64,
    },
    /// A voice that is not the owner's was ignored (the owner's voice
    /// gate): nothing was sent, nothing kept.
    NotOwner {
        at: u64,
    },
    /// An utterance while blocked: no turn.
    Blocked {
        error_kind: String,
        reminded: bool,
        at: u64,
    },
}

/// Settings the listener reads as they change.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Config {
    interruption: Interruption,
    trailing_silence_secs: f32,
    /// On loudspeakers, what other programs play is cancelled too
    /// (`handsFree.otherSounds`; the output's loopback, Windows only).
    other_sounds: bool,
}

impl Config {
    fn from_settings(s: &Settings) -> Self {
        Self {
            interruption: s.hands_free_interruption,
            trailing_silence_secs: s.hands_free_responsiveness.trailing_silence_secs(),
            other_sounds: s.hands_free_other_sounds,
        }
    }
}

/// One session, from `set_hands_free(true)` to off.
struct Run {
    id: u64,
    stop: Arc<AtomicBool>,
    cancel: CancellationToken,
    config: Arc<Mutex<Config>>,
    finish: FinishSlot,
}

/// Managed by Tauri next to `Assistant`.
pub struct HandsFree {
    status: Mutex<HandsFreeStatus>,
    run: Mutex<Option<Run>>,
    next: AtomicU64,
    /// One start at a time (a stop never waits for it).
    starting: tokio::sync::Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl HandsFree {
    pub fn new(settings: &Settings) -> Self {
        Self {
            status: Mutex::new(HandsFreeStatus {
                state: HfState::Off,
                mic_open: false,
                asleep: false,
                interruption: settings.hands_free_interruption,
                user_paused: false,
                error: None,
                download: None,
            }),
            run: Mutex::new(None),
            next: AtomicU64::new(1),
            starting: tokio::sync::Mutex::new(()),
        }
    }

    pub fn status(&self) -> HandsFreeStatus {
        lock(&self.status).clone()
    }

    fn current(&self, id: u64) -> bool {
        lock(&self.run).as_ref().is_some_and(|r| r.id == id)
    }

    fn update(&self, app: &AppHandle, change: impl FnOnce(&mut HandsFreeStatus)) {
        let asleep = app
            .try_state::<assistant::Assistant>()
            .is_some_and(|a| a.is_asleep());
        let s = {
            let mut st = lock(&self.status);
            let Some(next) = next_status(&st, asleep, change) else {
                return;
            };
            *st = next.clone();
            next
        };
        emit(app, EV_HANDS_FREE, s);
        crate::stage::refresh_presence(app);
    }

    /// Like `update`, only while session `id` is the current one.
    fn update_if(&self, app: &AppHandle, id: u64, change: impl FnOnce(&mut HandsFreeStatus)) {
        let run = lock(&self.run);
        if run.as_ref().is_some_and(|r| r.id == id) {
            // Held across the update so a stop cannot slip in between.
            self.update(app, change);
        }
    }

    /// Ends session `id` (if still current) with `error`; returns whether
    /// it was current.
    fn end(&self, app: &AppHandle, id: u64, error: Option<String>) -> bool {
        let run = {
            let mut r = lock(&self.run);
            if r.as_ref().is_none_or(|r| r.id != id) {
                return false;
            }
            r.take()
        };
        if let Some(run) = run {
            run.stop.store(true, Ordering::SeqCst);
            run.cancel.cancel();
        }
        // Closed (the user's pause, a failure): nothing to judge. Done here,
        // before any next session attaches, rather than by the listener
        // thread, which may end after the next one started.
        if let Some(state) = app.try_state::<AppState>() {
            lock(&state.device_fallback.health()).detached();
        }
        self.update(app, off(error));
        true
    }
}

/// The status after `change`, with what follows from it (asleep, the
/// microphone); `None` when nothing changed, so nothing is announced.
fn next_status(
    cur: &HandsFreeStatus,
    asleep: bool,
    change: impl FnOnce(&mut HandsFreeStatus),
) -> Option<HandsFreeStatus> {
    let mut next = cur.clone();
    change(&mut next);
    next.asleep = asleep && next.state != HfState::Off;
    if next.asleep && matches!(next.state, HfState::Waiting | HfState::Hearing) {
        next.state = HfState::Sleeping;
    } else if !next.asleep && next.state == HfState::Sleeping {
        next.state = HfState::Waiting;
    }
    next.mic_open = matches!(
        next.state,
        HfState::Waiting | HfState::Hearing | HfState::Busy | HfState::Sleeping
    );
    (next != *cur).then_some(next)
}

/// A session ended (with `error`, or stopped): off. Leaves `user_paused`
/// as it is: a user's pause is marked before (`pause_by_user`).
fn off(error: Option<String>) -> impl FnOnce(&mut HandsFreeStatus) {
    move |s| {
        s.state = HfState::Off;
        s.download = None;
        s.error = error;
    }
}

/// The user paused listening (a press on the voice animation).
fn mark_user_paused(s: &mut HandsFreeStatus) {
    s.user_paused = true;
}

pub fn note(app: &AppHandle, note: NoteDto) {
    emit(app, EV_HANDS_FREE_NOTE, note);
}

/// The assistant went to sleep or woke up: the status follows, and a note
/// says so.
pub fn slept_or_woke(app: &AppHandle, asleep: bool, by: TransitionBy) {
    if let Some(hf) = app.try_state::<HandsFree>() {
        hf.update(app, |_| {});
    }
    let at = crate::commands::now_ms();
    note(
        app,
        if asleep {
            NoteDto::Slept { by, at }
        } else {
            NoteDto::Woke { by, at }
        },
    );
}

/// The settings changed: the running listener follows them.
pub fn apply_settings(app: &AppHandle, s: &Settings) {
    let Some(hf) = app.try_state::<HandsFree>() else {
        return;
    };
    if let Some(r) = lock(&hf.run).as_ref() {
        *lock(&r.config) = Config::from_settings(s);
    }
    hf.update(app, |st| st.interruption = s.hands_free_interruption);
}

/// Turns hands-free on. See `setHandsFree` in api.ts.
pub async fn start(app: &AppHandle) -> Result<HandsFreeStatus> {
    start_listening(app, false).await
}

pub(crate) async fn start_listening(app: &AppHandle, automatic: bool) -> Result<HandsFreeStatus> {
    let hf = app.state::<HandsFree>();
    let _one = hf.starting.lock().await;
    if lock(&hf.run).is_some() {
        return Ok(hf.status());
    }
    let state = app.state::<AppState>();
    let settings = state.settings.lock().await.clone();
    let id = hf.next.fetch_add(1, Ordering::Relaxed);
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = CancellationToken::new();
    let config = Arc::new(Mutex::new(Config::from_settings(&settings)));
    let finish: FinishSlot = Arc::new(Mutex::new(None));
    {
        let mut run = lock(&hf.run);
        if automatic && hf.status().user_paused {
            return Ok(hf.status());
        }
        *run = Some(Run {
            id,
            stop: stop.clone(),
            cancel: cancel.clone(),
            config: config.clone(),
            finish: finish.clone(),
        });
        hf.update(app, |s| {
            s.state = HfState::Starting;
            if !automatic {
                s.user_paused = false;
            }
            s.error = None;
            s.download = None;
            s.interruption = settings.hands_free_interruption;
        });
    }
    match open(app, id, stop, cancel, config, finish).await {
        Ok(()) => {
            crate::stage::slot_freed(app);
            Ok(hf.status())
        }
        // Stopped meanwhile: not a failure.
        Err(_) if !hf.current(id) => Ok(hf.status()),
        Err(e) => {
            log::warn!("hands-free could not start: {e}");
            hf.end(app, id, Some(e.to_string()));
            Err(e)
        }
    }
}

/// The detector (downloaded the first time), then the microphone, then the
/// listener thread.
async fn open(
    app: &AppHandle,
    id: u64,
    stop: Arc<AtomicBool>,
    cancel: CancellationToken,
    config: Arc<Mutex<Config>>,
    finish: FinishSlot,
) -> Result<()> {
    let hf = app.state::<HandsFree>();
    let state = app.state::<AppState>();
    if !state.engine.vad_installed().await {
        log::info!("hands-free: downloading the speech detector");
        let progress_app = app.clone();
        let progress = move |p: DownloadProgress| {
            if let Some(hf) = progress_app.try_state::<HandsFree>() {
                hf.update_if(&progress_app, id, |s| {
                    s.download = Some(DownloadDto {
                        downloaded_bytes: p.downloaded_bytes,
                        total_bytes: p.total_bytes,
                    })
                });
            }
        };
        state.engine.install_vad(&progress, &cancel).await?;
    }
    let engine = state.engine.clone();
    let vad: SileroVad = blocking(move || engine.load_vad()).await??;
    if !hf.current(id) {
        return Err(Error::Cancelled);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let level_app = app.clone();
    on_device(&state, Direction::Input, move |audio, dev| {
        audio.start_listening(dev, level_emitter(&level_app), tx.clone())
    })
    .await?;
    if !hf.current(id) {
        // Turned off while the microphone opened: release it.
        let audio = state.audio.clone();
        let _ = blocking(move || audio.stop_listening()).await;
        return Err(Error::Cancelled);
    }
    let thread_app = app.clone();
    let tap = state.audio.render_tap();
    std::thread::Builder::new()
        .name("cs-hands-free".into())
        .spawn(move || {
            Listener::new(
                thread_app,
                id,
                stop,
                config,
                finish,
                SileroScorer::new(vad),
                tap,
            )
            .run(rx)
        })
        .map_err(|e| Error::Internal(format!("could not start the listener: {e}")))?;
    hf.update_if(app, id, |s| {
        s.download = None;
        if s.state == HfState::Starting {
            s.state = HfState::Waiting;
        }
    });
    crate::owner::listening_resumed(app);
    log::info!("hands-free: on");
    // The speaker and speech-to-text models, loaded now rather than by
    // the first utterance (which once waited 11 s for them).
    crate::owner::warm_models(app);
    Ok(())
}

/// Turns hands-free off: the microphone is released at once. A turn in
/// progress goes on.
pub async fn stop(app: &AppHandle) {
    let Some(hf) = app.try_state::<HandsFree>() else {
        return;
    };
    let id = lock(&hf.run).as_ref().map(|r| r.id);
    let Some(id) = id else { return };
    hf.end(app, id, None);
    crate::owner::listening_paused(app);
    let state = app.state::<AppState>();
    let audio = state.audio.clone();
    let _ = blocking(move || audio.stop_listening()).await;
    log::info!("hands-free: off");
}

/// The input device changed: a running session moves to it.
pub async fn restart_if_on(app: &AppHandle) {
    let on = app
        .try_state::<HandsFree>()
        .is_some_and(|hf| lock(&hf.run).is_some());
    if on {
        stop(app).await;
        if let Err(e) = start_listening(app, true).await {
            log::warn!("hands-free could not move to the new microphone: {e}");
        }
    }
}

/// At launch (`handsFree.atLaunch`, on by default), once a brain is ready
/// and the assistant was not declined in the setup wizard:
/// the assistant listens all the time, as the user asked. Without a ready
/// brain the microphone stays closed; the Conversation tab opens it when
/// the setup is done.
pub fn start_at_launch(app: &AppHandle, settings: &Settings) {
    if !settings.hands_free_at_launch {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let ctx = crate::settings_api::context(&app).await;
        if !ctx.stt_models.iter().any(|model| model.installed) {
            return;
        }
        let s = app.state::<AppState>().settings.lock().await.clone();
        if !crate::settings::assistant_active(&s, crate::settings_doc::brain_ready(&s, &ctx)) {
            log::info!(
                "hands-free at launch: no brain is ready or the assistant was declined, the microphone stays closed"
            );
            return;
        }
        if let Err(e) = start_listening(&app, true).await {
            log::warn!("hands-free at launch: {e}");
        }
    });
}

#[tauri::command]
pub async fn get_hands_free(hf: State<'_, HandsFree>) -> Result<HandsFreeStatus> {
    Ok(hf.status())
}

/// Off closes the microphone, which also wakes the assistant: asleep only
/// means something while it listens for its name.
#[tauri::command]
pub async fn set_hands_free(
    app: AppHandle,
    on: bool,
    automatic: Option<bool>,
) -> Result<HandsFreeStatus> {
    if on {
        start_listening(&app, automatic.unwrap_or(false)).await
    } else {
        stop(&app).await;
        assistant::set_asleep(&app, false);
        app.state::<HandsFree>().update(&app, |_| {});
        Ok(app.state::<HandsFree>().status())
    }
}

/// Off by the user's press on the voice animation: as `set_hands_free(false)`,
/// remembered as the user's pause (`user_paused`) so that nothing reopens
/// the microphone by itself.
pub async fn pause_by_user(app: &AppHandle) -> HandsFreeStatus {
    let hf = app.state::<HandsFree>();
    // Before stopping, not after: `stop` announces "off", and the app's
    // Conversation tab reopens listening on any "off" that is not the
    // user's pause. Marked afterwards, the pause was undone within the
    // same second (seen on 2026-11-21: "off" then "on").
    hf.update(app, mark_user_paused);
    stop(app).await;
    assistant::set_asleep(app, false);
    hf.update(app, mark_user_paused);
    hf.status()
}

/// A press while the user speaks (`press.rs`, `Finish`): the listener ends
/// the utterance in progress now, without waiting for the trailing
/// silence, and hands it over as a piece of the request. Returns whether
/// it did (false: nothing heard, too little voice to be speech, the
/// microphone deaf or suspended, or no listener). Listening goes on.
pub async fn finish_utterance(app: &AppHandle) -> bool {
    let Some(hf) = app.try_state::<HandsFree>() else {
        return false;
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let run = lock(&hf.run);
        let Some(r) = run.as_ref() else {
            return false;
        };
        *lock(&r.finish) = Some(tx);
    }
    matches!(tokio::time::timeout(FINISH_WAIT, rx).await, Ok(Ok(true)))
}

// ---------------------------------------------------------------- listener

/// The listener thread's state.
struct Listener {
    app: AppHandle,
    id: u64,
    stop: Arc<AtomicBool>,
    config: Arc<Mutex<Config>>,
    finish: FinishSlot,
    applied: Option<Config>,
    scorer: SileroScorer,
    detector: VoiceDetector,
    turns: TurnTaking,
    /// The microphone's rate, since the last `Started`.
    rate: Option<u32>,
    /// Device rate to 16 kHz, without echo cancellation.
    resampler: Option<StreamResampler>,
    /// On loudspeakers: the echo canceller, fed what the app plays.
    cleaner: Option<EchoCleaner>,
    tap: Arc<RenderTap>,
    blocks: Vec<RenderBlock>,
    /// What the output device plays, every program together (see
    /// `cs_audio::Loopback`): the reference while the app itself is silent.
    loopback: Option<cs_audio::Loopback>,
    /// A loopback that could not open is not tried again by this listener.
    loopback_refused: bool,
    /// A loopback that failed while running is opened again from then on
    /// (a device reset, the output switched), not given up for good.
    loopback_retry_at: Option<Instant>,
    other_blocks: Vec<RenderBlock>,
    reference: cs_audio::ReferenceChoice,
    /// The microphone's spectrum for the presence: at the device rate, or
    /// of the echo-free audio (16 kHz) on loudspeakers, so the assistant's
    /// own voice does not show as the user's.
    spectrum: Option<SpectrumStream>,
    spectrum_rate: u32,
    clock: Instant,
    /// An utterance was handed over and its turn has not taken the slot
    /// yet: as good as a running turn for the gate.
    pending: Arc<AtomicBool>,
    paused: bool,
    deaf: bool,
    /// Listening muted until then while a voice-message preview plays (plus its echo tail).
    preview_muted_until: Option<Instant>,
    /// Our sound has been silent since then (an answer held, then stopped
    /// or not yet resumed): after `echo_check::SETTLE` there is no echo of
    /// it to guard against.
    quiet: Option<Instant>,
    /// When the last chunk fed to the detector ends (capture clock): where
    /// a delivered utterance sits in time, for the clip guard.
    heard_until: Option<Instant>,
    /// What this listener did, logged once when it ends.
    stats: ListenStats,
    /// Whether the device delivers audio (`device_fallback` decides).
    health: Arc<Mutex<cs_audio::InputHealth>>,
    /// The device samples come from, since the last `Started`.
    device: Option<String>,
}

/// A listener's account, one log line when it ends (never audio or text):
/// how much it heard, what the detector scored and what the echo canceller
/// reported while our sound played.
#[derive(Default)]
struct ListenStats {
    chunks: u64,
    playing_chunks: u64,
    erle_db: Option<f64>,
    delay_ms: Option<i32>,
    sampled: Option<Instant>,
}

impl Listener {
    fn new(
        app: AppHandle,
        id: u64,
        stop: Arc<AtomicBool>,
        config: Arc<Mutex<Config>>,
        finish: FinishSlot,
        scorer: SileroScorer,
        tap: Arc<RenderTap>,
    ) -> Self {
        let c = *lock(&config);
        let health = app.state::<AppState>().device_fallback.health();
        let clock = Instant::now();
        Self {
            app,
            id,
            stop,
            config,
            finish,
            applied: None,
            scorer,
            detector: VoiceDetector::new(VadOptions {
                trailing_silence_secs: c.trailing_silence_secs,
                ..VadOptions::default()
            }),
            turns: TurnTaking::new(c.interruption),
            rate: None,
            resampler: None,
            cleaner: None,
            tap,
            blocks: Vec::new(),
            loopback: None,
            loopback_refused: false,
            loopback_retry_at: None,
            other_blocks: Vec::new(),
            reference: cs_audio::ReferenceChoice::default(),
            spectrum: None,
            spectrum_rate: 0,
            clock,
            pending: Arc::new(AtomicBool::new(false)),
            paused: false,
            deaf: false,
            preview_muted_until: None,
            quiet: None,
            heard_until: None,
            stats: ListenStats::default(),
            health,
            device: None,
        }
    }

    /// Follows the output's hold: quiet from the moment it is held until a
    /// playback sounds again (resumed, or the next one). Returns whether a
    /// chunk captured at `captured` is beyond the echo of our last sound.
    fn quiet_at(&mut self, captured: Instant, held: bool, playing: bool) -> bool {
        if held {
            self.quiet.get_or_insert_with(Instant::now);
        } else if playing {
            // Released (the same playback goes on) or a new one started. A
            // stopped one is released only once it no longer plays.
            self.quiet = None;
        }
        self.quiet
            .is_some_and(|since| captured >= since + cs_agent::echo_check::SETTLE)
    }

    fn set_state(&self, state: HfState) {
        if let Some(hf) = self.app.try_state::<HandsFree>() {
            hf.update_if(&self.app, self.id, |s| s.state = state);
        }
    }

    /// Forgets whatever was being heard (the audio is dropped).
    fn forget(&mut self) {
        self.detector.reset();
        self.scorer.reset();
    }

    fn run(mut self, rx: Receiver<ListenEvent>) {
        loop {
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            let asked = lock(&self.finish).take();
            if let Some(reply) = asked {
                let _ = reply.send(self.finish_now());
            }
            match rx.recv_timeout(POLL) {
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
                Ok(ListenEvent::Started {
                    sample_rate,
                    device_id,
                }) => {
                    lock(&self.health).attached(Instant::now(), &device_id);
                    self.device = Some(device_id);
                    match StreamResampler::new(sample_rate, VAD_SAMPLE_RATE) {
                        Ok(r) => self.resampler = Some(r),
                        Err(e) => {
                            self.fail(format!("the microphone's rate is unusable: {e}"));
                            break;
                        }
                    }
                    // The same microphone again (a listener's stream is on
                    // one device): its canceller keeps the echo path, so the
                    // next answer is not met by a cold one. Another rate: a
                    // new echo path.
                    let kept = self.rate == Some(sample_rate)
                        && self
                            .cleaner
                            .as_mut()
                            .is_some_and(|c| c.resume(sample_rate).is_ok());
                    if !kept {
                        self.cleaner = None;
                    }
                    self.rate = Some(sample_rate);
                    self.follow_config();
                    self.forget();
                    self.paused = false;
                    self.set_state(HfState::Waiting);
                }
                Ok(ListenEvent::Suspended) => {
                    // A recording has the microphone: pause, drop it all.
                    // Its device is not judged meanwhile.
                    lock(&self.health).detached();
                    self.forget();
                    if let Some(r) = self.resampler.as_mut() {
                        r.reset();
                    }
                    if let Some(c) = self.cleaner.as_mut() {
                        c.pause();
                    }
                    if let Some(s) = self.spectrum.as_mut() {
                        s.reset();
                    }
                    self.paused = true;
                    self.set_state(HfState::Paused);
                }
                Ok(ListenEvent::Ended(why)) => {
                    self.fail(why);
                    break;
                }
                Ok(ListenEvent::Failed(why)) => {
                    // The device failed under the listener: the session
                    // ends, and the device fallback opens it again on the
                    // system default.
                    self.fail(why);
                    crate::device_fallback::input_failed(&self.app, self.device.take());
                    break;
                }
                Ok(ListenEvent::Samples { samples, captured }) if !self.paused => {
                    lock(&self.health).chunk(Instant::now(), &samples);
                    self.hear(&samples, captured)
                }
                Ok(ListenEvent::Samples { .. }) => {}
            }
        }
        if self.cleaner.is_some() {
            self.tap.set_enabled(false);
        }
        self.loopback = None;
        let st = &self.stats;
        log::info!(
            "hands-free: listener {} ended after {:.1} s: {} chunks heard ({} while our sound played), speech detector {} frames scored (max {:.2}), canceller {}",
            self.id,
            self.clock.elapsed().as_secs_f64(),
            st.chunks,
            st.playing_chunks,
            self.scorer.frames,
            self.scorer.max,
            match (&self.cleaner, st.erle_db, st.delay_ms) {
                (None, ..) => "off".to_string(),
                (Some(_), erle, delay) => format!(
                    "on, last ERLE {} delay {} while playing",
                    erle.map_or("?".into(), |v| format!("{v:.1} dB")),
                    delay.map_or("?".into(), |v| format!("{v} ms")),
                ),
            },
        );
    }

    /// Applies the settings if they changed: the interruption mode (the
    /// echo canceller and the render tap come and go with it) and the
    /// trailing silence.
    fn follow_config(&mut self) {
        let c = *lock(&self.config);
        if self.applied != Some(c) {
            self.turns.set_mode(c.interruption);
            self.detector.set_trailing_silence(c.trailing_silence_secs);
            self.applied = Some(c);
        }
        let want = c.interruption.cancels_echo();
        if want && self.cleaner.is_none() {
            if let Some(rate) = self.rate {
                let mut cleaner = EchoCleaner::aec3(self.clock);
                match cleaner.start(rate) {
                    Ok(()) => {
                        // Enabling drops what an earlier session left.
                        self.tap.set_enabled(true);
                        self.cleaner = Some(cleaner);
                        self.spectrum = SpectrumStream::new(AEC_SAMPLE_RATE).ok();
                        self.spectrum_rate = AEC_SAMPLE_RATE;
                        log::info!("hands-free: echo cancellation on (microphone at {rate} Hz)");
                    }
                    Err(e) => log::warn!("hands-free: no echo cancellation: {e}"),
                }
            }
        } else if !want && self.cleaner.is_some() {
            self.cleaner = None;
            self.tap.set_enabled(false);
            self.loopback = None;
            // Unused meanwhile: what it held is stale.
            if let Some(r) = self.resampler.as_mut() {
                r.reset();
            }
            log::info!("hands-free: echo cancellation off");
        }
        self.follow_loopback(want && c.other_sounds && self.cleaner.is_some());
        if !want || self.cleaner.is_none() {
            let rate = self.rate.unwrap_or(VAD_SAMPLE_RATE);
            if self.spectrum.is_none() || self.spectrum_rate != rate {
                self.spectrum = SpectrumStream::new(rate).ok();
                self.spectrum_rate = rate;
            }
        }
    }

    /// Opens or closes the output's loopback. Opened on the output the app
    /// plays to (the same device, so the app's own sound is in it too: see
    /// `cs_audio::ReferenceChoice`). One that cannot open is not tried again
    /// by this listener; one that fails while running is closed and opened
    /// again after `LOOPBACK_RETRY`.
    fn follow_loopback(&mut self, want: bool) {
        if !want {
            if self.loopback.take().is_some() {
                log::info!("hands-free: other programs' sound no longer cancelled");
            }
            return;
        }
        if self.loopback.as_ref().is_some_and(|l| l.failed()) {
            log::warn!(
                "hands-free: the output's loopback failed; the app's own sound only, retried in {} s",
                LOOPBACK_RETRY.as_secs()
            );
            self.loopback = None;
            self.loopback_retry_at = Some(Instant::now() + LOOPBACK_RETRY);
        }
        if self.loopback.is_some()
            || self.loopback_refused
            || self.loopback_retry_at.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        self.loopback_retry_at = None;
        let state = self.app.state::<AppState>();
        // A plain thread: the settings' async lock may block here.
        let saved = state.settings.blocking_lock().output_device_id.clone();
        let id = state
            .device_fallback
            .effective(crate::commands::Direction::Output, saved);
        let opened = match cs_audio::Loopback::start(id.as_deref()) {
            Err(cs_audio::AudioError::DeviceNotFound(_)) if id.is_some() => {
                cs_audio::Loopback::start(None)
            }
            r => r,
        };
        match opened {
            Ok(l) => {
                l.tap().set_enabled(true);
                self.loopback = Some(l);
                log::info!("hands-free: other programs' sound cancelled too (output loopback)");
            }
            Err(e) => {
                self.loopback_refused = true;
                log::info!("hands-free: no output loopback ({e}); the app's own sound only");
            }
        }
    }

    fn fail(&self, why: String) {
        log::warn!("hands-free stopped: {why}");
        if let Some(hf) = self.app.try_state::<HandsFree>() {
            hf.end(&self.app, self.id, Some(why));
        }
    }

    /// The presence's microphone frames, sent while hands-free hears
    /// (`waiting` or `hearing`; not `busy`, `paused` or off). No turn
    /// exists yet, so frames carry no turn id. This thread is fed by
    /// cs-audio's listener queue, off the audio callback.
    fn show(&mut self, samples: &[f32]) {
        let Some(s) = self.spectrum.as_mut() else {
            return;
        };
        for f in s.push(samples) {
            crate::stage::mic_frame(&self.app, &f);
            emit(
                &self.app,
                presence::EV_MIC_SPECTRUM,
                presence::mic_frame(None, f),
            );
        }
    }

    /// 16 kHz audio for the detector: echo-free on loudspeakers.
    fn pcm_of(&mut self, samples: &[f32], captured: Instant) -> cs_audio::Result<Vec<f32>> {
        match self.cleaner.as_mut() {
            Some(c) => {
                // A listener of an earlier session may have just disabled
                // the tap on its way out.
                if !self.tap.is_enabled() {
                    self.tap.set_enabled(true);
                }
                self.blocks.clear();
                self.tap.drain(&mut self.blocks);
                if let Some(l) = self.loopback.as_ref() {
                    self.other_blocks.clear();
                    l.tap().drain(&mut self.other_blocks);
                    // One reference at a time: the app's own copy while it
                    // plays, everything the device plays otherwise.
                    if self
                        .reference
                        .loopback_now(!self.blocks.is_empty(), Instant::now())
                    {
                        std::mem::swap(&mut self.blocks, &mut self.other_blocks);
                    }
                }
                c.push_render(&self.blocks)?;
                c.capture(samples, captured)
            }
            None => match self.resampler.as_mut() {
                Some(r) => r.push(samples),
                None => Ok(Vec::new()),
            },
        }
    }

    /// An utterance ends: a piece of the request, or an ask's answer.
    fn deliver(&self, u: cs_audio::Utterance, how: &str) {
        log::info!(
            "hands-free: utterance of {:.1} s ({:.1} s voiced{}{how})",
            u.duration_secs(),
            u.voiced_secs,
            if u.truncated {
                ", cut at the limit"
            } else {
                ""
            }
        );
        let assistant = self.app.state::<assistant::Assistant>();
        let over = self.overlaps(&u);
        // The utterance that held the answer: its transcript decides.
        let suspect = crate::echo_hold::delivered(&self.app);
        self.pending.store(true, Ordering::SeqCst);
        // A piece of the request, announced now (a request being held must
        // see it at once); an ask's answer is not one.
        let piece = (!crate::stage::awaits_voice(&self.app))
            .then(|| assistant.requests.announce(tokio::time::Instant::now()));
        let (app, pending, stopped) = (self.app.clone(), self.pending.clone(), self.stop.clone());
        // Boxed: a hands-free turn is the largest future of the app; the
        // task holds a pointer to it (see `turn_futures_stay_small`).
        tauri::async_runtime::spawn(async move {
            Box::pin(assistant::hands_free_turn(
                &app, u, pending, piece, stopped, suspect, over,
            ))
            .await;
        });
    }

    /// The clip the user asked to hear that utterance `u` overlaps, if any,
    /// and how it sits against the app's playbacks (the assistant's speech
    /// included): its voiced span on the capture clock, the pre-roll and
    /// the trailing silence left out.
    fn overlaps(&self, u: &cs_audio::Utterance) -> crate::clips::Overlaps {
        let until = self.heard_until.unwrap_or_else(Instant::now);
        let Some(end) = until.checked_sub(Duration::from_secs_f32(u.end_wait_secs.max(0.0))) else {
            return crate::clips::Overlaps::default();
        };
        let voiced_span = u.speech_end_sample.saturating_sub(u.start_sample) as f32
            / VAD_SAMPLE_RATE as f32
            - VadOptions::default().pre_roll_secs;
        let start = end
            .checked_sub(Duration::from_secs_f32(voiced_span.max(0.0)))
            .unwrap_or(end);
        let clips = &self.app.state::<AppState>().clips;
        crate::clips::Overlaps {
            clip: clips.clip_over(start, end),
            playback: clips.playback_over(start, end),
        }
    }

    /// A press while the user speaks: the utterance in progress ends now
    /// (`VoiceDetector::flush`: no trailing silence, pre-roll kept) and is
    /// handed over like any other. Returns whether one was. Nothing while
    /// the ear is deaf or the microphone suspended (nothing is held then).
    fn finish_now(&mut self) -> bool {
        if self.paused || self.deaf {
            return false;
        }
        let handed = match self.detector.flush() {
            Some(VadEvent::Utterance(u)) => {
                self.deliver(u, ", ended by a press");
                true
            }
            Some(VadEvent::Discarded { voiced_secs }) => {
                log::info!("hands-free: press: {voiced_secs:.2} s of voice, too short; dropped");
                false
            }
            _ => false,
        };
        let assistant = self.app.state::<assistant::Assistant>();
        assistant.set_voice_heard(self.detector.hears_voice());
        self.set_state(HfState::Waiting);
        handed
    }

    fn hear(&mut self, samples: &[f32], captured: Instant) {
        self.follow_config();
        // Disable listening while a voice-message preview or a page of the
        // page view is playing (plus its echo tail) so the microphone cannot
        // pick up the played message.
        let preview_playing = self.app.state::<AppState>().clips.voice_message_sounding()
            || self
                .app
                .try_state::<crate::media_gate::MediaGate>()
                .is_some_and(|g| g.playing());
        if preview_playing {
            self.preview_muted_until = Some(captured + cs_agent::handsfree::ECHO_TAIL);
        }
        let preview_muted = preview_playing
            || self
                .preview_muted_until
                .is_some_and(|until| captured < until);
        if preview_muted {
            if self.cleaner.is_some() {
                self.blocks.clear();
                self.tap.drain(&mut self.blocks);
            }
            crate::echo_hold::on_audio(&self.app, None, false);
            self.app
                .state::<assistant::Assistant>()
                .set_voice_heard(false);
            if !self.deaf {
                self.deaf = true;
                self.forget();
                if let Some(s) = self.spectrum.as_mut() {
                    s.reset();
                }
            }
            self.set_state(HfState::Paused);
            return;
        }
        self.preview_muted_until = None;
        let pcm = match self.pcm_of(samples, captured) {
            Ok(p) => p,
            Err(e) => {
                log::warn!("hands-free: resampling failed: {e}");
                return;
            }
        };
        // Judged on the previous chunk: one 20 ms chunk late at a change,
        // which the eye does not see. Asleep, the stage rests: no frames.
        let asleep = self.app.state::<assistant::Assistant>().is_asleep();
        if !self.deaf && !asleep {
            if self.cleaner.is_some() {
                self.show(&pcm);
            } else {
                self.show(samples);
            }
        }
        if pcm.is_empty() {
            return;
        }
        self.heard_until = Some(
            captured
                + Duration::from_secs_f64(
                    samples.len() as f64 / f64::from(self.rate.unwrap_or(VAD_SAMPLE_RATE)),
                ),
        );
        // A `ui_ask` waiting on the stage takes a spoken answer: its turn
        // does not make the ear deaf (the sound it plays still does), and
        // speech answers it rather than interrupting it.
        let awaited = crate::stage::awaits_voice(&self.app);
        // A handle of its own: `quiet_at` below needs `self` mutably.
        let app = self.app.clone();
        let assistant = app.state::<assistant::Assistant>();
        // What speech would do to the turn: none, a silent one (continued:
        // the user goes on with the request), an audible one (interrupted,
        // or not heard at all in half-duplex).
        let turn = if awaited && assistant.is_running() {
            TurnState::Idle
        } else {
            assistant.turn_state(self.pending.load(Ordering::SeqCst))
        };
        let state = app.state::<AppState>();
        let playing_id = state.clips.sounding_id();
        // An answer held (its sound silent) leaves no echo once settled:
        // the voice over it must be heard normally, not dropped as exposed.
        let quiet = self.quiet_at(captured, state.audio.output_held(), playing_id.is_some());
        let playing = playing_id.is_some() && !quiet;
        self.stats.chunks += 1;
        if playing {
            self.stats.playing_chunks += 1;
            // Twice a second at most: the canceller's figures, for the log.
            if self
                .stats
                .sampled
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
            {
                self.stats.sampled = Some(Instant::now());
                if let Some(m) = self.cleaner.as_mut().map(EchoCleaner::metrics) {
                    self.stats.erle_db = m.erle_db.or(self.stats.erle_db);
                    self.stats.delay_ms = m.delay_ms.or(self.stats.delay_ms);
                }
            }
        }
        let duration = Duration::from_secs_f64(
            samples.len() as f64 / f64::from(self.rate.unwrap_or(VAD_SAMPLE_RATE)),
        );
        let exposed = !quiet
            && state.clips.playback_near_capture(
                captured,
                duration,
                cs_agent::handsfree::PLAYBACK_ECHO_TAIL,
            );
        // How loud our own sound is in the raw microphone (before the
        // canceller): loud playback leaves residual echo the gate must not
        // take for the owner (`owner_gate::LoudEcho`).
        if playing_id.is_some() {
            let peak = samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let rms =
                (samples.iter().map(|v| v * v).sum::<f32>() / samples.len().max(1) as f32).sqrt();
            crate::owner::capture_level(&app, playing, peak, rms);
        }
        let echo_usable = self
            .cleaner
            .as_ref()
            .is_some_and(EchoCleaner::render_active)
            && !mic_clipped(samples);
        let ear = self.turns.ear_for_capture(
            Moment {
                now: captured.saturating_duration_since(self.clock),
                turn_audible: turn == TurnState::Audible,
                playing,
            },
            exposed,
            echo_usable,
        );
        let c = ear.confirmation();
        self.detector
            .set_confirmation(c.start_threshold, c.confirm_threshold, c.min_speech_secs);
        if ear == Ear::Deaf {
            crate::echo_hold::on_audio(&self.app, None, false);
            assistant.set_voice_heard(false);
            if !self.deaf {
                self.deaf = true;
                self.forget();
                if let Some(s) = self.spectrum.as_mut() {
                    s.reset();
                }
            }
            self.set_state(HfState::Busy);
            return;
        }
        self.deaf = false;
        for ev in self.detector.feed(&pcm, &mut self.scorer) {
            match ev {
                VadEvent::SpeechStarted => {
                    let on = if awaited && turn == TurnState::Idle {
                        self.turns.on_awaited_speech()
                    } else {
                        self.turns.on_speech(turn)
                    };
                    // Every confirmed start counts: a request being held
                    // waits for this speech; a silent one sent is
                    // cancelled to be sent again with it.
                    // With the owner's voice gate on, a silent request is
                    // set aside only once the voice is known to be (or may
                    // be) the owner's (`owner::request_look`, the piece's
                    // verdict): someone else's leaves it running.
                    if crate::owner::gate_on(&self.app) {
                        assistant
                            .requests
                            .speech_started_gated(on == OnSpeech::Continue);
                    } else if assistant.requests.speech_started(on == OnSpeech::Continue) {
                        log::info!(
                            "hands-free: the user went on speaking; the request in progress is set aside"
                        );
                    }
                    let app = self.app.clone();
                    match on {
                        // With the owner's voice gate on, the answer is only
                        // held: it stops once the voice is the owner's.
                        OnSpeech::Interrupt if crate::owner::hold_for_owner(&app) => {}
                        // On loudspeakers, while our sound may be in the
                        // microphone: held, then stopped only if the voice
                        // is not the answer's own echo (`echo_hold`).
                        OnSpeech::Interrupt if ear == Ear::Guarded && self.cleaner.is_some() => {
                            let voiced = self.detector.in_progress().map_or(0.0, |p| p.1);
                            let metrics = self.cleaner.as_mut().map(EchoCleaner::metrics);
                            crate::echo_hold::begin(
                                &app,
                                voiced,
                                self.clock.elapsed().as_secs_f64(),
                                metrics,
                            );
                        }
                        OnSpeech::Interrupt => {
                            log::info!(
                                "hands-free: speech over a turn with none of our sound in the microphone; interrupted at once"
                            );
                            tauri::async_runtime::spawn(async move {
                                assistant::interrupt_for_hands_free(&app).await;
                            });
                        }
                        OnSpeech::Hush if playing => {
                            tauri::async_runtime::spawn(async move {
                                assistant::hush_for_answer(&app).await;
                            });
                        }
                        OnSpeech::Hush | OnSpeech::Listen | OnSpeech::Continue => {}
                    }
                }
                VadEvent::Discarded { voiced_secs } => {
                    log::debug!("hands-free: {voiced_secs:.2} s of voice, too short");
                }
                VadEvent::Utterance(u) => self.deliver(u, ""),
            }
        }
        crate::echo_hold::on_audio(
            &self.app,
            self.detector.in_progress().map(|p| p.1),
            self.detector.hears_voice(),
        );
        // Speech over a held answer: periodic early looks at who speaks,
        // without waiting for the end of the utterance.
        if let Some((audio, voiced)) = self.detector.in_progress() {
            if let Some(skip) = crate::owner::take_early_look(&self.app, voiced) {
                let total = audio.len();
                let min_keep = 8_000usize;
                let start = skip.min(total.saturating_sub(min_keep));
                crate::owner::early_look(
                    &self.app,
                    audio[start..].to_vec(),
                    voiced,
                    total,
                    start > 0,
                );
            }
            // A request on its way: whose voice goes on?
            crate::owner::request_look(&self.app, audio, voiced);
            // The answer held on loudspeakers: its own voice, by print?
            crate::echo_hold::print_look(&self.app, audio, voiced);
        }
        assistant.set_voice_heard(self.detector.hears_voice());
        self.set_state(if self.detector.in_speech() {
            HfState::Hearing
        } else {
            HfState::Waiting
        });
    }
}

/// Repeated full-scale samples in a capture chunk indicate clipping, where
/// the output reference cannot predict the distorted echo.
fn mic_clipped(samples: &[f32]) -> bool {
    let limit = samples.len().div_ceil(100).max(2);
    samples
        .iter()
        .filter(|v| v.abs() >= 0.99)
        .take(limit)
        .count()
        == limit
}

/// cs-audio's scorer over cs-engine's Silero (neither crate may depend on
/// the other).
pub struct SileroScorer {
    vad: SileroVad,
    failed: bool,
    /// Frames scored and the highest probability (the listener's log).
    frames: u64,
    max: f32,
}

impl SileroScorer {
    pub fn new(vad: SileroVad) -> Self {
        Self {
            vad,
            failed: false,
            frames: 0,
            max: 0.0,
        }
    }
}

impl SpeechScorer for SileroScorer {
    fn score(&mut self, frame: &[f32]) -> f32 {
        match self.vad.feed(frame) {
            // A whole frame in, one probability out.
            Ok(p) => {
                let p = p.last().copied().unwrap_or(0.0);
                self.frames += 1;
                self.max = self.max.max(p);
                p
            }
            Err(e) => {
                if !self.failed {
                    log::warn!("hands-free: the speech detector failed: {e}");
                    self.failed = true;
                }
                0.0
            }
        }
    }

    fn reset(&mut self) {
        self.vad.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_clipping_makes_the_echo_reference_unreliable() {
        let mut chunk = [0.1; 320];
        chunk[0] = 1.0;
        assert!(!mic_clipped(&chunk));
        chunk[10..14].fill(-1.0);
        assert!(mic_clipped(&chunk));
    }

    #[test]
    fn dto_shapes_match_api_ts() {
        let s = HandsFreeStatus {
            state: HfState::Busy,
            mic_open: true,
            asleep: false,
            interruption: Interruption::Speakers,
            user_paused: true,
            error: None,
            download: Some(DownloadDto {
                downloaded_bytes: 1,
                total_bytes: 2,
            }),
        };
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"state": "busy", "micOpen": true, "asleep": false, "interruption": "speakers",
                "userPaused": true, "error": null, "download": {"downloadedBytes": 1, "totalBytes": 2}})
        );
        let states: Vec<_> = [
            HfState::Off,
            HfState::Starting,
            HfState::Waiting,
            HfState::Hearing,
            HfState::Busy,
            HfState::Paused,
            HfState::Sleeping,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(
            states,
            [
                "off", "starting", "waiting", "hearing", "busy", "paused", "sleeping"
            ]
        );
        let n = |n: NoteDto| serde_json::to_value(n).unwrap();
        assert_eq!(
            n(NoteDto::Rejected {
                reason: Junk::Hallucination,
                text: "Merci.".into(),
                voiced_secs: 0.125,
                at: 7
            }),
            serde_json::json!({"kind": "rejected", "reason": "hallucination",
                "text": "Merci.", "voicedSecs": 0.125, "at": 7})
        );
        assert_eq!(
            n(NoteDto::Stopped {
                text: "Stop.".into(),
                at: 1
            }),
            serde_json::json!({"kind": "stopped", "text": "Stop.", "at": 1})
        );
        assert_eq!(
            n(NoteDto::Interrupted {
                turn_id: "t3".into(),
                at: 1
            }),
            serde_json::json!({"kind": "interrupted", "turnId": "t3", "at": 1})
        );
        assert_eq!(
            n(NoteDto::NotOwner { at: 9 }),
            serde_json::json!({"kind": "not-owner", "at": 9})
        );
        assert_eq!(
            n(NoteDto::Dropped { at: 2 }),
            serde_json::json!({"kind": "dropped", "at": 2})
        );
        assert_eq!(
            n(NoteDto::Slept {
                by: TransitionBy::Voice,
                at: 3
            }),
            serde_json::json!({"kind": "slept", "by": "voice", "at": 3})
        );
        assert_eq!(
            n(NoteDto::Woke {
                by: TransitionBy::Click,
                at: 4
            }),
            serde_json::json!({"kind": "woke", "by": "click", "at": 4})
        );
        assert_eq!(
            n(NoteDto::Blocked {
                error_kind: "quota-exceeded".into(),
                reminded: true,
                at: 5
            }),
            serde_json::json!({"kind": "blocked", "errorKind": "quota-exceeded", "reminded": true, "at": 5})
        );
        assert_eq!(EV_HANDS_FREE, "assistant://hands-free");
        assert_eq!(EV_HANDS_FREE_NOTE, "assistant://hands-free-note");
    }

    /// The pause the user asked for must not look like any other "off":
    /// the Conversation tab reopens listening on an "off" that is not the
    /// user's (the pause was undone within the same second, 2026-11-21).
    /// Every status announced during `pause_by_user`'s steps, in its order.
    #[test]
    fn a_user_pause_never_announces_an_unmarked_off() {
        let listening = HandsFreeStatus {
            state: HfState::Hearing,
            mic_open: true,
            asleep: false,
            interruption: Interruption::Speakers,
            user_paused: false,
            error: None,
            download: None,
        };
        type Step = Box<dyn FnOnce(&mut HandsFreeStatus)>;
        let run = |steps: Vec<Step>| {
            let mut cur = listening.clone();
            let mut announced = Vec::new();
            for step in steps {
                if let Some(next) = next_status(&cur, false, step) {
                    announced.push(next.clone());
                    cur = next;
                }
            }
            announced
        };
        // `pause_by_user`: marked, then `stop` (`end` → `off(None)`), then
        // marked again after waking.
        let steps: Vec<Step> = vec![
            Box::new(mark_user_paused),
            Box::new(off(None)),
            Box::new(mark_user_paused),
        ];
        let announced = run(steps);
        assert!(!announced.is_empty());
        for s in &announced {
            assert!(
                s.state != HfState::Off || s.user_paused,
                "an unmarked off was announced: {s:?}"
            );
        }
        let last = announced.last().unwrap();
        assert_eq!(
            (last.state, last.user_paused, last.mic_open),
            (HfState::Off, true, false)
        );
        // What the test guards against: marked after stopping, the "off"
        // went out unmarked first.
        let steps: Vec<Step> = vec![Box::new(off(None)), Box::new(mark_user_paused)];
        let wrong = run(steps);
        assert!(!wrong[0].user_paused && wrong[0].state == HfState::Off);
        // And an off that is not a pause leaves the mark as it was (a start
        // clears it).
        let mut paused = listening.clone();
        paused.user_paused = true;
        let s = next_status(&paused, false, off(Some("gone".into()))).unwrap();
        assert!(s.user_paused);
    }

    #[test]
    fn settings_become_the_listener_config() {
        let mut s = Settings::default();
        assert_eq!(
            Config::from_settings(&s),
            Config {
                interruption: Interruption::Speakers,
                trailing_silence_secs: 0.7,
                other_sounds: true,
            }
        );
        s.hands_free_interruption = Interruption::Headphones;
        s.hands_free_responsiveness = cs_agent::handsfree::Responsiveness::Quick;
        s.hands_free_other_sounds = false;
        assert_eq!(
            Config::from_settings(&s),
            Config {
                interruption: Interruption::Headphones,
                trailing_silence_secs: 0.5,
                other_sounds: false,
            }
        );
    }
    use cs_audio::{Clip, EnergyScorer};

    /// Offline segmentation of real French speech: the 16 kHz clips of
    /// `CS_VAD_CLIPS` (one utterance each), concatenated with 1.2 to 2.4 s
    /// of silence between them, over white noise, at their own level and
    /// scaled to -45 dBFS; Silero (`CS_VAD_MODEL`) and the energy scorer.
    /// Prints a table; asserts nothing beyond running.
    #[test]
    #[ignore]
    fn segments_real_speech_offline() {
        let dir = std::env::var("CS_VAD_CLIPS").expect("CS_VAD_CLIPS");
        let model = std::env::var("CS_VAD_MODEL").expect("CS_VAD_MODEL");
        let mut paths: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "wav"))
            .collect();
        paths.sort();
        let clips: Vec<Vec<f32>> = paths
            .iter()
            .map(|p| {
                let c = Clip::load_wav(p).unwrap();
                assert_eq!(c.sample_rate, VAD_SAMPLE_RATE, "{}", p.display());
                c.samples
            })
            .collect();
        let rms_db = |s: &[f32]| {
            10.0 * (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32 + 1e-12).log10()
        };
        let mut rng = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 11) as f32 / (1u64 << 53) as f32
        };
        let gaps: Vec<f32> = clips.iter().map(|_| 1.2 + 1.2 * next()).collect();
        for (label, level, noise_db) in [
            ("own level, noise -60", None, -60.0),
            ("own level, noise -45", None, -45.0),
            ("-45 dBFS, noise -65", Some(-45.0), -65.0),
            ("-45 dBFS, noise -58", Some(-45.0), -58.0),
        ] {
            let mut signal = vec![0.0f32; VAD_SAMPLE_RATE as usize];
            let mut spans = Vec::new();
            for (c, gap) in clips.iter().zip(&gaps) {
                let g = level.map_or(1.0, |l: f32| 10f32.powf((l - rms_db(c)) / 20.0));
                let a = signal.len();
                signal.extend(c.iter().map(|x| x * g));
                spans.push((a, signal.len()));
                signal.extend(std::iter::repeat_n(
                    0.0,
                    (gap * VAD_SAMPLE_RATE as f32) as usize,
                ));
            }
            let amp = 10f32.powf(noise_db / 20.0) * 3f32.sqrt();
            for x in signal.iter_mut() {
                *x += amp * (2.0 * next() - 1.0);
            }
            for scorer_name in ["silero", "energy"] {
                let mut scorer: Box<dyn SpeechScorer> = if scorer_name == "silero" {
                    Box::new(SileroScorer::new(
                        SileroVad::load(std::path::Path::new(&model)).unwrap(),
                    ))
                } else {
                    Box::new(EnergyScorer::new())
                };
                // `CS_VAD_TRAILING=1.1` tries another responsiveness.
                let trailing = std::env::var("CS_VAD_TRAILING")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(VadOptions::DEFAULT_TRAILING_SILENCE_SECS);
                let mut d = VoiceDetector::new(VadOptions {
                    trailing_silence_secs: trailing,
                    ..VadOptions::default()
                });
                let started = std::time::Instant::now();
                let found: Vec<(u64, u64)> = signal
                    .chunks(320)
                    .flat_map(|c| d.feed(c, scorer.as_mut()))
                    .filter_map(|e| match e {
                        VadEvent::Utterance(u) => {
                            Some((u.start_sample, u.start_sample + u.samples.len() as u64))
                        }
                        _ => None,
                    })
                    .collect();
                let secs = started.elapsed().as_secs_f64();
                let overlaps = |(a, b): (usize, usize), (s, e): (u64, u64)| {
                    (s as usize) < b && (e as usize) > a
                };
                let mut whole = 0;
                let mut split = 0;
                let mut missed = 0;
                let mut late_start = 0;
                let mut split_names = Vec::new();
                for (i, &span) in spans.iter().enumerate() {
                    let n = found.iter().filter(|&&u| overlaps(span, u)).count();
                    match n {
                        0 => missed += 1,
                        1 => whole += 1,
                        _ => {
                            split += 1;
                            split_names
                                .push(paths[i].file_stem().unwrap().to_string_lossy().into_owned());
                        }
                    }
                    // Its first utterance must start before the speech does:
                    // the first 10 ms within 20 dB of the clip's loudest.
                    let c = &clips[i];
                    let peak = c.chunks(160).map(rms_db).fold(f32::MIN, f32::max);
                    let onset = span.0
                        + c.chunks(160)
                            .position(|w| rms_db(w) > peak - 20.0)
                            .unwrap_or(0)
                            * 160;
                    if let Some(u) = found.iter().find(|&&u| overlaps(span, u))
                        && u.0 as usize > onset
                    {
                        late_start += 1;
                    }
                }
                let merged = found
                    .iter()
                    .filter(|&&u| spans.iter().filter(|&&s| overlaps(s, u)).count() > 1)
                    .count();
                let false_alarms = found
                    .iter()
                    .filter(|&&u| !spans.iter().any(|&s| overlaps(s, u)))
                    .count();
                println!(
                    "{label:22} {scorer_name:6}: expected {}, found {} | whole {whole}, split {split}, missed {missed}, merged {merged}, false {false_alarms}, onset cut {late_start} | {:.0} s of audio in {secs:.2} s {split_names:?}",
                    spans.len(),
                    found.len(),
                    signal.len() as f32 / VAD_SAMPLE_RATE as f32,
                );
            }
        }
        // Noise alone: hiss at -40 dBFS (a loud fan), 100 Hz hum, both for a
        // minute; and the same hiss switching on and off every 5 s.
        let n = 60 * VAD_SAMPLE_RATE as usize;
        let hiss: Vec<f32> = (0..n).map(|_| 0.017 * (2.0 * next() - 1.0)).collect();
        let hum: Vec<f32> = (0..n)
            .map(|i| 0.01 * (std::f32::consts::TAU * 100.0 * i as f32 / 16_000.0).sin())
            .collect();
        let bursts: Vec<f32> = hiss
            .iter()
            .enumerate()
            .map(|(i, x)| {
                if (i / (5 * 16_000)) % 2 == 0 {
                    *x
                } else {
                    x * 0.01
                }
            })
            .collect();
        for (label, signal) in [("hiss -40", &hiss), ("hum", &hum), ("hiss on/off", &bursts)] {
            for scorer_name in ["silero", "energy"] {
                let mut scorer: Box<dyn SpeechScorer> = if scorer_name == "silero" {
                    Box::new(SileroScorer::new(
                        SileroVad::load(std::path::Path::new(&model)).unwrap(),
                    ))
                } else {
                    Box::new(EnergyScorer::new())
                };
                let mut d = VoiceDetector::new(VadOptions::default());
                let n = signal
                    .chunks(320)
                    .flat_map(|c| d.feed(c, scorer.as_mut()))
                    .filter(|e| matches!(e, VadEvent::Utterance(_)))
                    .count();
                println!("{label:22} {scorer_name:6}: {n} utterance(s) in 60 s of noise");
            }
        }
    }
}
