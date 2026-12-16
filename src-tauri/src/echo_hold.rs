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

//! Speech over the assistant's answer on loudspeakers, while its sound may
//! be in the microphone: the answer is held (its sound fades out at once),
//! the voice is checked (cs-agent `echo_check`: does it go on once our
//! sound is silent, is its transcript the sentence being said), then the
//! answer is stopped (the user interrupted) or resumed (it was its own
//! echo). Wiring only; the rules and their tests are in cs-agent.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use cs_agent::PromptLanguage;
use cs_agent::echo_check::{EchoHold, Heard, Step, Why};
use cs_audio::EchoMetrics;
use tauri::{AppHandle, Manager};

use crate::assistant::Assistant;
use crate::state::AppState;

/// What the speaker says about the moment of the hold.
#[derive(Debug, Clone, Default)]
pub struct EchoContext {
    /// The text that may be in the microphone: the sentence playing up to
    /// where it was held, the one before if it ended a moment ago.
    pub spoken: Vec<String>,
    /// Seconds since the sentence playing reached the speaker.
    pub playing_for: Option<f64>,
    /// Silence between the previous sentence and this one, seconds (`None`:
    /// the first sentence heard since the app started).
    pub gap_before: Option<f64>,
}

#[derive(Debug, Clone, Copy)]
struct Began {
    at: Instant,
    playing_for: Option<f64>,
}

/// Held by `Assistant`.
pub struct EchoGuard {
    origin: Instant,
    hold: Mutex<EchoHold>,
    began: Mutex<Option<Began>>,
    /// A stop decided and not yet applied: nothing may start playing.
    stopping: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Default for EchoGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoGuard {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            hold: Mutex::new(EchoHold::default()),
            began: Mutex::new(None),
            stopping: AtomicBool::new(false),
        }
    }

    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    /// An answer is held or being stopped: no new sentence may start.
    pub fn holding(&self) -> bool {
        lock(&self.hold).active() || self.stopping.load(Ordering::SeqCst)
    }

    fn held_secs(&self) -> f64 {
        lock(&self.began).map_or(0.0, |b| b.at.elapsed().as_secs_f64())
    }
}

fn describe(why: Why) -> String {
    match why {
        Why::VoiceWentOn => "the voice went on once our sound was silent".into(),
        Why::OtherWords { matched, words } => {
            format!("its words are not the answer's ({matched} of {words} found in it)")
        }
        Why::StopWord => "a stop word".into(),
        Why::NoTranscript => "no transcript in time".into(),
        Why::TooLong => "held too long".into(),
        Why::OwnWords { matched, words } => {
            format!("its words are the answer's own ({matched} of {words})")
        }
        Why::NotSpeech => "no words in it".into(),
        Why::Lost => "the utterance was lost".into(),
        Why::OwnVoice => "the voice is the assistant's own, by its voice print".into(),
        Why::TooFewWords { words } => {
            format!("{words} word(s) not the answer's, too few with a weak canceller")
        }
    }
}

fn secs(v: Option<f64>) -> String {
    v.map_or("?".into(), |s| format!("{s:.2} s"))
}

/// Confirmed speech over the answer while our sound may be in the
/// microphone: hold the answer. False when a hold is already on (nothing
/// to do). `voiced`: the utterance's voiced seconds at confirmation;
/// `listening_for`: since the listener (and its canceller) started.
pub fn begin(
    app: &AppHandle,
    voiced: f32,
    listening_for: f64,
    metrics: Option<EchoMetrics>,
) -> bool {
    let assistant = app.state::<Assistant>();
    let at = Instant::now();
    let ctx = assistant.echo_context(at);
    let g = &assistant.echo;
    let words: usize = ctx
        .spoken
        .iter()
        .map(|t| t.split_whitespace().count())
        .sum();
    let erle = metrics.as_ref().and_then(|m| m.erle_db).map(|e| e as f32);
    if !lock(&g.hold).begin_with(g.now(), ctx.spoken, erle) {
        return false;
    }
    *lock(&g.began) = Some(Began {
        at,
        playing_for: ctx.playing_for,
    });
    app.state::<AppState>().audio.hold_output(true);
    let m = metrics.unwrap_or_default();
    // Never the text: only how much of it may have been heard.
    log::info!(
        "hands-free: speech over the answer, {} into its sentence ({} of silence before it), \
         {voiced:.2} s voiced, listener up {listening_for:.0} s, canceller ERLE {} delay {}; \
         held while checked against {words} word(s) said",
        secs(ctx.playing_for),
        secs(ctx.gap_before),
        m.erle_db.map_or("?".into(), |v| format!("{v:.1} dB")),
        m.delay_ms.map_or("?".into(), |v| format!("{v} ms")),
    );
    true
}

/// Every chunk the listener hears (also while deaf: `voice` false).
pub fn on_audio(app: &AppHandle, voiced: Option<f32>, voice: bool) {
    let assistant = app.state::<Assistant>();
    let g = &assistant.echo;
    let step = {
        let mut h = lock(&g.hold);
        if !h.active() {
            return;
        }
        h.on_audio(g.now(), voiced, voice)
    };
    apply(app, step);
}

/// The detector delivered an utterance: true when it is the one being
/// checked (its transcript decides; see [`heard`]).
pub fn delivered(app: &AppHandle) -> bool {
    let assistant = app.state::<Assistant>();
    let g = &assistant.echo;
    let now = g.now();
    lock(&g.hold).delivered(now)
}

/// The transcript of the utterance being checked. True when it was the
/// answer's own echo: the piece must be dropped (no request).
pub fn heard(app: &AppHandle, heard: Heard<'_>, lang: PromptLanguage) -> bool {
    let assistant = app.state::<Assistant>();
    let step = lock(&assistant.echo.hold).on_heard(heard, lang);
    let dismissed = matches!(step, Step::Release(Why::OwnWords { .. } | Why::NotSpeech));
    apply(app, step);
    dismissed
}

/// The voice under check is the assistant's own, by its print: the
/// answer goes on at once.
pub fn own_voice(app: &AppHandle) {
    let assistant = app.state::<Assistant>();
    let step = lock(&assistant.echo.hold).on_own_voice();
    apply(app, step);
}

/// Speech over a held answer: once a second of it is heard, compare it
/// with the assistant's voice print (once per hold), without waiting for
/// the utterance's end or its transcript.
pub fn print_look(app: &AppHandle, audio: &[f32], voiced: f32) {
    let assistant = app.state::<Assistant>();
    if !lock(&assistant.echo.hold).take_print_look(voiced) {
        return;
    }
    let (app, audio) = (app.clone(), audio.to_vec());
    tauri::async_runtime::spawn(async move {
        // Only reached with the voice filter off: the print alone, at the
        // length's bar (`owner_gate::own_voice_without_gate`).
        let ag = crate::owner::against(&app, None).await;
        if ag.print.is_none() {
            return;
        }
        let s = crate::owner::scores(&app, &ag, audio).await;
        if crate::owner::is_own_voice(&app, &s, voiced) {
            own_voice(&app);
        }
    });
}

/// The answer ended or was stopped some other way: nothing stays held.
pub fn clear(app: &AppHandle) {
    let assistant = app.state::<Assistant>();
    let g = &assistant.echo;
    let was = {
        let mut h = lock(&g.hold);
        let was = h.active();
        h.clear();
        was
    };
    lock(&g.began).take();
    if was {
        app.state::<AppState>().audio.hold_output(false);
    }
}

fn apply(app: &AppHandle, step: Step) {
    let assistant = app.state::<Assistant>();
    let g = &assistant.echo;
    match step {
        Step::Idle | Step::Wait => {}
        Step::Stop(why) => {
            let held = g.held_secs();
            let playing_for = lock(&g.began).take().and_then(|b| b.playing_for);
            log::info!(
                "hands-free: interruption accepted after {held:.2} s held ({} into the sentence): {}",
                secs(playing_for),
                describe(why)
            );
            g.stopping.store(true, Ordering::SeqCst);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::assistant::interrupt_for_hands_free(&app).await;
                app.state::<AppState>().audio.hold_output(false);
                app.state::<Assistant>()
                    .echo
                    .stopping
                    .store(false, Ordering::SeqCst);
            });
        }
        Step::Release(why) => {
            let held = g.held_secs();
            lock(&g.began).take();
            app.state::<AppState>().audio.hold_output(false);
            log::info!(
                "hands-free: speech over the answer dismissed as echo after {held:.2} s held: {}; the answer goes on",
                describe(why)
            );
            // The answer's own echo is nothing the user said: no "ignored"
            // line for it.
        }
    }
}
