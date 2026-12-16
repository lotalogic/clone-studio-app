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

//! "Why was that ignored?": every place where the listener hears something and
//! does not act on it reports here with a reason code, so none is silent. The
//! stage shows a short line in its own language for a few seconds (`ignored`
//! message: repeats of one reason collapse into one line with a count), the
//! window gets the same as an event (`assistant://ignored`) for when the stage
//! is not on screen, and the presence shows its "ignored" cue. Never what was
//! heard; never a detail for another voice; the score and the rule only in the
//! settings' detail mode (`stage.ignoredDetail`). Off with `stage.showIgnored`.
//! The app's own echo (its voice print, a voice clearly not the owner's over
//! its playback, the answer's own words) is not reported: it is nothing the
//! user said, and a line for each blip was noise (2026-11-26). A paused
//! microphone, a recording in progress and the half-duplex ear hear nothing at
//! all (no utterance exists to explain): the presence's own state says those.

use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

/// Why something heard was not acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// The voice filter: too short to be sure it is the owner.
    NotRecognised,
    /// The voice filter: another voice.
    OtherVoice,
    /// The echo of a clip being played.
    ClipEcho,
    /// No words understood (noise, a hesitation, the junk filter).
    NoWords,
    /// Asleep: only the name wakes it.
    Asleep,
    /// The brain is blocked (quota, sign-in…): explained aloud already.
    Blocked,
    /// A request came while the assistant was busy and was dropped.
    Busy,
    /// Words heard and admitted that no path took: not a step answer, a
    /// command, a request nor any of the reasons above (a defect, made
    /// visible rather than silent: [`Fate`]).
    NotHandled,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotRecognised => "not-recognised",
            Self::OtherVoice => "other-voice",
            Self::ClipEcho => "clip-echo",
            Self::NoWords => "no-words",
            Self::Asleep => "asleep",
            Self::Blocked => "blocked",
            Self::Busy => "busy",
            Self::NotHandled => "not-handled",
        }
    }

    /// The reasons whose line suggests saying the assistant's name.
    fn names_the_assistant(self) -> bool {
        matches!(self, Self::NotRecognised | Self::Asleep)
    }
}

/// What is shown: the reason, the name where the line uses it, and the
/// detail only in detail mode and never for another voice.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub reason: Reason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The notice for `reason` under the settings (`None`: off).
pub fn notice(
    reason: Reason,
    show: bool,
    detail_mode: bool,
    name: &str,
    detail: Option<&str>,
) -> Option<Notice> {
    show.then(|| Notice {
        reason,
        // No name yet (the user has not given one): the line says what
        // works without it instead.
        name: (reason.names_the_assistant() && !name.is_empty()).then(|| name.to_string()),
        detail: detail
            .filter(|_| detail_mode && reason != Reason::OtherVoice)
            .map(|d| d.chars().take(200).collect()),
    })
}

/// The event the window gets (`onIgnored` in api.ts).
pub const EV_IGNORED: &str = "assistant://ignored";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct IgnoredDto {
    #[serde(flatten)]
    notice: Notice,
    count: u32,
    /// The action the line offers (`voice-filter-off`), for a click only.
    #[serde(skip_serializing_if = "Option::is_none")]
    offer: Option<&'static str>,
}

/// Something heard was not acted on, for `reason`. `detail`: the score
/// and the rule (shown only in detail mode), never the words heard.
pub fn report(app: &AppHandle, reason: Reason, detail: Option<String>) {
    report_offering(app, reason, detail, false);
}

/// [`report`]; `offer`: the line also offers "Turn off the voice filter"
/// (after repeated drops for who spoke, `owner_gate::GateOffOffer`): on the
/// stage a trusted action pressed with a one-time nonce, in the window a
/// button (`turn_off_voice_filter`). A click only: nothing spoken, no
/// model, no tool reaches it.
pub fn report_offering(app: &AppHandle, reason: Reason, detail: Option<String>, offer: bool) {
    report_inner(app, reason, detail, offer);
}

fn report_inner(app: &AppHandle, reason: Reason, detail: Option<String>, offer: bool) {
    crate::dev_driver::note("ignored", reason.code());
    let offer = offer && matches!(reason, Reason::NotRecognised | Reason::OtherVoice);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (show, detail_mode, name) = {
            let state = app.state::<AppState>();
            let s = state.settings.lock().await;
            (
                s.stage_show_ignored,
                s.stage_ignored_detail,
                s.assistant_name.clone(),
            )
        };
        log::info!("ignored: {}", reason.code());
        crate::owner::cue_ignored(&app);
        let Some(n) = notice(reason, show, detail_mode, &name, detail.as_deref()) else {
            return;
        };
        let count = match app.try_state::<crate::stage::StageHost>() {
            Some(h) if offer => h.stage.show_ignored_offering(
                n.reason.code(),
                n.name.as_deref(),
                n.detail.as_deref(),
            ),
            Some(h) => {
                h.stage
                    .show_ignored(n.reason.code(), n.name.as_deref(), n.detail.as_deref())
            }
            None => 1,
        };
        crate::commands::emit(
            &app,
            EV_IGNORED,
            &IgnoredDto {
                notice: n,
                count,
                offer: offer.then_some("voice-filter-off"),
            },
        );
    });
}

/// What became of one utterance on the hands-free path. Every path that
/// ends it says so ([`Fate::settle`]: a step answer, a code-level command,
/// a request, a reason already shown, the user's pause…); one that ends
/// without saying (a path forgotten, a branch added later) is the
/// swallowed utterance the user would otherwise never know about: one log
/// line and the "not handled" cue ([`Reason::NotHandled`]), never its text.
pub struct Fate {
    settled: Option<&'static str>,
    unsettled: Option<Box<dyn FnOnce() + Send>>,
    /// Where the utterance is now, and whether it ended: read by the
    /// watchdog, which logs an utterance waiting without an outcome (a
    /// path held behind a lock or a wait), never its text.
    watch: Arc<Watch>,
}

#[derive(Default)]
struct Watch {
    at: std::sync::Mutex<&'static str>,
    done: AtomicBool,
}

/// After this long without an outcome, the watchdog logs where the
/// utterance waits, then again every [`WATCH_EVERY`] up to [`WATCH_FOR`].
const WATCH_FIRST: Duration = Duration::from_secs(4);
const WATCH_EVERY: Duration = Duration::from_secs(5);
const WATCH_FOR: Duration = Duration::from_secs(120);

impl Fate {
    /// For the app: an unsettled end is logged and reported.
    pub fn new(app: &AppHandle) -> Self {
        let app = app.clone();
        let fate = Self::with(move || {
            log::warn!(
                "hands-free: an utterance ended without an outcome (no step answer, command, request or reason): reported as not handled"
            );
            report(&app, Reason::NotHandled, None);
        });
        let watch = fate.watch.clone();
        tauri::async_runtime::spawn(async move {
            let started = std::time::Instant::now();
            tokio::time::sleep(WATCH_FIRST).await;
            while !watch.done.load(Ordering::SeqCst) && started.elapsed() < WATCH_FOR {
                let at = *watch.at.lock().unwrap_or_else(|e| e.into_inner());
                log::warn!(
                    "hands-free: an utterance has waited {:.0} s without an outcome, at: {at}",
                    started.elapsed().as_secs_f64()
                );
                tokio::time::sleep(WATCH_EVERY).await;
            }
        });
        fate
    }

    /// With what to do when it ends unsettled (tests).
    pub fn with(unsettled: impl FnOnce() + Send + 'static) -> Self {
        Self {
            settled: None,
            unsettled: Some(Box::new(unsettled)),
            watch: Arc::new(Watch {
                at: std::sync::Mutex::new("received"),
                done: AtomicBool::new(false),
            }),
        }
    }

    /// The utterance reaches `stage` of its path (for the watchdog's line).
    pub fn at(&self, stage: &'static str) {
        *self.watch.at.lock().unwrap_or_else(|e| e.into_inner()) = stage;
    }

    /// The utterance ended as `what` (for the debug log).
    pub fn settle(&mut self, what: &'static str) {
        if self.settled.is_none() {
            log::debug!("hands-free: an utterance ended: {what}");
            crate::dev_driver::note("utterance", what);
        }
        self.settled = Some(what);
        self.watch.done.store(true, Ordering::SeqCst);
    }
}

impl Drop for Fate {
    fn drop(&mut self) {
        self.watch.done.store(true, Ordering::SeqCst);
        if self.settled.is_none()
            && let Some(f) = self.unsettled.take()
        {
            crate::dev_driver::note("utterance", "not-handled");
            f();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_shows_nothing_and_another_voice_gets_no_detail() {
        assert_eq!(notice(Reason::OtherVoice, false, true, "Nova", None), None);
        let n = notice(Reason::OtherVoice, true, true, "Nova", Some("score 0.12")).unwrap();
        assert_eq!(n.detail, None);
        assert_eq!(n.name, None);
        let n = notice(
            Reason::NotRecognised,
            true,
            false,
            "Nova",
            Some("score 0.30"),
        )
        .unwrap();
        assert_eq!((n.name.as_deref(), n.detail), (Some("Nova"), None));
        let n = notice(
            Reason::NotRecognised,
            true,
            true,
            "Nova",
            Some("score 0.30"),
        )
        .unwrap();
        assert_eq!(n.detail.as_deref(), Some("score 0.30"));
        // Unnamed: no name in the line.
        let n = notice(Reason::NotRecognised, true, false, "", None).unwrap();
        assert_eq!(n.name, None);
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["reason"], "not-recognised");
        // Every code is distinct, and the message carries no text heard.
        let all = [
            Reason::NotRecognised,
            Reason::OtherVoice,
            Reason::ClipEcho,
            Reason::NoWords,
            Reason::Asleep,
            Reason::Blocked,
            Reason::Busy,
            Reason::NotHandled,
        ];
        let mut codes: Vec<_> = all.iter().map(|r| r.code()).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), all.len());
        for r in all {
            let v = serde_json::to_value(notice(r, true, false, "Nova", None)).unwrap();
            let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
            assert!(
                keys.iter().all(|k| k == "reason" || k == "name"),
                "{keys:?}"
            );
        }
    }

    /// An utterance whose path ended without an outcome is reported once;
    /// one settled anywhere is not.
    #[test]
    fn an_utterance_that_ends_without_an_outcome_is_reported() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let reported = Arc::new(AtomicUsize::new(0));
        let fate = |r: &Arc<AtomicUsize>| {
            let r = r.clone();
            Fate::with(move || {
                r.fetch_add(1, Ordering::SeqCst);
            })
        };
        // Settled: nothing reported.
        {
            let mut f = fate(&reported);
            f.settle("a request");
        }
        assert_eq!(reported.load(Ordering::SeqCst), 0);
        // A path that returns early without a word: reported, once.
        let path = |early: bool, r: &Arc<AtomicUsize>| {
            let mut f = fate(r);
            if early {
                return;
            }
            f.settle("a step answer");
        };
        path(false, &reported);
        assert_eq!(reported.load(Ordering::SeqCst), 0);
        path(true, &reported);
        assert_eq!(reported.load(Ordering::SeqCst), 1);
        assert_eq!(Reason::NotHandled.code(), "not-handled");
    }
}
