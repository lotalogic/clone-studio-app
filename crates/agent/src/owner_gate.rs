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

//! The "owner's voice only" gate over the hands-free conversation: what
//! the app does with an utterance once it knows how much it sounds like the
//! owner who enrolled. Pure logic over a clock the caller gives (tests use
//! fake time); the score comes from cs-engine's speaker model, computed
//! while the transcription runs ([`alongside`]), and the app wires it
//! (`src-tauri/src/owner.rs`).
//!
//! - [`OwnerGate`]: the verdict of one utterance (cs-engine
//!   `speaker::decide`, with the recent-verification window kept here), then
//!   whether it is admitted: the owner as today; someone else dropped like
//!   junk; unsure, only a code-level command said with the assistant's name.
//! - [`judge_over_playback`]: while the app plays (and its echo tail), any
//!   sound is presumed to be its own echo; only positive evidence of the
//!   owner's voice (the full bar of its length, higher when the playback is
//!   loud: [`LoudEcho`]) makes it the owner.
//! - [`InterruptHold`]: speech over the assistant's answer only cuts it when
//!   it is the owner's. The answer keeps playing while the first half
//!   second of the voice is scored (0.1 to 0.25 s); it is stopped for good
//!   on the owner's voice, paused (cs-audio `hold_output`) while a voice
//!   that may be the owner's finishes, and never touched for an echo.
//! - [`CloneCheck`]: the assistant speaking with a clone of the owner's own
//!   voice would pass the gate through the echo: then the gate turns itself
//!   off ([`GateState::Off`] with [`OffWhy::AssistantVoiceIsYours`]) until
//!   another voice is chosen.
//! - [`effective`]: the gate's state from the setting and the facts.

use crate::voice_commands::{NameMatcher, is_named_command};
use cs_engine::speaker::{Evidence, Policy, Strictness, Verdict, decide, is_owner_clone};
use cs_lang::mt;
use serde::Serialize;
use std::future::Future;
use std::time::Duration;

/// After our own sound stops, an utterance may still be its echo this long
/// (the room's tail, the output latency, the detector's end wait).
pub const ECHO_TAIL: Duration = Duration::from_millis(1500);
/// The assistant's print must beat the owner's profile by this much for an
/// utterance to be its own echo. Not measured (no residual-echo recording
/// was scored against a print yet): the trial's gap between a clone and
/// its source's other speakers (≥ 0.14 at 3 s) halved; see AGENTS.md.
pub const OWN_VOICE_MARGIN: f32 = 0.10;

/// One utterance scored against the owner's profile and the assistant's
/// voice print (each `None` when absent or not computed).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceScores {
    pub owner: Option<f32>,
    pub assistant: Option<f32>,
    /// Against the voice of the clip the utterance overlaps (a transport
    /// command matching it is the clip talking, `clip_guard`).
    pub clip: Option<f32>,
}

impl VoiceScores {
    /// The same scores without the owner's: all that the rules about the
    /// app's own sound may look at while the voice filter is off (who spoke
    /// then decides nothing, [`own_voice_without_gate`]).
    pub fn without_owner(self) -> Self {
        Self {
            owner: None,
            ..self
        }
    }
}

/// [`is_own_voice`] with the voice filter off: the owner's score is not a
/// condition (a low one would lower the print's bar to the recent tier and
/// drop the owner's own words as echo), so the print must reach the
/// trial's threshold of the length, as without a profile. Timing still
/// applies; the transcript check (`echo_check`) and the clip guard's timing
/// rule remain beside it.
pub fn own_voice_without_gate(
    s: &VoiceScores,
    speech_secs: f32,
    policy: &Policy,
    sound_recent: bool,
    clone_conflict: bool,
) -> bool {
    is_own_voice(
        &s.without_owner(),
        speech_secs,
        policy,
        sound_recent,
        clone_conflict,
    )
}

/// Two utterances dropped for who spoke (another voice, unsure) this close
/// together: the "ignored" line offers to turn the voice filter off...
pub const GATE_OFF_PAIR: Duration = Duration::from_secs(60);
/// ...at most this often.
pub const GATE_OFF_EVERY: Duration = Duration::from_secs(60);

/// When the "ignored" line offers "Turn off the voice filter": after two
/// identity drops within [`GATE_OFF_PAIR`], at most once per
/// [`GATE_OFF_EVERY`]; after an offer, two more drops are needed.
#[derive(Debug, Clone, Default)]
pub struct GateOffOffer {
    last_drop: Option<Duration>,
    last_offer: Option<Duration>,
}

impl GateOffOffer {
    /// An utterance dropped for who spoke at `now`; true: offer now.
    pub fn on_identity_drop(&mut self, now: Duration) -> bool {
        let pair = self
            .last_drop
            .is_some_and(|t| now.saturating_sub(t) <= GATE_OFF_PAIR);
        let quiet = self
            .last_offer
            .is_none_or(|t| now.saturating_sub(t) >= GATE_OFF_EVERY);
        if pair && quiet {
            self.last_offer = Some(now);
            self.last_drop = None;
            true
        } else {
            self.last_drop = Some(now);
            false
        }
    }
}

/// The assistant's own voice (its echo through the loudspeakers): the app's
/// sound played now or within [`ECHO_TAIL`], and its print scores at least
/// a bar and beats the owner's profile by [`OWN_VOICE_MARGIN`]. The bar:
/// with an owner's profile, the recent tier (0.25 for CAM++), since timing
/// already says it is probably echo and the margin over the owner keeps
/// the owner's own voice out (the residual echo is distorted: a true echo
/// scored 0.38 against the print on 2026-11-26, under the length's 0.43;
/// reasoned, not measured in a room); without one, the trial's threshold
/// for the utterance's length (another voice at 0.25 would pass 4 to 8 %
/// of the time). Never when the assistant speaks with a clone of the owner
/// (the two cannot be told apart: the transcript and timing checks remain).
pub fn is_own_voice(
    s: &VoiceScores,
    speech_secs: f32,
    policy: &Policy,
    sound_recent: bool,
    clone_conflict: bool,
) -> bool {
    let Some(a) = s.assistant.filter(|a| a.is_finite()) else {
        return false;
    };
    if clone_conflict || !sound_recent {
        return false;
    }
    match s.owner.filter(|o| o.is_finite()) {
        Some(o) => a >= policy.recent_threshold && a >= o + OWN_VOICE_MARGIN,
        None => a >= policy.threshold(speech_secs, Strictness::Balanced),
    }
}

/// Over loud playback, the owner's bar is raised by this much...
pub const LOUD_EXTRA: f32 = 0.05;
/// ...and an interruption needs at least this much voice (the shortest
/// band: under it a score is close to a coin toss in noise). Reasoned from
/// the trial's noise tables, not measured in a room.
pub const LOUD_MIN_VOICED: f32 = 0.8;
/// A capture chunk during playback this close to full scale: the
/// microphone clips, the echo is distorted beyond the linear canceller.
pub const LOUD_PEAK: f32 = 0.89;
/// A capture chunk during playback this loud (RMS, about -14 dBFS)
/// carries more echo than the canceller removes cleanly.
pub const LOUD_RMS: f32 = 0.2;

/// How loud the microphone hears the app's own playback: the raw capture
/// (before the canceller) while the app plays. Loud (clipping, or a level
/// over the user's speech) until [`ECHO_TAIL`] after the last loud chunk.
#[derive(Debug, Clone, Default)]
pub struct LoudEcho {
    loud_at: Option<Duration>,
    /// The highest peak and RMS heard during playback lately.
    peak: f32,
    rms: f32,
    since: Option<Duration>,
}

impl LoudEcho {
    /// One raw capture chunk. `playing`: the app's sound may be in it.
    pub fn on_capture(&mut self, now: Duration, playing: bool, peak: f32, rms: f32) {
        if !playing {
            return;
        }
        // The levels are kept for the last two seconds of playback heard.
        if self
            .since
            .is_none_or(|t| now.saturating_sub(t) > Duration::from_secs(2))
        {
            self.since = Some(now);
            self.peak = 0.0;
            self.rms = 0.0;
        }
        self.peak = self.peak.max(peak);
        self.rms = self.rms.max(rms);
        if peak >= LOUD_PEAK || rms >= LOUD_RMS {
            self.loud_at = Some(now);
        }
    }

    /// The playback is (or was a moment ago) loud in the microphone.
    pub fn loud(&self, now: Duration) -> bool {
        self.loud_at
            .is_some_and(|t| now.saturating_sub(t) <= ECHO_TAIL)
    }

    /// The levels heard during playback lately, in dBFS (peak, RMS).
    pub fn levels_dbfs(&self) -> (f32, f32) {
        let db = |x: f32| 20.0 * x.max(1e-6).log10();
        (db(self.peak), db(self.rms))
    }
}

/// What a sound heard over the app's own playback is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverPlayback {
    /// The owner's voice at the full bar of its length: an interruption.
    Owner,
    /// Not proven either way (a score between the recent tier and the bar,
    /// or no score): may be the owner; the answer pauses while it ends.
    OwnerLike,
    /// The app's own echo (by its print, or clearly not the owner's voice):
    /// ignored without a word, the answer goes on.
    Echo,
}

/// One sound over playback, judged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackJudgement {
    pub what: OverPlayback,
    /// The owner's bar applied (raised when loud).
    pub bar: f32,
    pub loud: bool,
    /// Echo only because the playback was loud: the normal bar would have
    /// made it the owner's (or owner-like).
    pub by_loudness: bool,
}

/// Timing first: during the app's playback and its tail, a sound is the
/// app's echo unless the owner's voice is proven. The owner: a score at the
/// full bar of its length (no recent-tier leniency, which an echo could
/// pass), raised by [`LOUD_EXTRA`] and needing [`LOUD_MIN_VOICED`] when the
/// playback is loud. The echo: the assistant's print says so
/// ([`is_own_voice`]), or the owner's score is under the recent tier (the
/// level under which the gate refuses even inside the window). Between:
/// owner-like. Without an owner score: owner-like (the caller falls back
/// to the transcript and timing checks).
pub fn judge_over_playback(
    s: &VoiceScores,
    speech_secs: f32,
    strictness: Strictness,
    policy: &Policy,
    loud: bool,
    clone_conflict: bool,
) -> PlaybackJudgement {
    let normal_bar = policy.threshold(speech_secs, strictness);
    let bar = normal_bar + if loud { LOUD_EXTRA } else { 0.0 };
    let recent_bar = policy.recent_threshold + strictness.steps() * policy.strictness_step;
    let judged = |what, by_loudness| PlaybackJudgement {
        what,
        bar,
        loud,
        by_loudness,
    };
    if is_own_voice(s, speech_secs, policy, true, clone_conflict) {
        return judged(OverPlayback::Echo, false);
    }
    let Some(o) = s.owner.filter(|o| o.is_finite()) else {
        return judged(OverPlayback::OwnerLike, false);
    };
    let enough = !loud || speech_secs >= LOUD_MIN_VOICED;
    if o >= bar && enough {
        judged(OverPlayback::Owner, false)
    } else if o >= recent_bar {
        judged(OverPlayback::OwnerLike, false)
    } else {
        judged(OverPlayback::Echo, false)
    }
    .with_loudness(o >= normal_bar)
}

impl PlaybackJudgement {
    fn with_loudness(mut self, normal_owner: bool) -> Self {
        self.by_loudness = self.loud && normal_owner && self.what != OverPlayback::Owner;
        self
    }
}

/// Who spoke, for the listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    /// The assistant's own echo: dropped, a held answer goes on.
    Assistant,
    /// The owner gate's verdict (the gate is on).
    Gate(Verdict),
    /// The gate is off and it is not the assistant: as before the gate.
    Anyone,
}

/// The listener's rule: the assistant's own voice first (works without an
/// owner profile and with the gate off), then the owner gate when it is on.
#[allow(clippy::too_many_arguments)]
pub fn who_spoke(
    gate: &mut OwnerGate,
    gate_on: bool,
    s: &VoiceScores,
    speech_secs: f32,
    strictness: Strictness,
    policy: &Policy,
    sound_recent: bool,
    clone_conflict: bool,
    now: Duration,
) -> Speaker {
    let own = if gate_on {
        is_own_voice
    } else {
        own_voice_without_gate
    };
    if own(s, speech_secs, policy, sound_recent, clone_conflict) {
        return Speaker::Assistant;
    }
    if gate_on {
        Speaker::Gate(gate.judge(s.owner, speech_secs, strictness, policy, now))
    } else {
        Speaker::Anyone
    }
}

/// Over the assistant's answer, the voice is looked at once this much of
/// it was heard, before the utterance ends (with the 0.3 s pre-roll, at
/// least 0.7 s of audio for the speaker model).
pub const EARLY_VERIFY_SECS: f32 = 0.4;
/// Additional voiced speech between periodic re-checks while speech over
/// the answer is still ongoing (recovering from an echo-mixed onset or
/// confirming the owner once the answer has paused).
pub const EARLY_RECHECK_STEP: f32 = 0.5;

/// Whose voice the first half second of new speech is, while a request is
/// on its way (`crate::continuation`): `Some(false)` clearly someone else
/// (under the recent tier, the bar under which the gate refuses even within
/// its window), `Some(true)` clearly the owner (at the model's short bar,
/// the gate's own "short and clearly high"), `None` in between or no score
/// (it may be the owner: it holds the request as before, up to the bound).
pub fn early_attribution(
    score: Option<f32>,
    strictness: Strictness,
    policy: &Policy,
) -> Option<bool> {
    let s = score.filter(|s| s.is_finite())?;
    let offset = strictness.steps() * policy.strictness_step;
    if s < policy.recent_threshold + offset {
        Some(false)
    } else if s >= policy.short_threshold + offset {
        Some(true)
    } else {
        None
    }
}
/// A paused answer is released after this long without a decision (matches
/// `echo_check::HOLD_MAX` so speaking a full sentence never unpauses mid-way).
pub const HOLD_MAX: Duration = Duration::from_secs(8);
/// Speech over the answer that never paused it is forgotten after this long
/// without its utterance's end (the detector dropped it).
pub const CANDIDATE_MAX: Duration = Duration::from_secs(10);
/// Once the transcription is done, the verification is waited for at most
/// this much longer. It runs alongside and takes about 0.1 s per second of
/// audio in a debug build (0.39 s for 3.5 s, measured 2026-11-26), longer
/// than a 0.1 to 0.2 s transcription: 150 ms lost every score of a
/// 3 s utterance. A request costs seconds anyway.
pub const VERIFY_BOUND: Duration = Duration::from_millis(1000);

/// Whether an utterance goes on to the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Accept,
    /// Dropped: someone else, or unsure and not a named command.
    Reject {
        unsure: bool,
    },
}

/// A pause of listening up to this long keeps the recent-verification
/// window (the time paused does not count); a longer one forgets it. The
/// window is about who sits in front of the machine, not about the
/// microphone: a short pause (a press, a phone call of a few minutes) does
/// not change who is there, a long one may. Reasoned, not measured.
pub const PAUSE_KEEPS_WINDOW: Duration = Duration::from_secs(5 * 60);

/// Which part of the rule decided (logged with each decision).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// No score (too short to embed, or the score came late): a recent
    /// verification decides.
    NoScore,
    /// The threshold of the utterance's length band.
    Band,
    /// Short (under the model's `recent_below_secs`), with the owner
    /// verified within the window: the lower recent tier.
    RecentTier,
    /// Under the shortest band and no verification within the window: the
    /// owner at the model's short bar (a clearly high score), unsure
    /// between the recent tier and it.
    ShortNeedsRecent,
    /// The answer a workflow step expects, matched in code: the recent
    /// tier without requiring recency (see [`OwnerGate::judge_explained`]).
    ExpectedAnswer,
    /// The voice could not be scored (the model busy, failed or loading)
    /// while none of the app's sound could be in the microphone: the gate
    /// is not applied to this utterance ([`OwnerGate::open_without_score`]).
    GateNotApplied,
    /// Over the app's own playback: the full bar of the length, raised when
    /// loud ([`judge_over_playback`]).
    OverPlayback,
}

/// One decision and why: what [`OwnerGate::judge_explained`] returns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judgement {
    pub verdict: Verdict,
    pub rule: Rule,
    pub score: Option<f32>,
    pub speech_secs: f32,
    /// The bar the score was compared with under that rule.
    pub bar: f32,
    /// [`Rule::ShortNeedsRecent`]: the bar that passes without the window.
    pub short_bar: f32,
    /// Seconds of listening since the owner was last verified.
    pub since_verified: Option<f32>,
    pub window_secs: f32,
    /// The utterance is an answer the step expects.
    pub expected: bool,
}

impl Judgement {
    /// The owner, proven at a full bar of the utterance's length: the band's
    /// threshold, the short bar without the window ("short and clearly
    /// high"), or over playback the full bar of its length. Never the recent
    /// window's lower tier, an expected answer's leniency, an utterance the
    /// gate was not applied to, nor an unsure verdict let through by the
    /// assistant's name: those admit words, they do not prove who spoke.
    /// What lets a spoken order loosen the gate itself
    /// ([`filter_off`]).
    pub fn proves_owner(&self) -> bool {
        let Some(s) = self.score.filter(|s| s.is_finite()) else {
            return false;
        };
        self.verdict == Verdict::Owner
            && match self.rule {
                Rule::Band | Rule::OverPlayback => s >= self.bar,
                Rule::ShortNeedsRecent => s >= self.short_bar,
                Rule::NoScore | Rule::RecentTier | Rule::ExpectedAnswer | Rule::GateNotApplied => {
                    false
                }
            }
    }
}

/// What a spoken "turn the voice filter off" does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOff {
    /// The gate does not run: nothing to turn off, it says so.
    Already,
    /// The gate runs and this utterance proved the owner: applied.
    Direct,
    /// The gate runs but the voice was only admitted, not proven: the
    /// trusted "turn off the voice filter" offer (a click) instead.
    Card,
}

impl FilterOff {
    pub fn code(self) -> &'static str {
        match self {
            Self::Already => "already",
            Self::Direct => "direct",
            Self::Card => "card",
        }
    }
}

/// A spoken order to turn the filter off, the gate being in `state`, from
/// an utterance whose every piece proved the owner (`proven`). While the
/// gate runs, only its owner's words reach here at all; but its lenient
/// rules (the window's tier, an expected answer, a missing score, the
/// assistant's name) let short or doubtful speech through, which must not
/// be enough to remove the filter that guards against other voices.
pub fn filter_off(state: GateState, proven: bool) -> FilterOff {
    if !state.on() {
        FilterOff::Already
    } else if proven {
        FilterOff::Direct
    } else {
        FilterOff::Card
    }
}

/// What a spoken "turn the voice filter on" ended in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOn {
    /// It ran already.
    Already,
    /// It runs now, on the print already recorded.
    On,
    /// A print is kept, the speaker model is not installed.
    AwaitingModel,
    /// No print: the enrolment is offered.
    NoPrint,
    /// The print was made with another model and its phrases are gone: the
    /// enrolment is offered.
    Reenrol,
    /// The assistant speaks with a clone of the owner's voice.
    AssistantVoiceIsYours,
    /// The owner is recording their print right now.
    Enrolling,
    /// The setting did not change (refused).
    Failed,
}

impl FilterOn {
    pub fn code(self) -> &'static str {
        match self {
            Self::Already => "already",
            Self::On => "on",
            Self::AwaitingModel => "awaiting-model",
            Self::NoPrint => "no-print",
            Self::Reenrol => "reenrol",
            Self::AssistantVoiceIsYours => "assistant-voice-is-yours",
            Self::Enrolling => "enrolling",
            Self::Failed => "failed",
        }
    }

    /// Whether the enrolment is offered: only when no usable print exists.
    pub fn offers_enrolment(self) -> bool {
        matches!(self, Self::NoPrint | Self::Reenrol)
    }
}

/// The effective state once the setting was turned on, as an outcome. The
/// enrolment is offered only when no print can be used: a print waiting
/// for the model, or the assistant's voice being the owner's, never starts
/// one.
pub fn filter_on_after(state: GateState) -> FilterOn {
    match state {
        GateState::On => FilterOn::On,
        GateState::Off(OffWhy::Disabled) => FilterOn::Failed,
        GateState::Off(OffWhy::NoProfile) => FilterOn::NoPrint,
        GateState::Off(OffWhy::NoModel) => FilterOn::AwaitingModel,
        GateState::Off(OffWhy::NeedsReenrolment) => FilterOn::Reenrol,
        GateState::Off(OffWhy::AssistantVoiceIsYours) => FilterOn::AssistantVoiceIsYours,
        GateState::Off(OffWhy::Enrolling) => FilterOn::Enrolling,
    }
}

impl std::fmt::Display for Judgement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let score = self
            .score
            .map_or("no score".to_string(), |s| format!("score {s:.2}"));
        let window = format!("{:.0}", self.window_secs);
        let recent = match self.since_verified {
            Some(s) if s < self.window_secs => mt!(
                owner_gate::recent::INSIDE,
                s = format!("{s:.0}"),
                window = window
            ),
            Some(s) => mt!(
                owner_gate::recent::OUTSIDE,
                s = format!("{s:.0}"),
                window = window
            ),
            None => mt!(owner_gate::recent::NEVER, window = window),
        };
        let bar = format!("{:.2}", self.bar);
        let rule = match self.rule {
            Rule::NoScore => mt!(owner_gate::rule::NO_SCORE),
            Rule::Band => mt!(owner_gate::rule::BAND, bar = bar),
            Rule::RecentTier => mt!(owner_gate::rule::RECENT_TIER, bar = bar),
            Rule::ShortNeedsRecent => mt!(
                owner_gate::rule::SHORT_NEEDS_RECENT,
                short_bar = format!("{:.2}", self.short_bar),
                bar = bar
            ),
            Rule::ExpectedAnswer => mt!(owner_gate::rule::EXPECTED_ANSWER, bar = bar),
            Rule::GateNotApplied => mt!(owner_gate::rule::GATE_NOT_APPLIED),
            Rule::OverPlayback => mt!(owner_gate::rule::OVER_PLAYBACK, bar = bar),
        };
        write!(
            f,
            "{:?} ({score}, {:.1} s voiced; rule: {rule}; {recent}{})",
            self.verdict,
            self.speech_secs,
            if self.expected && self.rule != Rule::ExpectedAnswer {
                mt!(owner_gate::EXPECTED)
            } else {
                String::new()
            }
        )
    }
}

/// The recent-verification window and the admission rule.
#[derive(Debug, Clone, Default)]
pub struct OwnerGate {
    last_owner: Option<Duration>,
    /// Listening paused since then (the window does not run meanwhile).
    paused_at: Option<Duration>,
}

impl OwnerGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// The owner was verified within the model's recent window (30 s for
    /// CAM++: short and borderline utterances then pass, a follow-up "oui",
    /// "le deuxième", a workflow's closed answer).
    pub fn recent(&self, now: Duration, policy: &Policy) -> bool {
        self.last_owner
            .is_some_and(|t| now.saturating_sub(t) < policy.recent_window())
    }

    /// Listening stopped (a press, the microphone closed): the window
    /// stops running.
    pub fn pause(&mut self, now: Duration) {
        if self.paused_at.is_none() {
            self.paused_at = Some(now);
        }
    }

    /// Listening again: a pause up to [`PAUSE_KEEPS_WINDOW`] is taken out
    /// of the window (the verification moves forward by it); a longer one
    /// forgets the verification.
    pub fn resume(&mut self, now: Duration) {
        let Some(at) = self.paused_at.take() else {
            return;
        };
        let paused = now.saturating_sub(at);
        if paused > PAUSE_KEEPS_WINDOW {
            self.last_owner = None;
        } else if let Some(t) = self.last_owner.as_mut() {
            *t += paused;
        }
    }

    /// The verdict of one utterance; the owner's is remembered at `now`.
    pub fn judge(
        &mut self,
        score: Option<f32>,
        speech_secs: f32,
        strictness: Strictness,
        policy: &Policy,
        now: Duration,
    ) -> Verdict {
        self.judge_explained(score, speech_secs, strictness, policy, now, false)
            .verdict
    }

    /// [`Self::judge`], with the rule that decided. `expected`: the
    /// utterance's text is an answer the step on screen expects, matched in
    /// code ("écouter", "oui", "la deuxième"…), right after the app asked:
    /// then the recent tier applies without requiring recency (under the
    /// model's `recent_below_secs`, 1.5 s for CAM++: the owner at 0.25, the
    /// trial's FA 3.8 % at 0.5 s and 7.8 % at 1 s, on two or three words
    /// only; FR 11 % instead of 29 to 52 % at 0.5 s). Someone clearly else
    /// (under that bar) is still refused, longer utterances keep their
    /// band, and such an acceptance is not remembered as a verification:
    /// it opens no window for free requests. The caller passes
    /// `expected` false for a scoreless utterance while the app's sound
    /// may be in the microphone.
    pub fn judge_explained(
        &mut self,
        score: Option<f32>,
        speech_secs: f32,
        strictness: Strictness,
        policy: &Policy,
        now: Duration,
        expected: bool,
    ) -> Judgement {
        let recent = self.recent(now, policy);
        let ev = |recent| Evidence {
            score,
            speech_secs,
            recent,
        };
        let normal = decide(&ev(recent), strictness, policy);
        let recent_bar = policy.recent_threshold + strictness.steps() * policy.strictness_step;
        let band = policy.threshold(speech_secs, strictness);
        let short = speech_secs < policy.recent_below_secs;
        let (rule, bar) = match score.filter(|s| s.is_finite()) {
            None => (Rule::NoScore, f32::NAN),
            Some(_) if !policy.in_bands(speech_secs) && !recent => {
                (Rule::ShortNeedsRecent, recent_bar)
            }
            Some(_) if !policy.in_bands(speech_secs) => (Rule::RecentTier, recent_bar),
            Some(s) if recent && short && s < band => (Rule::RecentTier, recent_bar),
            Some(_) => (Rule::Band, band),
        };
        let mut j = Judgement {
            verdict: normal,
            rule,
            score,
            speech_secs,
            bar,
            short_bar: policy.short_threshold + strictness.steps() * policy.strictness_step,
            since_verified: self.last_owner.map(|t| now.saturating_sub(t).as_secs_f32()),
            window_secs: policy.recent_window_secs,
            expected,
        };
        if normal == Verdict::Owner {
            self.last_owner = Some(now);
        } else if expected && short && decide(&ev(true), strictness, policy) == Verdict::Owner {
            j.verdict = Verdict::Owner;
            j.rule = Rule::ExpectedAnswer;
            j.bar = recent_bar;
        }
        j
    }

    /// No score came for an utterance that could have had one (the
    /// verifier busy, failed or still loading) and none of the app's sound
    /// may be in the microphone: a missing score must never cost the owner
    /// a clear sentence, so the gate is not applied (accepted). Not a
    /// verification: the window is left as it was.
    pub fn open_without_score(
        &self,
        speech_secs: f32,
        policy: &Policy,
        now: Duration,
    ) -> Judgement {
        Judgement {
            verdict: Verdict::Owner,
            rule: Rule::GateNotApplied,
            score: None,
            speech_secs,
            bar: f32::NAN,
            short_bar: policy.short_threshold,
            since_verified: self.last_owner.map(|t| now.saturating_sub(t).as_secs_f32()),
            window_secs: policy.recent_window_secs,
            expected: false,
        }
    }

    /// The final verdict of an utterance over the app's playback, judged
    /// by [`judge_over_playback`]: the owner (remembered as a verification),
    /// or unsure (owner-like: shown as not recognised). The echo is the
    /// caller's to drop quietly.
    pub fn over_playback(
        &mut self,
        j: &PlaybackJudgement,
        score: Option<f32>,
        speech_secs: f32,
        policy: &Policy,
        now: Duration,
    ) -> Judgement {
        let verdict = match j.what {
            OverPlayback::Owner => Verdict::Owner,
            OverPlayback::OwnerLike => Verdict::Unsure,
            OverPlayback::Echo => Verdict::NotOwner,
        };
        let out = Judgement {
            verdict,
            rule: Rule::OverPlayback,
            score,
            speech_secs,
            bar: j.bar,
            short_bar: policy.short_threshold,
            since_verified: self.last_owner.map(|t| now.saturating_sub(t).as_secs_f32()),
            window_secs: policy.recent_window_secs,
            expected: false,
        };
        if verdict == Verdict::Owner {
            self.last_owner = Some(now);
        }
        out
    }

    /// Whether `verdict`, for an utterance transcribed as `text`, goes on.
    /// Unsure passes for a code-level command said with the assistant's
    /// name, and for any request that starts with the name when it has a
    /// score: an unsure score is at least the recent tier (0.25 with
    /// CAM++), above another voice's level; the trial's FA there is 2.8 to
    /// 3.8 % at 0.5 s and 7 to 7.8 % at 1 s, the price of the name as the
    /// wake word.
    pub fn admit(verdict: Verdict, text: &str, name: &NameMatcher) -> Admission {
        Self::admit_scored(verdict, None, text, name)
    }

    /// [`OwnerGate::admit`], knowing whether the utterance had a score.
    pub fn admit_scored(
        verdict: Verdict,
        score: Option<f32>,
        text: &str,
        name: &NameMatcher,
    ) -> Admission {
        match verdict {
            Verdict::Owner => Admission::Accept,
            Verdict::NotOwner => Admission::Reject { unsure: false },
            Verdict::Unsure if is_named_command(text, name) => Admission::Accept,
            Verdict::Unsure
                if score.is_some_and(f32::is_finite)
                    && crate::voice_commands::starts_with_name(text, name) =>
            {
                Admission::Accept
            }
            Verdict::Unsure => Admission::Reject { unsure: true },
        }
    }

    /// Like [`Self::admit_scored`], for an utterance heard over the app's own
    /// playback: a stop or barge-in word (`"stop"`, `"arrête"`, `"attends"`…)
    /// in the `OwnerLike` band (`>= recent_threshold` and not the assistant's
    /// print) stops speech without opening the window for free requests.
    pub fn admit_over_playback(
        verdict: Verdict,
        score: Option<f32>,
        text: &str,
        name: &NameMatcher,
        lang: crate::PromptLanguage,
        over: Option<PlaybackJudgement>,
    ) -> Admission {
        if over.is_some_and(|pj| pj.what == OverPlayback::OwnerLike)
            && (crate::handsfree::is_stop_command(text, lang)
                || crate::handsfree::is_barge_in(text, lang))
        {
            return Admission::Accept;
        }
        Self::admit_scored(verdict, score, text, name)
    }

    /// Forgets the window (the profile changed, the gate turned off).
    pub fn forget(&mut self) {
        self.last_owner = None;
    }
}

/// Two unsure drops this close together are the owner speaking too
/// briefly: the hint is said.
pub const UNSURE_HINT_PAIR: Duration = Duration::from_secs(20);
/// The hint is said at most this often.
pub const UNSURE_HINT_EVERY: Duration = Duration::from_secs(60);

/// When to say "I'm not sure it's you: say a slightly longer sentence":
/// after two utterances in a row dropped as unsure (not as another voice)
/// within [`UNSURE_HINT_PAIR`], at most once per [`UNSURE_HINT_EVERY`].
#[derive(Debug, Clone, Default)]
pub struct UnsureHint {
    last_unsure: Option<Duration>,
    last_said: Option<Duration>,
}

impl UnsureHint {
    /// One utterance's admission at `now`; true: say the hint now.
    pub fn on_admission(&mut self, a: Admission, now: Duration) -> bool {
        match a {
            Admission::Reject { unsure: true } => {
                let pair = self
                    .last_unsure
                    .is_some_and(|t| now.saturating_sub(t) <= UNSURE_HINT_PAIR);
                let quiet = self
                    .last_said
                    .is_none_or(|t| now.saturating_sub(t) >= UNSURE_HINT_EVERY);
                if pair && quiet {
                    self.last_said = Some(now);
                    self.last_unsure = None;
                    true
                } else {
                    self.last_unsure = Some(now);
                    false
                }
            }
            // Another voice says nothing about the owner; an accepted one
            // ends the run.
            Admission::Reject { unsure: false } => false,
            Admission::Accept => {
                self.last_unsure = None;
                false
            }
        }
    }
}

/// What to do with the answer under speech.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldOutcome {
    /// The owner spoke: the answer stops for good (the interruption).
    Stop,
    /// The voice may be the owner's: pause the answer while it ends.
    Pause,
    /// Not the owner: the answer goes on (resumed if it was paused).
    Release,
    /// Not decided yet.
    Wait,
    /// Nothing is under check.
    Idle,
}

/// The early look at the voice over the answer ([`judge_over_playback`]).
pub type Look = OverPlayback;

/// Speech over the assistant's answer while it is checked. The answer is
/// not paused when the speech starts: it keeps playing while the first
/// [`EARLY_VERIFY_SECS`] of voice are scored (about 0.1 to 0.25 s), so the
/// app's own echo, which the canceller lets through as short blips, never
/// makes it stutter. The owner's voice stops it; a voice that may be the
/// owner's pauses it until its utterance ends; an echo leaves it alone.
/// The price: a real interruption silences the answer about 0.3 to 0.4 s
/// later than pausing at once did (0.5 s of voice instead of the 0.3 s of
/// the confirmation, plus the scoring).
#[derive(Debug, Clone, Default)]
pub struct InterruptHold {
    since: Option<Duration>,
    /// Voiced seconds required before the next early look fires.
    next_look_voiced: f32,
    /// An early look is currently running (at most one in flight).
    look_in_flight: bool,
    /// Sample offset skipped on the next early look (echo-drowned prefix,
    /// or everything captured before the answer paused).
    skip_samples: usize,
    /// The answer is paused (since then).
    paused: Option<Duration>,
}

impl InterruptHold {
    /// Confirmed speech over the answer: a candidate, nothing paused yet.
    /// False when one is already under check.
    pub fn begin(&mut self, now: Duration) -> bool {
        if self.since.is_some() {
            return false;
        }
        self.since = Some(now);
        self.next_look_voiced = EARLY_VERIFY_SECS;
        self.look_in_flight = false;
        self.skip_samples = 0;
        self.paused = None;
        true
    }

    /// A candidate is under check.
    pub fn held(&self) -> bool {
        self.since.is_some()
    }

    /// The answer is paused for it.
    pub fn paused(&self) -> bool {
        self.paused.is_some()
    }

    /// Sample offset to skip on the next early look.
    pub fn skip_samples(&self) -> usize {
        self.skip_samples
    }

    /// An early look should be taken now: a candidate, no look in flight,
    /// and `voiced_secs` has reached the next check threshold.
    pub fn take_early(&mut self, voiced_secs: f32) -> bool {
        if self.since.is_some() && !self.look_in_flight && voiced_secs >= self.next_look_voiced {
            self.look_in_flight = true;
            self.next_look_voiced = voiced_secs + EARLY_RECHECK_STEP;
            return true;
        }
        false
    }

    /// The early look's result, recording how many samples were already
    /// examined so a follow-up look focuses on the fresher (or post-pause)
    /// audio.
    pub fn on_look_at(&mut self, look: Look, now: Duration, sample_count: usize) -> HoldOutcome {
        self.look_in_flight = false;
        if self.since.is_none() {
            return HoldOutcome::Idle;
        }
        match look {
            OverPlayback::Owner => {
                self.since = None;
                self.paused = None;
                self.skip_samples = 0;
                HoldOutcome::Stop
            }
            OverPlayback::OwnerLike if self.paused.is_none() => {
                self.paused = Some(now);
                self.skip_samples = sample_count;
                HoldOutcome::Pause
            }
            OverPlayback::OwnerLike => HoldOutcome::Wait,
            OverPlayback::Echo => {
                self.skip_samples = sample_count;
                HoldOutcome::Wait
            }
        }
    }

    /// The early look's result. The echo leaves the answer alone but keeps
    /// the candidate: later re-checks and the utterance's end have the last word.
    pub fn on_look(&mut self, look: Look, now: Duration) -> HoldOutcome {
        self.on_look_at(look, now, 0)
    }

    /// A verdict from the owner gate's window rule (no playback judgement:
    /// the gate on without a profile score). Owner stops, someone else
    /// releases, unsure waits.
    pub fn on_verdict(&mut self, v: Verdict) -> HoldOutcome {
        self.look_in_flight = false;
        if self.since.is_none() {
            return HoldOutcome::Idle;
        }
        match v {
            Verdict::Owner => {
                self.since = None;
                self.paused = None;
                self.skip_samples = 0;
                HoldOutcome::Stop
            }
            Verdict::NotOwner => {
                self.since = None;
                self.paused = None;
                self.skip_samples = 0;
                HoldOutcome::Release
            }
            Verdict::Unsure => HoldOutcome::Wait,
        }
    }

    /// The utterance ended and was admitted or not: the final word.
    pub fn on_admission(&mut self, a: Admission) -> HoldOutcome {
        self.look_in_flight = false;
        self.skip_samples = 0;
        if self.since.take().is_none() {
            return HoldOutcome::Idle;
        }
        self.paused = None;
        match a {
            Admission::Accept => HoldOutcome::Stop,
            Admission::Reject { .. } => HoldOutcome::Release,
        }
    }

    /// Called now and then: a pause without a decision ends after
    /// [`HOLD_MAX`]; a candidate that never paused is forgotten after
    /// [`CANDIDATE_MAX`] (its utterance was dropped by the detector).
    pub fn tick(&mut self, now: Duration) -> HoldOutcome {
        match (self.since, self.paused) {
            (Some(_), Some(p)) if now.saturating_sub(p) >= HOLD_MAX => {
                self.since = None;
                self.paused = None;
                self.look_in_flight = false;
                self.skip_samples = 0;
                HoldOutcome::Release
            }
            (Some(t), None) if now.saturating_sub(t) >= CANDIDATE_MAX => {
                self.since = None;
                self.look_in_flight = false;
                self.skip_samples = 0;
                HoldOutcome::Release
            }
            (Some(_), _) => HoldOutcome::Wait,
            (None, _) => HoldOutcome::Idle,
        }
    }

    /// The answer ended by itself or was stopped otherwise.
    pub fn clear(&mut self) {
        self.since = None;
        self.paused = None;
        self.look_in_flight = false;
        self.skip_samples = 0;
    }
}

/// How long each took (logged; the decision must not delay the request).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timing {
    pub transcribe: Duration,
    /// `None`: still running after the bound, not waited for.
    pub verify: Option<Duration>,
}

/// Runs the transcription and the verification at the same time, both
/// started now; once the transcription is done, waits for the verification
/// at most `bound` more. A verification that is late gives `None`: the
/// utterance is judged without a score.
pub async fn alongside<T, V>(
    transcribe: impl Future<Output = T>,
    verify: impl Future<Output = V>,
    bound: Duration,
) -> (T, Option<V>, Timing) {
    let start = tokio::time::Instant::now();
    tokio::pin!(transcribe);
    tokio::pin!(verify);
    let mut verified: Option<(V, Duration)> = None;
    let t = loop {
        tokio::select! {
            t = &mut transcribe => break t,
            v = &mut verify, if verified.is_none() => verified = Some((v, start.elapsed())),
        }
    };
    let transcribed = start.elapsed();
    if verified.is_none()
        && let Ok(v) = tokio::time::timeout(bound, &mut verify).await
    {
        verified = Some((v, start.elapsed()));
    }
    let timing = Timing {
        transcribe: transcribed,
        verify: verified.as_ref().map(|v| v.1),
    };
    (t, verified.map(|v| v.0), timing)
}

/// What identifies the assistant's voice sample and the profile it was
/// scored against: any change means scoring again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneKey {
    pub voice_id: String,
    /// Changes when the voice is re-cloned (its profile files).
    pub voice_stamp: String,
    /// Changes when the owner enrols again.
    pub profile_stamp: u64,
    /// The speaker model and revision.
    pub model: String,
}

/// What a new result changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloneChange {
    /// The assistant now speaks with the owner's voice: the gate goes off.
    Started,
    /// No longer: the gate comes back by itself.
    Ended,
    Same,
}

/// Is the assistant's voice the owner's? Cached per [`CloneKey`].
#[derive(Debug, Clone, Default)]
pub struct CloneCheck {
    key: Option<CloneKey>,
    conflict: bool,
}

impl CloneCheck {
    /// `key` was not scored yet (another voice, a re-clone, a new print).
    pub fn needs(&self, key: &CloneKey) -> bool {
        self.key.as_ref() != Some(key)
    }

    /// The conflict for `key`, when it was scored.
    pub fn conflict(&self, key: &CloneKey) -> Option<bool> {
        (self.key.as_ref() == Some(key)).then_some(self.conflict)
    }

    /// The last result, whatever its key (`false` before any).
    pub fn current(&self) -> bool {
        self.conflict
    }

    /// The assistant voice's sample scored `score` against the owner's
    /// profile (the model's clone threshold: 0.40 for CAM++ on 10 s).
    pub fn record(&mut self, key: CloneKey, score: f32, policy: &Policy) -> CloneChange {
        let now = is_owner_clone(score, policy);
        self.set(key, now)
    }

    /// No sample can be scored for `key` (no voice): no conflict.
    pub fn set(&mut self, key: CloneKey, conflict: bool) -> CloneChange {
        let was = self.conflict;
        self.key = Some(key);
        self.conflict = conflict;
        match (was, conflict) {
            (false, true) => CloneChange::Started,
            (true, false) => CloneChange::Ended,
            _ => CloneChange::Same,
        }
    }

    /// The profile or the model went: nothing is known.
    pub fn reset(&mut self) -> CloneChange {
        let was = std::mem::take(&mut self.conflict);
        self.key = None;
        if was {
            CloneChange::Ended
        } else {
            CloneChange::Same
        }
    }
}

/// Why the gate is off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OffWhy {
    /// The user turned it off.
    Disabled,
    /// No voice print.
    NoProfile,
    /// No speaker model installed (or none in this build).
    NoModel,
    /// The print was made with another model and must be made again.
    NeedsReenrolment,
    /// The assistant speaks with a clone of the owner's voice.
    AssistantVoiceIsYours,
    /// The owner is recording their voice print: their spoken answers to
    /// the workflow must not be filtered by an old print.
    Enrolling,
}

/// The gate's effective state (`owner.voiceGate` in the settings and the
/// state tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "why", rename_all = "kebab-case")]
pub enum GateState {
    On,
    Off(OffWhy),
}

impl GateState {
    pub fn on(self) -> bool {
        self == Self::On
    }
}

/// The facts the effective state comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateFacts {
    /// `owner.voiceGate` as saved; `None` (never set): on once a profile
    /// exists.
    pub setting: Option<bool>,
    pub profile: bool,
    pub model: bool,
    pub needs_reenrolment: bool,
    pub assistant_voice_is_yours: bool,
    pub enrolling: bool,
}

/// The order says what the user is told first: their own choice, then
/// what is missing, then the conflicts.
pub fn effective(f: &GateFacts) -> GateState {
    use OffWhy::*;
    let off = if f.setting == Some(false) {
        Disabled
    } else if !f.profile {
        NoProfile
    } else if !f.model {
        NoModel
    } else if f.needs_reenrolment {
        NeedsReenrolment
    } else if f.enrolling {
        Enrolling
    } else if f.assistant_voice_is_yours {
        AssistantVoiceIsYours
    } else {
        return GateState::On;
    };
    GateState::Off(off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuation::{Gathered, Requests};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio_util::sync::CancellationToken;

    const P: Policy = cs_engine::speaker::campplus::POLICY;
    const B: Strictness = Strictness::Balanced;

    fn s(secs: u64) -> Duration {
        Duration::from_secs(secs)
    }

    fn nova() -> NameMatcher {
        NameMatcher::new("Nova", &[])
    }

    /// CAM++'s bands (the trial's): a short "oui" passes only within 30 s
    /// of a verified sentence.
    #[test]
    fn short_utterances_pass_within_the_window_only() {
        let mut g = OwnerGate::new();
        // Not verified yet: a short "oui" is unsure, dropped.
        assert_eq!(g.judge(Some(0.30), 0.6, B, &P, s(0)), Verdict::Unsure);
        assert_eq!(
            OwnerGate::admit(Verdict::Unsure, "Oui.", &nova()),
            Admission::Reject { unsure: true }
        );
        // A long sentence verifies the owner...
        assert_eq!(g.judge(Some(0.55), 3.0, B, &P, s(1)), Verdict::Owner);
        // ...then the same "oui" passes (a workflow's closed answer too).
        assert_eq!(g.judge(Some(0.30), 0.6, B, &P, s(10)), Verdict::Owner);
        // Too short to embed at all: the window decides.
        assert_eq!(g.judge(None, 0.3, B, &P, s(12)), Verdict::Owner);
        // The window (30 s) counts from the last verification (12 s).
        assert_eq!(g.judge(None, 0.3, B, &P, s(41)), Verdict::Owner);
        assert_eq!(g.judge(None, 0.3, B, &P, s(72)), Verdict::Unsure);
        // Clearly someone else is refused even in the window.
        g.judge(Some(0.6), 3.0, B, &P, s(80));
        assert_eq!(g.judge(Some(0.1), 0.6, B, &P, s(81)), Verdict::NotOwner);
        // A long sentence keeps its own bar in the window.
        assert_eq!(g.judge(Some(0.35), 3.0, B, &P, s(82)), Verdict::NotOwner);
        g.forget();
        assert!(!g.recent(s(83), &P));
    }

    /// "Écouter" said right after the app asked "Voulez-vous l'écouter ?",
    /// with no verification in the window (the log of 2026-11-25: 0.3 to
    /// 0.5 s voiced, scores 0.35 to 0.50, all dropped as unsure).
    #[test]
    fn an_expected_answer_passes_without_the_window_unless_clearly_someone_else() {
        // (0.46 and 0.50 at 0.4 to 0.5 s now pass as free requests too:
        // see `a_clearly_high_short_score_is_the_owner_without_the_window`.)
        for (secs, score) in [(0.3, 0.35), (0.4, 0.29), (1.0, 0.30)] {
            let mut g = OwnerGate::new();
            // As a free request: unsure or refused, never the owner.
            let free = g.judge_explained(Some(score), secs, B, &P, s(100), false);
            assert_ne!(free.verdict, Verdict::Owner, "{secs} {score}");
            // As the answer the step expects: the owner.
            let j = g.judge_explained(Some(score), secs, B, &P, s(100), true);
            assert_eq!(j.verdict, Verdict::Owner, "{secs} {score}");
            assert_eq!(j.rule, Rule::ExpectedAnswer);
            // Not remembered: a free request right after is judged as before.
            assert!(!g.recent(s(101), &P));
            assert_eq!(
                g.judge(Some(score), secs, B, &P, s(101)),
                free.verdict,
                "{secs} {score}"
            );
        }
        let mut g = OwnerGate::new();
        // A clearly different voice is refused even as an expected answer.
        let j = g.judge_explained(Some(0.12), 0.4, B, &P, s(0), true);
        assert_eq!(j.verdict, Verdict::NotOwner);
        // A long utterance keeps its band: the leniency is for a few words.
        let j = g.judge_explained(Some(0.30), 2.0, B, &P, s(0), true);
        assert_eq!(j.verdict, Verdict::NotOwner);
        assert_eq!(j.rule, Rule::Band);
        // No score (too short to embed): accepted as an expected answer
        // (the caller passes `expected` false while our sound may be heard).
        let j = g.judge_explained(None, 0.2, B, &P, s(0), true);
        assert_eq!(j.verdict, Verdict::Owner);
        // The log says which rule applied: no more "score 0.50 / 0.37 →
        // unsure" without why.
        let j = g.judge_explained(Some(0.30), 0.5, B, &P, s(0), false);
        assert_eq!(
            (j.verdict, j.rule),
            (Verdict::Unsure, Rule::ShortNeedsRecent)
        );
        let line = j.to_string();
        assert!(
            line.contains("short") && line.contains("0.25") && line.contains("0.37"),
            "{line}"
        );
        assert!(line.contains("not verified yet"), "{line}");
    }

    /// The assistant's own voice is dropped before the gate (`who_spoke`),
    /// whatever the text: an expected answer gives it nothing.
    #[test]
    fn the_assistants_voice_is_never_an_expected_answer() {
        let sc = VoiceScores {
            owner: Some(0.30),
            assistant: Some(0.72),
            clip: None,
        };
        let mut g = OwnerGate::new();
        assert_eq!(
            who_spoke(&mut g, true, &sc, 0.5, B, &P, true, false, s(0)),
            Speaker::Assistant
        );
    }

    /// The window counts listening time: a short pause keeps it, a long one
    /// forgets it.
    #[test]
    fn the_recent_window_survives_a_short_pause_of_listening() {
        let mut g = OwnerGate::new();
        assert_eq!(g.judge(Some(0.6), 3.0, B, &P, s(0)), Verdict::Owner);
        // 20 s later, paused for 40 s, then 5 s more: 25 s of listening.
        g.pause(s(20));
        g.resume(s(60));
        assert!(g.recent(s(65), &P));
        assert_eq!(g.judge(Some(0.30), 0.5, B, &P, s(65)), Verdict::Owner);
        // A pause longer than PAUSE_KEEPS_WINDOW forgets it.
        g.pause(s(70));
        g.resume(s(70) + PAUSE_KEEPS_WINDOW + s(1));
        assert!(!g.recent(s(70) + PAUSE_KEEPS_WINDOW + s(2), &P));
        // Resuming without a pause changes nothing.
        let mut h = OwnerGate::new();
        h.judge(Some(0.6), 3.0, B, &P, s(0));
        h.resume(s(10));
        assert!(!h.recent(s(31), &P));
    }

    /// The assistant's echo, the owner and others, with and without a
    /// profile, gate on or off, and with a clone conflict.
    #[test]
    fn who_spoke_table() {
        use Speaker::*;
        let sc = |o: Option<f32>, a: Option<f32>| VoiceScores {
            owner: o,
            assistant: a,
            clip: None,
        };
        // (scores, secs, gate on, sound recent, clone conflict, want)
        let rows: &[(VoiceScores, f32, bool, bool, bool, Speaker)] = &[
            // The assistant's echo while it plays: dropped, gate or not.
            (sc(Some(0.1), Some(0.7)), 2.0, true, true, false, Assistant),
            (sc(None, Some(0.6)), 2.0, false, true, false, Assistant),
            (sc(None, Some(0.6)), 3.0, true, true, false, Assistant),
            // Not right after our sound: never taken for the echo.
            (sc(None, Some(0.7)), 2.0, false, false, false, Anyone),
            // Too close to the owner's score: the owner gate decides.
            (
                sc(Some(0.62), Some(0.66)),
                3.0,
                true,
                true,
                false,
                Gate(Verdict::Owner),
            ),
            // Under the length's threshold: not the assistant.
            (sc(None, Some(0.30)), 3.0, false, true, false, Anyone),
            // The owner, while the assistant spoke.
            (
                sc(Some(0.6), Some(0.1)),
                3.0,
                true,
                true,
                false,
                Gate(Verdict::Owner),
            ),
            // Someone else (the TV), gate on: dropped by the gate.
            (
                sc(Some(0.1), Some(0.1)),
                3.0,
                true,
                true,
                false,
                Gate(Verdict::NotOwner),
            ),
            // Gate off: as before.
            (sc(Some(0.1), Some(0.1)), 3.0, false, true, false, Anyone),
            // A clone of the owner: the print cannot decide.
            (sc(Some(0.6), Some(0.9)), 3.0, false, true, true, Anyone),
        ];
        for (i, (s, secs, on, recent, conflict, want)) in rows.iter().enumerate() {
            let mut g = OwnerGate::new();
            let got = who_spoke(
                &mut g,
                *on,
                s,
                *secs,
                B,
                &P,
                *recent,
                *conflict,
                Duration::ZERO,
            );
            assert_eq!(got, *want, "row {i}");
        }
    }

    /// The log of 2026-11-25, 18:00: the owner's short requests, 80 to 99 s
    /// after the last verification, all dropped as unsure. Now a clearly
    /// high score is the owner (and opens the window); 0.28 stays unsure.
    #[test]
    fn a_clearly_high_short_score_is_the_owner_without_the_window() {
        let mut g = OwnerGate::new();
        g.judge(Some(0.6), 3.0, B, &P, s(0));
        let mut hint = UnsureHint::default();
        let n = nova();
        let j = g.judge_explained(Some(0.62), 0.7, B, &P, s(82), false);
        assert_eq!(j.verdict, Verdict::Owner, "{j}");
        // It opened the window: the next short one is in it.
        assert!(g.recent(s(83), &P));
        g.forget();
        let j = g.judge_explained(Some(0.50), 0.4, B, &P, s(94), false);
        assert_eq!(j.verdict, Verdict::Owner, "{j}");
        g.forget();
        let j = g.judge_explained(Some(0.28), 0.4, B, &P, s(99), false);
        assert_eq!(j.verdict, Verdict::Unsure, "{j}");
        let a = OwnerGate::admit_scored(j.verdict, j.score, "Utilise la nouvelle voix.", &n);
        assert_eq!(a, Admission::Reject { unsure: true });
        assert!(!hint.on_admission(a, s(99)), "one drop: no hint yet");
        // Another voice at 0.4 s scoring 0.30: not accepted.
        let mut g = OwnerGate::new();
        let j = g.judge_explained(Some(0.30), 0.4, B, &P, s(0), false);
        assert_ne!(j.verdict, Verdict::Owner);
        assert_eq!(
            OwnerGate::admit_scored(j.verdict, j.score, "Mets de la musique.", &n),
            Admission::Reject { unsure: true }
        );
        // Under the recent tier: another voice, silently dropped.
        let j = g.judge_explained(Some(0.20), 0.4, B, &P, s(1), false);
        assert_eq!(j.verdict, Verdict::NotOwner);
    }

    /// A strong expected answer is the full rule: it opens the window; a
    /// weak one passes but does not.
    #[test]
    fn a_strong_expected_answer_refreshes_the_window() {
        let mut g = OwnerGate::new();
        let j = g.judge_explained(Some(0.45), 0.5, B, &P, s(0), true);
        assert_eq!(j.verdict, Verdict::Owner);
        assert!(g.recent(s(10), &P));
        let mut g = OwnerGate::new();
        let j = g.judge_explained(Some(0.30), 0.5, B, &P, s(0), true);
        assert_eq!((j.verdict, j.rule), (Verdict::Owner, Rule::ExpectedAnswer));
        assert!(!g.recent(s(10), &P));
    }

    /// Two unsure drops in a row: the hint once, then not again for a
    /// minute; another voice's drops never trigger it.
    #[test]
    fn the_unsure_hint_is_said_once_not_in_a_loop() {
        let mut h = UnsureHint::default();
        let unsure = Admission::Reject { unsure: true };
        let other = Admission::Reject { unsure: false };
        assert!(!h.on_admission(other, s(0)));
        assert!(!h.on_admission(other, s(1)));
        assert!(!h.on_admission(unsure, s(10)));
        assert!(h.on_admission(unsure, s(15)));
        for t in [16, 20, 30, 40, 60] {
            assert!(!h.on_admission(unsure, s(t)), "{t}");
        }
        // Too far apart: no pair.
        let mut h = UnsureHint::default();
        assert!(!h.on_admission(unsure, s(0)));
        assert!(!h.on_admission(unsure, s(30)));
        // An accepted one in between ends the run.
        let mut h = UnsureHint::default();
        assert!(!h.on_admission(unsure, s(0)));
        assert!(!h.on_admission(Admission::Accept, s(1)));
        assert!(!h.on_admission(unsure, s(2)));
        // After a minute it may be said again.
        let mut h = UnsureHint::default();
        h.on_admission(unsure, s(0));
        assert!(h.on_admission(unsure, s(1)));
        h.on_admission(unsure, s(70));
        assert!(h.on_admission(unsure, s(71)));
    }

    /// "Nova, utilise la nouvelle voix", short and unsure: the name is the
    /// wake word; with no score (nothing to tell) it is not enough.
    #[test]
    fn a_short_unsure_request_starting_with_the_name_passes() {
        let n = nova();
        let mut g = OwnerGate::new();
        let j = g.judge_explained(Some(0.30), 0.6, B, &P, s(0), false);
        assert_eq!(j.verdict, Verdict::Unsure);
        assert_eq!(
            OwnerGate::admit_scored(j.verdict, j.score, "Nova, utilise la nouvelle voix.", &n),
            Admission::Accept
        );
        assert_eq!(
            OwnerGate::admit_scored(j.verdict, None, "Nova, utilise la nouvelle voix.", &n),
            Admission::Reject { unsure: true }
        );
        assert_eq!(
            OwnerGate::admit_scored(j.verdict, j.score, "Utilise la nouvelle voix, Nova.", &n),
            Admission::Reject { unsure: true }
        );
    }

    #[test]
    fn unsure_passes_only_for_a_named_code_command() {
        let n = nova();
        for (text, ok) in [
            ("Nova, réveille-toi.", true),
            ("Nova", true),
            ("Nova, mets-toi en pause.", true),
            ("Nova, affiche-toi.", true),
            ("Nova, stop.", true),
            // Commands without the name, or requests with it: no.
            ("Mets-toi en pause.", false),
            ("Stop.", false),
            ("Nova, quelle heure est-il ?", false),
            ("Oui.", false),
        ] {
            let want = if ok {
                Admission::Accept
            } else {
                Admission::Reject { unsure: true }
            };
            assert_eq!(OwnerGate::admit(Verdict::Unsure, text, &n), want, "{text}");
        }
        // Someone else is never let through, named or not; the owner always.
        assert_eq!(
            OwnerGate::admit(Verdict::NotOwner, "Nova, réveille-toi.", &n),
            Admission::Reject { unsure: false }
        );
        assert_eq!(
            OwnerGate::admit(Verdict::Owner, "Raconte une histoire.", &n),
            Admission::Accept
        );
    }

    /// Waking by name: someone else's "Nova" is refused (not owner); an
    /// unsure one passes only because it is the named wake command.
    #[test]
    fn waking_requires_the_owner_when_the_gate_is_on() {
        let mut g = OwnerGate::new();
        let n = nova();
        let v = g.judge(Some(0.1), 0.5, B, &P, s(100));
        assert_eq!(
            OwnerGate::admit(v, "Nova", &n),
            Admission::Reject { unsure: false }
        );
        let v = g.judge(Some(0.3), 0.5, B, &P, s(100));
        assert_eq!(v, Verdict::Unsure);
        assert_eq!(OwnerGate::admit(v, "Nova", &n), Admission::Accept);
    }

    /// Speech over the answer: the answer plays on while the voice is
    /// scored; the owner stops it, a voice that may be the owner's pauses
    /// it until its end, an echo never touches it.
    #[test]
    fn an_interruption_is_checked_without_pausing_for_an_echo() {
        let mut h = InterruptHold::default();
        assert_eq!(h.on_look(OverPlayback::Owner, s(0)), HoldOutcome::Idle);
        assert!(h.begin(s(0)));
        assert!(!h.begin(s(0)), "one candidate at a time");
        assert!(!h.paused(), "nothing paused at the speech's start");
        // The early look fires at EARLY_VERIFY_SECS, not again while in flight,
        // and re-checks every EARLY_RECHECK_STEP once a look completes.
        assert!(!h.take_early(0.3));
        assert!(h.take_early(0.4));
        assert!(!h.take_early(1.0), "one look in flight at a time");
        // An echo: the answer is not paused, prefix samples are skipped on re-check.
        assert_eq!(
            h.on_look_at(OverPlayback::Echo, s(0), 11_200),
            HoldOutcome::Wait
        );
        assert!(!h.paused());
        assert_eq!(h.skip_samples(), 11_200);
        assert!(!h.take_early(0.8));
        assert!(h.take_early(0.9), "re-checks after EARLY_RECHECK_STEP");
        assert_eq!(
            h.on_look_at(OverPlayback::Owner, s(1), 19_200),
            HoldOutcome::Stop
        );
        assert!(!h.held());
        // An echo at the look followed by rejection at the end releases cleanly.
        assert!(h.begin(s(5)));
        assert!(h.take_early(0.4));
        assert_eq!(h.on_look(OverPlayback::Echo, s(5)), HoldOutcome::Wait);
        assert_eq!(
            h.on_admission(Admission::Reject { unsure: false }),
            HoldOutcome::Release
        );
        // The owner: stopped at the early look.
        h.begin(s(10));
        assert_eq!(h.on_look(OverPlayback::Owner, s(10)), HoldOutcome::Stop);
        assert!(!h.held());
        // May be the owner: paused once, records skip offset for clean post-pause re-check,
        // and stops as soon as the follow-up look or admission proves the owner.
        h.begin(s(20));
        assert!(h.take_early(0.4));
        assert_eq!(
            h.on_look_at(OverPlayback::OwnerLike, s(20), 11_200),
            HoldOutcome::Pause
        );
        assert_eq!(h.skip_samples(), 11_200);
        assert_eq!(h.on_look(OverPlayback::OwnerLike, s(20)), HoldOutcome::Wait);
        assert!(h.paused());
        assert_eq!(h.on_admission(Admission::Accept), HoldOutcome::Stop);
        // An echo at the look, then the whole utterance proves the owner:
        // still stopped (its request is not lost as "busy").
        h.begin(s(30));
        h.on_look(OverPlayback::Echo, s(30));
        assert_eq!(h.on_admission(Admission::Accept), HoldOutcome::Stop);
        // A pause without a decision ends after HOLD_MAX.
        h.begin(s(40));
        h.on_look(OverPlayback::OwnerLike, s(40));
        assert_eq!(h.tick(s(45)), HoldOutcome::Wait);
        assert_eq!(h.tick(s(40) + HOLD_MAX), HoldOutcome::Release);
        assert_eq!(h.tick(s(40) + HOLD_MAX + s(1)), HoldOutcome::Idle);
        // A candidate never paused and never ended is forgotten.
        h.begin(s(50));
        assert_eq!(h.tick(s(55)), HoldOutcome::Wait);
        assert_eq!(h.tick(s(50) + CANDIDATE_MAX), HoldOutcome::Release);
        assert!(!h.held());

        // Stop/barge-in word in OwnerLike band over playback is accepted without
        // proving owner or admitting ordinary sentences.
        let pj = judge_over_playback(
            &VoiceScores {
                owner: Some(0.30),
                assistant: Some(0.05),
                clip: None,
            },
            0.5,
            B,
            &P,
            false,
            false,
        );
        assert_eq!(pj.what, OverPlayback::OwnerLike);
        assert_eq!(
            OwnerGate::admit_over_playback(
                Verdict::Unsure,
                Some(0.30),
                "Stop.",
                &nova(),
                crate::PromptLanguage::French,
                Some(pj),
            ),
            Admission::Accept
        );
        assert_eq!(
            OwnerGate::admit_over_playback(
                Verdict::Unsure,
                Some(0.30),
                "Attends.",
                &nova(),
                crate::PromptLanguage::French,
                Some(pj),
            ),
            Admission::Accept
        );
        assert_eq!(
            OwnerGate::admit_over_playback(
                Verdict::Unsure,
                Some(0.30),
                "Ouvre mes fichiers.",
                &nova(),
                crate::PromptLanguage::French,
                Some(pj),
            ),
            Admission::Reject { unsure: true }
        );
    }

    /// The burst of 2026-11-26 11:28 (the assistant speaking, its echo
    /// through the canceller): scores 0.01, 0.06, -0.02, 0.02, -0.07 against
    /// the owner at 0.4 to 0.8 s voiced, and one at print 0.38 / owner 0.04:
    /// all the app's echo, none owner-like. The owner's genuine utterances
    /// of that session (0.52 to 0.68 at 0.4 to 2.3 s) are the owner.
    #[test]
    fn the_logged_echo_burst_is_echo_and_the_owner_is_not() {
        let sc = |o: f32, a: Option<f32>| VoiceScores {
            owner: Some(o),
            assistant: a,
            clip: None,
        };
        for (o, secs) in [
            (0.01, 0.4),
            (0.06, 0.8),
            (-0.02, 0.4),
            (0.02, 0.4),
            (-0.07, 0.4),
        ] {
            let j = judge_over_playback(&sc(o, None), secs, B, &P, false, false);
            assert_eq!(j.what, OverPlayback::Echo, "{o} {secs}");
        }
        let j = judge_over_playback(&sc(0.04, Some(0.38)), 0.5, B, &P, false, false);
        assert_eq!(j.what, OverPlayback::Echo);
        for (o, secs) in [
            (0.52, 0.4),
            (0.61, 1.2),
            (0.67, 1.4),
            (0.68, 2.0),
            (0.60, 2.3),
        ] {
            let j = judge_over_playback(&sc(o, Some(0.05)), secs, B, &P, false, false);
            assert_eq!(j.what, OverPlayback::Owner, "{o} {secs}");
        }
        // Between the recent tier and the bar: owner-like (paused, then
        // shown as not recognised if it stays there).
        let j = judge_over_playback(&sc(0.30, None), 1.0, B, &P, false, false);
        assert_eq!(j.what, OverPlayback::OwnerLike);
        // No score: owner-like (the caller's other checks decide).
        let none = VoiceScores::default();
        let j = judge_over_playback(&none, 1.0, B, &P, false, false);
        assert_eq!(j.what, OverPlayback::OwnerLike);
        // The print alone, owner close to it: not taken for the echo.
        let j = judge_over_playback(&sc(0.55, Some(0.50)), 1.2, B, &P, false, false);
        assert_eq!(j.what, OverPlayback::Owner);
    }

    /// Loud playback: the bar goes up and an interruption needs 0.8 s of
    /// voice; what only the loud rule refused is marked.
    #[test]
    fn loud_playback_needs_stronger_evidence() {
        let sc = |o: f32| VoiceScores {
            owner: Some(o),
            assistant: None,
            clip: None,
        };
        let j = judge_over_playback(&sc(0.40), 1.0, B, &P, true, false);
        assert_eq!((j.what, j.by_loudness), (OverPlayback::OwnerLike, true));
        assert!((j.bar - 0.42).abs() < 1e-6, "{}", j.bar);
        let j = judge_over_playback(&sc(0.60), 0.5, B, &P, true, false);
        assert_eq!((j.what, j.by_loudness), (OverPlayback::OwnerLike, true));
        let j = judge_over_playback(&sc(0.60), 1.0, B, &P, true, false);
        assert_eq!(j.what, OverPlayback::Owner);
        let j = judge_over_playback(&sc(0.10), 1.0, B, &P, true, false);
        assert_eq!((j.what, j.by_loudness), (OverPlayback::Echo, false));
        // The level tracker: loud while playing near full scale or over
        // -20 dBFS, for the echo tail after; quiet capture or no playback
        // never makes it loud.
        let mut l = LoudEcho::default();
        l.on_capture(s(0), true, 0.3, 0.03);
        assert!(!l.loud(s(0)));
        l.on_capture(s(1), false, 1.0, 0.5);
        assert!(!l.loud(s(1)));
        l.on_capture(s(2), true, 0.95, 0.05);
        assert!(l.loud(s(2)) && l.loud(s(3)));
        assert!(!l.loud(s(4)));
        let (peak, _) = l.levels_dbfs();
        assert!(peak > -1.0, "{peak}");
    }

    /// No score in time while none of the app's sound may be in the
    /// microphone: accepted, and not a verification.
    #[test]
    fn no_score_does_not_apply_the_gate_and_verifies_nothing() {
        let g = OwnerGate::new();
        let j = g.open_without_score(2.3, &P, s(10));
        assert_eq!((j.verdict, j.rule), (Verdict::Owner, Rule::GateNotApplied));
        assert!(j.to_string().contains("gate not applied"), "{j}");
        assert!(!g.recent(s(11), &P));
        assert_eq!(
            OwnerGate::admit_scored(j.verdict, None, "Mets la voix de Paul.", &nova()),
            Admission::Accept
        );
    }

    /// The 2.3 s sentence of 11:27:44: transcribed in 0.18 s, its 3.5 s of
    /// audio scored in about 0.39 s in a debug build. The old 150 ms bound
    /// gave up; the new one waits for it.
    #[tokio::test(start_paused = true)]
    async fn a_three_second_utterance_gets_its_score() {
        let ms = Duration::from_millis;
        let (_, v, timing) = alongside(
            async { tokio::time::sleep(ms(180)).await },
            async {
                tokio::time::sleep(ms(390)).await;
                0.62f32
            },
            VERIFY_BOUND,
        )
        .await;
        assert_eq!(v, Some(0.62));
        assert_eq!(timing.verify, Some(ms(390)));
        let (_, v, _) = alongside(
            async { tokio::time::sleep(ms(180)).await },
            async {
                tokio::time::sleep(ms(390)).await;
            },
            ms(150),
        )
        .await;
        assert!(v.is_none(), "what the old bound did");
    }

    #[tokio::test(start_paused = true)]
    async fn verification_never_delays_the_transcription_beyond_the_bound() {
        let ms = Duration::from_millis;
        // Verification first (the usual case): no wait at all.
        let (t, v, timing) = alongside(
            async {
                tokio::time::sleep(ms(300)).await;
                "texte"
            },
            async {
                tokio::time::sleep(ms(80)).await;
                0.7f32
            },
            VERIFY_BOUND,
        )
        .await;
        assert_eq!((t, v), ("texte", Some(0.7)));
        assert_eq!(timing.transcribe, ms(300));
        assert_eq!(timing.verify, Some(ms(80)));
        // Both started together: the total is the longer, not the sum.
        let start = tokio::time::Instant::now();
        let (_, v, _) = alongside(
            async { tokio::time::sleep(ms(300)).await },
            async { tokio::time::sleep(ms(400)).await },
            VERIFY_BOUND,
        )
        .await;
        assert!(v.is_some());
        assert_eq!(start.elapsed(), ms(400));
        // A slow verification is given up at the bound.
        let start = tokio::time::Instant::now();
        let (_, v, timing): ((), Option<()>, _) = alongside(
            async { tokio::time::sleep(ms(300)).await },
            async { tokio::time::sleep(ms(5000)).await },
            VERIFY_BOUND,
        )
        .await;
        assert!(v.is_none() && timing.verify.is_none());
        assert_eq!(start.elapsed(), ms(300) + VERIFY_BOUND);
    }

    /// The request of several pieces: a piece rejected by the gate is not
    /// joined, and a request whose every piece is someone else's never
    /// reaches the model (the provider is called zero times).
    #[tokio::test(start_paused = true)]
    async fn rejected_pieces_never_reach_the_model() {
        let requests: Requests<()> = Requests::new();
        let provider_calls = Arc::new(AtomicUsize::new(0));
        let n = nova();
        let mut gate = OwnerGate::new();
        // Each piece: (text, score, voiced seconds).
        let mut run = |pieces: &[(&str, f32, f32)]| {
            for (text, score, secs) in pieces {
                let v = gate.judge(Some(*score), *secs, B, &P, s(0));
                let heard = match OwnerGate::admit(v, text, &n) {
                    Admission::Accept => Some((text.to_string(), ())),
                    Admission::Reject { .. } => None,
                };
                requests.announce(tokio::time::Instant::now()).finish(heard);
            }
        };
        run(&[("Le voisin parle.", 0.12, 2.0), ("Encore lui.", 0.1, 2.0)]);
        let cancel = CancellationToken::new();
        let g = requests.gather(&cancel, &|| false).await;
        if matches!(g, Gathered::Request { .. }) {
            provider_calls.fetch_add(1, Ordering::SeqCst);
        }
        assert_eq!(g, Gathered::Nothing);
        assert_eq!(provider_calls.load(Ordering::SeqCst), 0);
        // The owner's two pieces with someone else's in between: joined
        // without it.
        run(&[
            ("Crée une voix", 0.55, 1.6),
            ("Tu viens manger ?", 0.15, 1.8),
            ("à partir de la vidéo.", 0.5, 2.0),
        ]);
        match requests.gather(&cancel, &|| false).await {
            Gathered::Request { pieces, upto } => {
                let text: Vec<String> = pieces.into_iter().map(|p| p.0).collect();
                assert_eq!(text.join(" "), "Crée une voix à partir de la vidéo.");
                requests.done(upto, true);
            }
            other => panic!("{other:?}"),
        }
    }

    /// With the filter off, a low owner score never decides: the listener
    /// takes anyone, and the print needs its length's bar, as without a
    /// profile (a low owner score must not lower it to the recent tier).
    #[test]
    fn with_the_gate_off_identity_decides_nothing() {
        let mut g = OwnerGate::new();
        // The owner's own words scoring far under every bar, no sound.
        let low = VoiceScores {
            owner: Some(0.02),
            assistant: Some(0.05),
            clip: None,
        };
        for secs in [0.4, 1.0, 3.0] {
            assert_eq!(
                who_spoke(&mut g, false, &low, secs, B, &P, false, false, s(1)),
                Speaker::Anyone
            );
            assert_eq!(
                who_spoke(&mut g, false, &low, secs, B, &P, true, false, s(1)),
                Speaker::Anyone
            );
        }
        // A print score of 0.30 over our sound: with the owner's low score
        // counted it would be "the assistant" (0.25 and 0.10 over 0.02);
        // with the gate off it is not, at 1 s (bar 0.37).
        let mixed = VoiceScores {
            owner: Some(0.02),
            assistant: Some(0.30),
            clip: None,
        };
        assert!(is_own_voice(&mixed, 1.0, &P, true, false));
        assert!(!own_voice_without_gate(&mixed, 1.0, &P, true, false));
        // The assistant's own echo, clearly its voice: still dropped.
        let echo = VoiceScores {
            owner: Some(0.05),
            assistant: Some(0.62),
            clip: None,
        };
        assert!(own_voice_without_gate(&echo, 1.0, &P, true, false));
        assert!(own_voice_without_gate(
            &echo.without_owner(),
            3.0,
            &P,
            true,
            false
        ));
        // Not while nothing of ours plays, nor with a clone of the owner.
        assert!(!own_voice_without_gate(&echo, 1.0, &P, false, false));
        assert!(!own_voice_without_gate(&echo, 1.0, &P, true, true));
    }

    #[test]
    fn the_gate_off_offer_needs_two_drops_and_comes_once_a_minute() {
        let mut o = GateOffOffer::default();
        assert!(!o.on_identity_drop(s(0)));
        // Too far apart: no pair.
        assert!(!o.on_identity_drop(s(61)));
        assert!(o.on_identity_drop(s(80)));
        // Two more right away: within the minute, not again.
        assert!(!o.on_identity_drop(s(85)));
        assert!(!o.on_identity_drop(s(90)));
        // A minute after the offer, a pair (90 and 140) offers again.
        assert!(o.on_identity_drop(s(140)));
        assert!(!o.on_identity_drop(s(141)));
    }

    #[test]
    fn the_assistant_speaking_with_the_owners_clone_turns_the_gate_off() {
        let key = |voice: &str, stamp: &str, profile: u64| CloneKey {
            voice_id: voice.into(),
            voice_stamp: stamp.into(),
            profile_stamp: profile,
            model: "test-spectral@1".into(),
        };
        let mut c = CloneCheck::default();
        let k1 = key("v-moi", "a", 1);
        assert!(c.needs(&k1));
        assert_eq!(c.record(k1.clone(), 0.58, &P), CloneChange::Started);
        assert_eq!(c.conflict(&k1), Some(true));
        assert!(!c.needs(&k1));
        // Recomputed when the voice changes: another voice, no conflict.
        let k2 = key("v-nova", "b", 1);
        assert!(c.needs(&k2));
        assert_eq!(c.record(k2.clone(), 0.2, &P), CloneChange::Ended);
        // Re-cloned voice, new print: recomputed too.
        assert!(c.needs(&key("v-nova", "c", 1)));
        assert!(c.needs(&key("v-nova", "b", 2)));
        assert_eq!(c.record(k2, 0.2, &P), CloneChange::Same);
        c.set(k1, true);
        assert_eq!(c.reset(), CloneChange::Ended);

        let mut f = GateFacts {
            setting: None,
            profile: true,
            model: true,
            needs_reenrolment: false,
            assistant_voice_is_yours: false,
            enrolling: false,
        };
        assert_eq!(effective(&f), GateState::On);
        f.assistant_voice_is_yours = true;
        assert_eq!(effective(&f), GateState::Off(OffWhy::AssistantVoiceIsYours));
        // The setting is not rewritten: the conflict ending brings it back.
        f.assistant_voice_is_yours = false;
        assert_eq!(effective(&f), GateState::On);
        f.setting = Some(false);
        assert_eq!(effective(&f), GateState::Off(OffWhy::Disabled));
        f.setting = Some(true);
        f.model = false;
        assert_eq!(effective(&f), GateState::Off(OffWhy::NoModel));
        f.profile = false;
        assert_eq!(effective(&f), GateState::Off(OffWhy::NoProfile));
        assert_eq!(
            serde_json::to_value(GateState::Off(OffWhy::AssistantVoiceIsYours)).unwrap(),
            serde_json::json!({"state": "off", "why": "assistant-voice-is-yours"})
        );
    }

    #[test]
    fn the_early_attribution_is_clear_or_unknown() {
        let p = cs_engine::speaker::campplus::POLICY;
        let b = Strictness::Balanced;
        assert_eq!(early_attribution(Some(0.05), b, &p), Some(false));
        assert_eq!(
            early_attribution(Some(p.short_threshold + 0.01), b, &p),
            Some(true)
        );
        assert_eq!(
            early_attribution(Some((p.recent_threshold + p.short_threshold) / 2.0), b, &p),
            None
        );
        assert_eq!(early_attribution(None, b, &p), None);
        assert_eq!(early_attribution(Some(f32::NAN), b, &p), None);
    }

    /// Only a full bar proves the owner: the band, the short bar without
    /// the window, the full bar over playback. The window's tier, an
    /// expected answer, a missing score and an unsure verdict do not.
    #[test]
    fn only_a_full_bar_proves_the_owner() {
        let mut g = OwnerGate::new();
        // A long sentence at the band's bar.
        let j = g.judge_explained(Some(0.60), 3.0, B, &P, s(0), false);
        assert_eq!((j.rule, j.verdict), (Rule::Band, Verdict::Owner));
        assert!(j.proves_owner());
        // Short and inside the window, under the band: the recent tier.
        let j = g.judge_explained(Some(0.30), 1.0, B, &P, s(5), false);
        assert_eq!((j.rule, j.verdict), (Rule::RecentTier, Verdict::Owner));
        assert!(!j.proves_owner());
        // Very short, no window: clearly high passes and proves.
        g.forget();
        let j = g.judge_explained(Some(0.62), 0.6, B, &P, s(100), false);
        assert_eq!(
            (j.rule, j.verdict),
            (Rule::ShortNeedsRecent, Verdict::Owner)
        );
        assert!(j.proves_owner());
        // Short, between the tiers, no window, but an expected answer.
        g.forget();
        let j = g.judge_explained(Some(0.30), 0.6, B, &P, s(200), true);
        assert_eq!(j.rule, Rule::ExpectedAnswer);
        assert_eq!(j.verdict, Verdict::Owner);
        assert!(!j.proves_owner());
        // No score: never proof.
        let j = g.open_without_score(2.0, &P, s(300));
        assert_eq!(j.rule, Rule::GateNotApplied);
        assert!(!j.proves_owner());
        // Unsure (let through by the name elsewhere): no proof.
        g.forget();
        let j = g.judge_explained(Some(0.30), 0.6, B, &P, s(400), false);
        assert_eq!(j.verdict, Verdict::Unsure);
        assert!(!j.proves_owner());
    }

    /// Off: the gate not running says so; running, a proven owner turns it
    /// off, anything weaker gets the click offer. On: the enrolment only
    /// without a usable print.
    #[test]
    fn spoken_filter_orders_take_their_path() {
        assert_eq!(filter_off(GateState::On, true), FilterOff::Direct);
        assert_eq!(filter_off(GateState::On, false), FilterOff::Card);
        for why in [OffWhy::Disabled, OffWhy::NoProfile, OffWhy::NoModel] {
            assert_eq!(filter_off(GateState::Off(why), true), FilterOff::Already);
            assert_eq!(filter_off(GateState::Off(why), false), FilterOff::Already);
        }
        assert_eq!(filter_on_after(GateState::On), FilterOn::On);
        assert!(!filter_on_after(GateState::On).offers_enrolment());
        assert!(filter_on_after(GateState::Off(OffWhy::NoProfile)).offers_enrolment());
        assert!(filter_on_after(GateState::Off(OffWhy::NeedsReenrolment)).offers_enrolment());
        for why in [
            OffWhy::NoModel,
            OffWhy::AssistantVoiceIsYours,
            OffWhy::Enrolling,
            OffWhy::Disabled,
        ] {
            assert!(
                !filter_on_after(GateState::Off(why)).offers_enrolment(),
                "{why:?}"
            );
        }
    }
}
