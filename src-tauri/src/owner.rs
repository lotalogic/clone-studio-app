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

//! The owner over the app: their first name, their voice print and the
//! "owner's voice only" gate wired into hands-free listening, and the
//! first-run steps that concern them. Wiring only: the decisions are
//! cs-agent's `owner_gate`, the print and the model cs-engine's `speaker`,
//! the workflow cs-server's `owner_voice`.
//!
//! - Each hands-free utterance is scored while it is transcribed
//!   (`assistant::transcribe_piece`, `owner_gate::alongside`) and judged
//!   before it reaches a brain or a workflow ([`admit`]).
//! - Speech over the assistant's answer is checked while the answer plays
//!   on ([`hold_for_owner`]): its first half second of voice is scored
//!   ([`early_look`], `owner_gate::judge_over_playback`): the owner stops
//!   the answer, a voice that may be the owner's pauses it (cs-audio
//!   `hold_output`) until its utterance ends, the app's own echo leaves it
//!   alone and is never shown as "ignored" ([`echo_dropped`]).
//! - Timing first: while the app plays and for its echo tail, a sound is
//!   presumed to be its echo; the owner's voice must be proven at the full
//!   bar of its length, raised when the playback is loud in the microphone
//!   ([`capture_level`]).
//! - The speaker model (and the speech-to-text model) are loaded when
//!   listening starts ([`warm_models`]).
//! - The assistant speaking with a clone of the owner's own voice turns the
//!   gate off by itself ([`schedule_clone_check`]).
//! - Without the speaker model installed (CAM++, 30 MB, offered by the
//!   enrolment and the Models screen through the shared install slot), or
//!   without a print, the gate is off and nothing here changes what the app
//!   does. A print enrolled before the model was installed is computed from
//!   the kept phrases as soon as it is.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cs_agent::owner_gate::{
    Admission, CloneChange, CloneCheck, CloneKey, GateFacts, GateOffOffer, GateState, HoldOutcome,
    InterruptHold, LoudEcho, OverPlayback, OwnerGate, PlaybackJudgement, UnsureHint, VoiceScores,
    effective,
};
use cs_engine::speaker::{Policy, ProfileState, SpeakerProfile, Strictness, Verdict};
use cs_engine::zonos::audio::Mono;
use cs_server::owner::{
    Enrolled, InitStep, InstallProgress, ModelDownload, OwnerFacts, OwnerHost, ReadyVoice,
    ReadyVoices, SelfTest,
};
use cs_server::{ApiError, ApiResult};
use tauri::{AppHandle, Manager};

use crate::commands::{blocking, update_settings};
use crate::state::AppState;

/// How long the stage's presence shows an ignored voice.
const IGNORED_CUE: Duration = Duration::from_millis(900);

/// Managed by Tauri.
pub struct Owner {
    gate: Mutex<OwnerGate>,
    hold: Mutex<InterruptHold>,
    /// When to say that a short utterance could not be told the owner's.
    hint: Mutex<UnsureHint>,
    /// When the "ignored" line offers to turn the filter off.
    offer: Mutex<GateOffOffer>,
    clone: Mutex<CloneCheck>,
    enrolling: AtomicBool,
    /// The gate was on when last computed: what the listener thread reads.
    on: AtomicBool,
    cached: tokio::sync::Mutex<Option<ProfileState>>,
    ignored_until: Mutex<Option<Instant>>,
    checking: AtomicBool,
    /// How loud the app's playback is in the raw microphone.
    loud: Mutex<LoudEcho>,
    /// Owner-like speech over loud playback refused only by the loud rule.
    loud_refusals: AtomicU32,
    /// When speech was last dropped as another person's (not an unsure
    /// owner): a press while such speech goes on pauses rather than
    /// finishes, since what is heard is not the user's request.
    other_voice_at: Mutex<Option<Duration>>,
    clock: Instant,
}

impl Default for Owner {
    fn default() -> Self {
        Self {
            gate: Mutex::new(OwnerGate::new()),
            hold: Mutex::new(InterruptHold::default()),
            hint: Mutex::new(UnsureHint::default()),
            offer: Mutex::new(GateOffOffer::default()),
            clone: Mutex::new(CloneCheck::default()),
            enrolling: AtomicBool::new(false),
            on: AtomicBool::new(false),
            cached: tokio::sync::Mutex::new(None),
            ignored_until: Mutex::new(None),
            checking: AtomicBool::new(false),
            loud: Mutex::new(LoudEcho::default()),
            loud_refusals: AtomicU32::new(0),
            other_voice_at: Mutex::new(None),
            clock: Instant::now(),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a running gate needs for one utterance: the print, the user's
/// strictness and the model's rule (thresholds by length, global).
#[derive(Clone)]
pub struct Active {
    pub profile: SpeakerProfile,
    pub strictness: Strictness,
    pub policy: Policy,
}

impl Owner {
    fn now(&self) -> Duration {
        self.clock.elapsed()
    }

    /// Another person's speech was dropped within `within`.
    pub fn other_voice_within(&self, within: Duration) -> bool {
        lock(&self.other_voice_at).is_some_and(|at| self.now().saturating_sub(at) <= within)
    }

    /// The gate was on at the last look (cheap, for the listener thread).
    pub fn gate_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    /// The stage shows an ignored voice now.
    pub fn ignored_now(&self) -> bool {
        lock(&self.ignored_until).is_some_and(|t| Instant::now() < t)
    }
}

fn owner(app: &AppHandle) -> Option<tauri::State<'_, Owner>> {
    app.try_state::<Owner>()
}

async fn profile_state(app: &AppHandle) -> ProfileState {
    let Some(o) = owner(app) else {
        return ProfileState::Absent;
    };
    o.profile_state(app.state::<AppState>().engine.speaker())
        .await
}

/// The print or the model changed: read again.
pub async fn invalidate(app: &AppHandle) {
    if let Some(o) = owner(app) {
        o.invalidate().await;
    }
}

/// The gate's effective state now.
pub async fn gate_state(app: &AppHandle) -> GateState {
    let state = app.state::<AppState>();
    let setting = state.settings.lock().await.owner_voice_gate;
    match owner(app) {
        Some(o) => o.gate_state(state.engine.speaker(), setting).await,
        None => effective(&GateFacts {
            setting,
            profile: false,
            model: state.engine.speaker().available(),
            needs_reenrolment: false,
            assistant_voice_is_yours: false,
            enrolling: false,
        }),
    }
}

impl Owner {
    /// The owner's print as it can be used now, read once and kept until
    /// [`Owner::invalidate`] (a settings change, a print made or deleted,
    /// the model installed).
    async fn profile_state(
        &self,
        speaker: &Arc<cs_engine::speaker::SpeakerService>,
    ) -> ProfileState {
        let mut g = self.cached.lock().await;
        if let Some(s) = g.as_ref() {
            return s.clone();
        }
        let s = speaker.current().await;
        *g = Some(s.clone());
        s
    }

    async fn invalidate(&self) {
        *self.cached.lock().await = None;
        lock(&self.gate).forget();
    }

    /// The gate's effective state for the setting `setting`, and the flag
    /// the listener thread reads.
    async fn gate_state(
        &self,
        speaker: &Arc<cs_engine::speaker::SpeakerService>,
        setting: Option<bool>,
    ) -> GateState {
        let ps = self.profile_state(speaker).await;
        let g = effective(&GateFacts {
            setting,
            profile: ps.profile().is_some(),
            model: speaker.available(),
            needs_reenrolment: matches!(ps, ProfileState::NeedsReenrolment(_)),
            assistant_voice_is_yours: lock(&self.clone).current(),
            enrolling: self.enrolling.load(Ordering::SeqCst),
        });
        self.on.store(g.on(), Ordering::SeqCst);
        g
    }

    /// What one utterance is judged with while the gate runs: the print in
    /// use, the strictness and the model's rule; `None` while it is off.
    async fn active(
        &self,
        speaker: &Arc<cs_engine::speaker::SpeakerService>,
        setting: Option<bool>,
        strictness: Strictness,
    ) -> Option<Active> {
        if !self.gate_state(speaker, setting).await.on() {
            return None;
        }
        let ProfileState::Ready(profile) = self.profile_state(speaker).await else {
            return None;
        };
        let spec = speaker.spec()?;
        Some(Active {
            profile,
            strictness,
            policy: spec.policy,
        })
    }
}

/// What the settings show of the owner.
pub async fn settings_ctx(app: &AppHandle) -> crate::settings_doc::OwnerCtx {
    let ps = profile_state(app).await;
    let spec = app.state::<AppState>().engine.speaker().spec();
    crate::settings_doc::OwnerCtx {
        print: ps.profile().map(|p| crate::settings_doc::PrintCtx {
            created_ms: p.created_ms,
            model: p.model.as_ref().map(|m| {
                spec.filter(|s| s.id == m.id)
                    .map_or(m.id.clone(), |s| s.name.into())
            }),
        }),
        gate: Some(gate_state(app).await),
        assistant_print: match crate::voice_print::status(app) {
            crate::voice_print::PrintStatus::Recorded { created_ms } => Some(created_ms),
            _ => None,
        },
        assistant_print_pending: matches!(
            crate::voice_print::status(app),
            crate::voice_print::PrintStatus::Pending
        ),
    }
}

/// The gate runs: the print, its threshold with the user's strictness.
pub async fn active(app: &AppHandle) -> Option<Active> {
    let o = owner(app)?;
    let state = app.state::<AppState>();
    let (setting, strictness) = {
        let s = state.settings.lock().await;
        (s.owner_voice_gate, s.owner_strictness)
    };
    let a = o
        .active(state.engine.speaker(), setting, strictness)
        .await?;
    schedule_clone_check(app);
    Some(a)
}

/// What an utterance is scored against: the owner's profile (only while
/// the gate runs: with it off, who spoke decides nothing, so the owner is
/// not scored at all) and the assistant's voice print (when made).
#[derive(Clone, Default)]
pub struct Against {
    pub profile: Option<SpeakerProfile>,
    pub print: Option<Vec<f32>>,
    /// The voice of the clip the utterance overlaps (or the paused one).
    pub clip: Option<std::sync::Arc<Vec<f32>>>,
}

impl Against {
    pub fn any(&self) -> bool {
        self.profile.is_some() || self.print.is_some() || self.clip.is_some()
    }
}

/// What to score the next utterance against (cheap: cached state).
pub async fn against(app: &AppHandle, gate: Option<&Active>) -> Against {
    // With the gate off the profile is left out: a low owner score must
    // not lower the print's bar (`owner_gate::own_voice_without_gate`) nor
    // let the clip guard or a transport command look at identity.
    let profile = gate.map(|a| a.profile.clone());
    let print = if clone_conflict(app) {
        None
    } else {
        crate::voice_print::current(app).await.map(|p| p.embedding)
    };
    Against {
        profile,
        print,
        clip: None,
    }
}

/// One embedding of the utterance, scored against both (`None`s when too
/// short or the model failed).
pub async fn scores(
    app: &AppHandle,
    against: &Against,
    samples: Vec<f32>,
) -> cs_agent::owner_gate::VoiceScores {
    let mut out = cs_agent::owner_gate::VoiceScores::default();
    if !against.any()
        || (samples.len() as f32 / cs_engine::speaker::SAMPLE_RATE as f32)
            < cs_engine::speaker::MIN_EMBED_SECS
    {
        return out;
    }
    let mono = Mono {
        samples,
        rate: cs_engine::speaker::SAMPLE_RATE,
    };
    match app.state::<AppState>().engine.speaker().embed(mono).await {
        Ok(e) => {
            out.owner = against
                .profile
                .as_ref()
                .map(|p| cs_engine::speaker::cosine(&e, &p.mean));
            out.assistant = against
                .print
                .as_ref()
                .map(|p| cs_engine::speaker::cosine(&e, p));
            out.clip = against
                .clip
                .as_ref()
                .map(|c| cs_engine::speaker::cosine(&e, c));
        }
        Err(e) => log::warn!("voice check: the voice could not be scored: {e}"),
    }
    out
}

/// The app's sound plays now or ended within the echo tail.
pub fn sound_recent(app: &AppHandle) -> bool {
    let clips = &app.state::<AppState>().clips;
    clips.sounding_id().is_some()
        || clips
            .since_playback_end()
            .is_some_and(|d| d < cs_agent::owner_gate::ECHO_TAIL)
}

/// The assistant speaks with a clone of the owner (the print cannot tell
/// them apart).
pub fn clone_conflict(app: &AppHandle) -> bool {
    owner(app).is_some_and(|o| lock(&o.clone).current())
}

/// The utterance is the assistant's own echo, by its print (works without
/// a profile and with the gate off: then the owner's score is never a
/// condition, `owner_gate::own_voice_without_gate`). Logged, never the text.
pub fn is_own_voice(
    app: &AppHandle,
    s: &cs_agent::owner_gate::VoiceScores,
    voiced_secs: f32,
) -> bool {
    let Some(spec) = app.state::<AppState>().engine.speaker().spec() else {
        return false;
    };
    let rule = if owner(app).is_some_and(|o| o.gate_on()) {
        cs_agent::owner_gate::is_own_voice
    } else {
        cs_agent::owner_gate::own_voice_without_gate
    };
    let own = rule(
        s,
        voiced_secs,
        &spec.policy,
        sound_recent(app),
        clone_conflict(app),
    );
    if own {
        log::info!(
            "voice check: the assistant's own voice (print {:.2}, owner {}), {voiced_secs:.1} s voiced: dropped as echo",
            s.assistant.unwrap_or(f32::NAN),
            s.owner.map_or("-".into(), |o| format!("{o:.2}"))
        );
    }
    own
}

/// The verdict and the admission of one utterance (its text known), with
/// what follows: an answer under check stopped or released, an ignored
/// voice shown.
/// `expected`: the text is an answer the workflow step on screen expects,
/// matched in code (`Workflows::expects_spoken`): the lenient rule of
/// `OwnerGate::judge_explained`. A scoreless utterance while our sound may
/// be in the microphone gets no leniency (nothing tells it from the echo).
/// `over`: the utterance lay within the app's playback (or its echo tail):
/// judged by `owner_gate::judge_over_playback` (the echo was dropped before
/// by [`echo_dropped`]; here the owner, or owner-like and not proven).
/// `missing`: it could have been scored and no score came (the verifier
/// busy, failed or loading): with none of our sound in the microphone, the
/// gate is not applied to it, and it verifies nothing.
/// Returns the admission and whether the voice was proven the owner's at a
/// full bar (`Judgement::proves_owner`), which a spoken order loosening the
/// gate needs.
#[allow(clippy::too_many_arguments)]
pub fn admit(
    app: &AppHandle,
    a: &Active,
    score: Option<f32>,
    voiced_secs: f32,
    text: &str,
    name: &cs_agent::voice_commands::NameMatcher,
    lang: cs_agent::PromptLanguage,
    expected: bool,
    over: Option<PlaybackJudgement>,
    missing: bool,
) -> (Admission, bool) {
    let Some(o) = owner(app) else {
        return (Admission::Accept, false);
    };
    let recent_sound = sound_recent(app);
    let expected = expected && (score.is_some() || !recent_sound);
    let j = {
        let mut g = lock(&o.gate);
        match over {
            Some(pj) => g.over_playback(&pj, score, voiced_secs, &a.policy, o.now()),
            None if missing && !recent_sound => {
                g.open_without_score(voiced_secs, &a.policy, o.now())
            }
            None => g.judge_explained(
                score,
                voiced_secs,
                a.strictness,
                &a.policy,
                o.now(),
                expected,
            ),
        }
    };
    let verdict = j.verdict;
    let admission = OwnerGate::admit_over_playback(verdict, score, text, name, lang, over);
    let proven = admission == Admission::Accept && j.proves_owner();
    let levels = over.filter(|p| p.loud).map(|_| loud_levels(&o));
    log::info!(
        "owner gate: {j}{} → {admission:?}",
        levels.as_deref().unwrap_or_default()
    );
    if let Some(pj) = over
        && pj.by_loudness
        && admission != Admission::Accept
    {
        loud_refused(&o, levels.as_deref().unwrap_or_default());
    }
    if lock(&o.hint).on_admission(admission, o.now()) {
        // Two short utterances of a likely owner dropped in a row: said
        // once (at most once a minute), never in a loop.
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let lang = {
                let s = app.state::<AppState>().settings.lock().await.clone();
                cs_agent::PromptLanguage::from_code(&crate::assistant::language_of(&s))
            };
            let text = cs_agent::lang::say(lang, cs_agent::lang::Say::OwnerUnsure, &[]);
            log::info!("owner gate: two unsure drops in a row: the hint is said");
            crate::assistant::say_alone(&app, &text).await;
        });
    }
    let out = lock(&o.hold).on_admission(admission);
    apply_hold(app, out);
    if let Admission::Reject { unsure } = admission {
        if !unsure {
            *lock(&o.other_voice_at) = Some(o.now());
        }
        ignored(app);
        // Two drops for who spoke within a minute: the line offers to turn
        // the filter off (a click only, at most once a minute).
        let offer = lock(&o.offer).on_identity_drop(o.now());
        if offer {
            log::info!(
                "owner gate: two drops for who spoke within a minute: the line offers to turn the filter off"
            );
        }
        crate::ignored::report_offering(
            app,
            if unsure {
                crate::ignored::Reason::NotRecognised
            } else {
                crate::ignored::Reason::OtherVoice
            },
            Some(format!("{j}{}", levels.unwrap_or_default())),
            offer,
        );
    }
    (admission, proven)
}

/// The levels of loud playback, for a log line.
fn loud_levels(o: &Owner) -> String {
    let (peak, rms) = lock(&o.loud).levels_dbfs();
    format!("; loud playback in the microphone (peak {peak:.1} dBFS, RMS {rms:.1} dBFS)")
}

/// Owner-like speech refused only because the playback was loud: said in
/// the log once (then every tenth), so that a session where the loud rule
/// is what keeps the answer from interrupting itself shows it.
fn loud_refused(o: &Owner, levels: &str) {
    let n = o.loud_refusals.fetch_add(1, Ordering::SeqCst) + 1;
    if n == 1 || n.is_multiple_of(10) {
        log::info!(
            "owner gate: {n} utterance(s) over loud playback refused by the loud rule alone \
             (the normal bar would have passed them){levels}; the volume is not changed"
        );
    }
}

/// One raw capture chunk while the app plays (the listener thread).
pub fn capture_level(app: &AppHandle, playing: bool, peak: f32, rms: f32) {
    if let Some(o) = owner(app) {
        let now = o.now();
        lock(&o.loud).on_capture(now, playing, peak, rms);
    }
}

/// The app's playback is loud in the microphone now (or a moment ago).
pub fn loud_now(app: &AppHandle) -> bool {
    owner(app).is_some_and(|o| lock(&o.loud).loud(o.now()))
}

/// A sound over the app's playback, judged: timing first (presumed echo),
/// the owner proven at the full bar (raised when loud), the print as a
/// second signal.
pub fn judge_playback(
    app: &AppHandle,
    a: &Active,
    s: &VoiceScores,
    voiced_secs: f32,
) -> PlaybackJudgement {
    cs_agent::owner_gate::judge_over_playback(
        s,
        voiced_secs,
        a.strictness,
        &a.policy,
        loud_now(app),
        clone_conflict(app),
    )
}

/// The app's own echo (by its print, or a voice clearly not the owner's
/// over its playback): dropped without an "ignored" line (it is nothing
/// the user said), an answer under check goes on. One log line.
pub fn echo_dropped(app: &AppHandle, s: &VoiceScores, voiced_secs: f32, why: &str) {
    let loud = owner(app)
        .filter(|_| loud_now(app))
        .map(|o| loud_levels(&o))
        .unwrap_or_default();
    log::info!(
        "voice check: the app's own echo ({why}; owner {}, print {}, {voiced_secs:.1} s voiced{loud}): dropped quietly",
        s.owner.map_or("-".into(), |o| format!("{o:.2}")),
        s.assistant.map_or("-".into(), |a| format!("{a:.2}")),
    );
    if let Some(o) = owner(app) {
        let out = lock(&o.hold).on_admission(Admission::Reject { unsure: false });
        apply_hold(app, out);
    }
}

/// Loads the speaker model at once (CPU, 11 s in a debug build) and the
/// speech-to-text model once the greeting at launch has been said (or 10 s
/// at most), each on a blocking thread: the first utterance is then as
/// fast as the others. Once per process.
pub fn warm_models(app: &AppHandle) {
    static WARMED: AtomicBool = AtomicBool::new(false);
    if WARMED.swap(true, Ordering::SeqCst) {
        return;
    }
    let speaker_app = app.clone();
    tauri::async_runtime::spawn(async move {
        let sp = speaker_app.state::<AppState>().engine.speaker().clone();
        if !sp.available() || sp.is_loaded() {
            return;
        }
        let t = Instant::now();
        match sp.preload().await {
            Ok(()) => log::info!(
                "speaker model loaded at launch in {:.1} s",
                t.elapsed().as_secs_f64()
            ),
            Err(e) => log::warn!("speaker model: not loaded at launch: {e}"),
        }
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // After the greeting's path (its voice generated and said): the
        // speech-to-text model's load then costs it nothing.
        let start = Instant::now();
        tokio::time::sleep(Duration::from_millis(500)).await;
        while (crate::assistant::slot_busy(&app)
            || app.state::<AppState>().clips.playing().is_some())
            && start.elapsed() < Duration::from_secs(10)
        {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        match app.state::<AppState>().engine.preload_stt().await {
            Ok(Some(secs)) => log::info!("speech-to-text model loaded at launch in {secs:.2} s"),
            Ok(None) => {}
            Err(e) => log::warn!("speech-to-text model: not loaded at launch: {e}"),
        }
    });
}

/// Listening stopped (a press, hands-free off): the recent-verification
/// window stops running (`OwnerGate::pause`).
pub fn listening_paused(app: &AppHandle) {
    if let Some(o) = owner(app) {
        let now = o.now();
        lock(&o.gate).pause(now);
    }
}

/// Listening again: a pause of up to five minutes keeps the window, a
/// longer one forgets it (`OwnerGate::resume`).
pub fn listening_resumed(app: &AppHandle) {
    if let Some(o) = owner(app) {
        let now = o.now();
        lock(&o.gate).resume(now);
    }
}

/// A clip the user asked to hear starts (playback `id`): its voice, scored
/// against the owner's print in the background, tells the clip guard
/// whether voice identity can tell its echo from the user (a clone of the
/// owner, a take of their voice: it cannot). Its embedding is kept for
/// the transport commands said over it. Nothing without the speaker model;
/// without a print, only the embedding.
pub fn score_clip(app: &AppHandle, id: u64, clip: cs_audio::Clip) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let profile = profile_state(&app).await.ready().cloned();
        let state = app.state::<AppState>();
        let speaker = state.engine.speaker();
        let Some(spec) = speaker.spec() else { return };
        if !speaker.available() {
            return;
        }
        let mono = Mono {
            samples: clip.samples,
            rate: clip.sample_rate,
        };
        match speaker.embed_sample(mono).await {
            Ok(e) => {
                // Kept for a transport command said over it: matching the
                // clip's own voice is the clip talking (`clip_guard`).
                state.clips.set_voice(id, e.clone());
                let Some(profile) = profile else { return };
                let score = cs_engine::speaker::cosine(&e, &profile.mean);
                let like = cs_engine::speaker::is_owner_clone(score, &spec.policy);
                state.clips.set_owner_like(id, like);
                log::info!(
                    "playback {id}: the clip's voice scores {score:.2} against the owner's print ({})",
                    if like {
                        "the owner's voice: only timing tells its echo from the user"
                    } else {
                        "another voice"
                    }
                );
            }
            Err(e) => log::info!("playback {id}: the clip's voice was not scored: {e}"),
        }
    });
}

/// An utterance over a clip the user asked to hear: true when it is the
/// clip's echo (dropped: no answer, no request; the clip plays on). Logged
/// with why. See cs-agent `clip_guard`. `gate_on`: the voice filter runs;
/// off, only timing decides (`clip_guard::judge_by_timing`).
pub async fn clip_echo(
    app: &AppHandle,
    over: crate::clips::ClipOver,
    score: Option<f32>,
    voiced_secs: f32,
    gate_on: bool,
) -> bool {
    let state = app.state::<AppState>();
    if !gate_on {
        let v = cs_agent::clip_guard::judge_by_timing(over.overlap);
        log::info!(
            "clip guard: utterance over playback {} ({:?}, {voiced_secs:.1} s voiced, voice filter off): {v}",
            over.id,
            over.overlap,
        );
        return matches!(v, cs_agent::clip_guard::ClipVerdict::Echo(_));
    }
    let owner_like = state.clips.owner_like(over.id);
    // The utterance is the owner's at the full threshold of its length (no
    // recent or expected-answer tier: those are what an echo would pass).
    let verified = match (score, state.engine.speaker().spec()) {
        (Some(s), Some(spec)) => {
            let strictness = state.settings.lock().await.owner_strictness;
            cs_engine::speaker::decide(
                &cs_engine::speaker::Evidence {
                    score: Some(s),
                    speech_secs: voiced_secs,
                    recent: false,
                },
                strictness,
                &spec.policy,
            ) == Verdict::Owner
        }
        _ => false,
    };
    let v = cs_agent::clip_guard::judge(over.overlap, owner_like, verified);
    log::info!(
        "clip guard: utterance over playback {} ({:?}, {voiced_secs:.1} s voiced, owner score {}, clip owner-like {}): {v}",
        over.id,
        over.overlap,
        score.map_or("-".into(), |s| format!("{s:.2}")),
        owner_like.map_or("unknown", |l| if l { "yes" } else { "no" }),
    );
    matches!(v, cs_agent::clip_guard::ClipVerdict::Echo(_))
}

/// An utterance that was junk: a held answer goes on.
pub fn not_speech(app: &AppHandle) {
    if let Some(o) = owner(app) {
        let out = lock(&o.hold).on_admission(Admission::Reject { unsure: true });
        apply_hold(app, out);
    }
}

/// Someone else's voice was ignored: a quiet note (the cue and the reason
/// come from `ignored::report`).
fn ignored(app: &AppHandle) {
    crate::handsfree::note(
        app,
        crate::handsfree::NoteDto::NotOwner {
            at: crate::commands::now_ms(),
        },
    );
}

/// Something heard was not acted on: the stage's presence shows its brief
/// "ignored" cue (`ignored::report`).
pub fn cue_ignored(app: &AppHandle) {
    if let Some(o) = owner(app) {
        *lock(&o.ignored_until) = Some(Instant::now() + IGNORED_CUE);
    }
    crate::stage::refresh_presence(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(IGNORED_CUE).await;
        crate::stage::refresh_presence(&app);
    });
}

/// Confirmed speech over the answer while the gate runs: checked while the
/// answer plays on (nothing paused yet: see `owner_gate::InterruptHold`).
/// True when the caller must not interrupt now.
pub fn hold_for_owner(app: &AppHandle) -> bool {
    let Some(o) = owner(app) else { return false };
    if !o.gate_on() {
        return false;
    }
    if !lock(&o.hold).begin(o.now()) {
        return true;
    }
    log::debug!("owner gate: speech over the answer; checked while it plays");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let Some(o) = owner(&app) else { return };
            let (out, paused) = {
                let mut h = lock(&o.hold);
                let paused = h.paused();
                (h.tick(o.now()), paused)
            };
            match out {
                HoldOutcome::Wait => continue,
                HoldOutcome::Idle => return,
                other => {
                    if paused {
                        log::info!("owner gate: no decision in time; the answer goes on");
                    }
                    apply_hold(&app, other);
                    return;
                }
            }
        }
    });
    true
}

/// The owner's voice gate runs now (never waits).
pub fn gate_on(app: &AppHandle) -> bool {
    owner(app).is_some_and(|o| o.gate_on())
}

/// While a request is on its way (pieces held or a silent request sent),
/// the first half second of new speech is scored once: someone else's
/// neither holds the request nor sets it aside, the owner's (or a voice
/// that may be theirs) goes on as before (cs-agent `continuation`).
pub fn request_look(app: &AppHandle, samples: &[f32], voiced_secs: f32) {
    if !gate_on(app) {
        return;
    }
    let requests = &app.state::<crate::assistant::Assistant>().requests;
    let ready = voiced_secs >= cs_agent::owner_gate::EARLY_VERIFY_SECS;
    let Some(epoch) = requests.take_look(ready) else {
        return;
    };
    let (app, samples) = (app.clone(), samples.to_vec());
    tauri::async_runtime::spawn(async move {
        let started = Instant::now();
        let owner = match active(&app).await {
            Some(a) => {
                let ag = against(&app, Some(&a)).await;
                let sc = scores(&app, &ag, samples).await;
                let owner =
                    cs_agent::owner_gate::early_attribution(sc.owner, a.strictness, &a.policy);
                log::info!(
                    "owner gate: early look at speech while a request is on its way: {} (owner {}, {voiced_secs:.1} s voiced) in {:.2} s",
                    match owner {
                        Some(true) => "the owner",
                        Some(false) => "someone else",
                        None => "unsure",
                    },
                    sc.owner.map_or("-".into(), |s| format!("{s:.2}")),
                    started.elapsed().as_secs_f64()
                );
                owner
            }
            None => None,
        };
        let requests = &app.state::<crate::assistant::Assistant>().requests;
        if requests.speech_judged(epoch, owner) {
            log::info!(
                "hands-free: the owner went on speaking; the request in progress is set aside"
            );
        }
    });
}

/// The listener asks whether to look at the voice early (periodic while
/// speech continues over the answer). Returns `Some(skip_samples)` when a
/// look should start now.
pub fn take_early_look(app: &AppHandle, voiced_secs: f32) -> Option<usize> {
    let o = owner(app)?;
    let mut h = lock(&o.hold);
    h.take_early(voiced_secs).then(|| h.skip_samples())
}

/// An ongoing look at the voice over the answer, scored while the answer
/// plays or is paused: the owner stops it, a voice that may be the owner's
/// pauses it until confirmed or finished, an echo leaves it alone and skips
/// the echo-mixed prefix on the next re-check.
pub fn early_look(
    app: &AppHandle,
    samples: Vec<f32>,
    voiced_secs: f32,
    total_samples: usize,
    skipped_prefix: bool,
) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Some(a) = active(&app).await else {
            // The gate went off meanwhile: as without it.
            if let Some(o) = owner(&app) {
                let out = lock(&o.hold).on_verdict(Verdict::Owner);
                apply_hold(&app, out);
            }
            return;
        };
        let started = Instant::now();
        let slice_secs = samples.len() as f32 / 16_000.0;
        let eval_voiced = if skipped_prefix {
            slice_secs.min(voiced_secs)
        } else {
            voiced_secs
        };
        let was_paused = owner(&app).is_some_and(|o| lock(&o.hold).paused());
        let ag = against(&app, Some(&a)).await;
        let sc = scores(&app, &ag, samples).await;
        let Some(o) = owner(&app) else { return };
        // When the answer is already paused, the post-pause slice is clean
        // speech (no playback sound in it), so the loud-playback bar does not apply.
        let pj = cs_agent::owner_gate::judge_over_playback(
            &sc,
            eval_voiced,
            a.strictness,
            &a.policy,
            !was_paused && loud_now(&app),
            clone_conflict(&app),
        );
        if pj.what == OverPlayback::Owner {
            // A verification, as at the utterance's end.
            lock(&o.gate).over_playback(&pj, sc.owner, eval_voiced, &a.policy, o.now());
        }
        let level = if pj.loud {
            loud_levels(&o)
        } else {
            String::new()
        };
        log::info!(
            "owner gate: early look at the voice over the answer: {:?} (owner {}, print {}, bar {:.2}, {eval_voiced:.1} s voiced{level}) in {:.2} s",
            pj.what,
            sc.owner.map_or("-".into(), |s| format!("{s:.2}")),
            sc.assistant.map_or("-".into(), |s| format!("{s:.2}")),
            pj.bar,
            started.elapsed().as_secs_f64()
        );
        let out = lock(&o.hold).on_look_at(pj.what, o.now(), total_samples);
        apply_hold(&app, out);
    });
}

fn apply_hold(app: &AppHandle, out: HoldOutcome) {
    match out {
        HoldOutcome::Stop => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::assistant::interrupt_for_hands_free(&app).await;
                app.state::<AppState>().audio.hold_output(false);
            });
        }
        HoldOutcome::Pause => {
            app.state::<AppState>().audio.hold_output(true);
            log::info!(
                "owner gate: the voice over the answer may be the owner's; paused until it ends"
            );
        }
        HoldOutcome::Release => {
            app.state::<AppState>().audio.hold_output(false);
        }
        HoldOutcome::Wait | HoldOutcome::Idle => {}
    }
}

/// The answer ended or was stopped some other way: nothing stays held.
pub fn clear_hold(app: &AppHandle) {
    if let Some(o) = owner(app) {
        lock(&o.hold).clear();
    }
    app.state::<AppState>().audio.hold_output(false);
}

// ---------------------------------------------------------------- clone check

/// The assistant's voice, scored once against the print (per voice,
/// re-clone, print and model): a clone of the owner turns the gate off.
/// Ready-made voices (presets, the designed gallery) are nobody's: never a
/// conflict, nothing generated.
pub fn schedule_clone_check(app: &AppHandle) {
    let Some(o) = owner(app) else { return };
    if o.checking.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = clone_check(&app).await {
            log::warn!("owner gate: the assistant voice could not be checked: {e}");
        }
        if let Some(o) = owner(&app) {
            o.checking.store(false, Ordering::SeqCst);
        }
    });
}

async fn clone_check(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let ProfileState::Ready(profile) = profile_state(app).await else {
        if let Some(o) = owner(app) {
            report_clone(app, lock(&o.clone).reset());
        }
        return Ok(());
    };
    let Some(spec) = state.engine.speaker().spec() else {
        return Ok(());
    };
    let s = state.settings.lock().await.clone();
    let voices = state.engine.list_voices().await;
    let Some(voice) = crate::assistant::resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    )
    .cloned() else {
        return Ok(());
    };
    let Some(o) = owner(app) else { return Ok(()) };
    let nobody = matches!(
        voice.source,
        Some(cs_engine::ReferenceSource::Preset(_))
            | Some(cs_engine::ReferenceSource::Designed(_))
            | Some(cs_engine::ReferenceSource::Default(_))
    );
    // The assistant voice's print (made in the background when missing).
    let Some(print) = crate::voice_print::current(app).await else {
        return Ok(());
    };
    let key = CloneKey {
        voice_id: voice.id.clone(),
        voice_stamp: print.voice_stamp.clone(),
        profile_stamp: profile.created_ms,
        model: format!("{}@{}", spec.id, spec.revision),
    };
    if !lock(&o.clone).needs(&key) {
        return Ok(());
    }
    if nobody {
        let change = lock(&o.clone).set(key, false);
        report_clone(app, change);
        return Ok(());
    }
    let score = print.score(&profile.mean);
    let change = lock(&o.clone).record(key, score, &spec.policy);
    log::info!(
        "owner gate: the assistant voice scores {score:.2} against the owner's print ({change:?})"
    );
    report_clone(app, change);
    Ok(())
}

fn report_clone(app: &AppHandle, change: CloneChange) {
    let lang = cs_lang::Lang::from_code(
        &app.try_state::<crate::stage::StageHost>()
            .map(|h| h.stage.locale())
            .unwrap_or_default(),
    );
    let text = match change {
        CloneChange::Started => {
            log::warn!(
                "owner gate: the assistant speaks with the owner's own voice; the filter is off"
            );
            // Turned off by the user already: the state says "off" for
            // their own choice first, a toast about it would be noise.
            if app
                .state::<AppState>()
                .settings
                .try_lock()
                .is_ok_and(|s| s.owner_voice_gate == Some(false))
            {
                return refresh(app);
            }
            cs_lang::tr!(lang, owner::CLONE_OF_OWNER)
        }
        CloneChange::Ended => {
            log::info!(
                "owner gate: the assistant voice is no longer the owner's; the filter is back"
            );
            return refresh(app);
        }
        CloneChange::Same => return,
    };
    crate::stage::toast(app, cs_server::stage::Tone::Warning, &text);
    refresh(app);
}

/// Turns the owner's voice filter on or off through the settings' one apply
/// path (`owner.voiceGate`, user only), from `via` (logged): the settings
/// themselves log as "the settings".
pub async fn set_gate(app: &AppHandle, on: bool, via: &'static str) -> crate::error::Result<()> {
    let mut p = serde_json::Map::new();
    p.insert("owner.voiceGate".into(), serde_json::Value::Bool(on));
    let out = crate::settings_api::patch_via(app, p, cs_server::Actor::User, via).await?;
    if !out.applied {
        return Err(crate::error::Error::InvalidArgument(
            "the voice filter could not be changed".into(),
        ));
    }
    Ok(())
}

/// Spoken filter requests focus the user-only setting; no voice grants user rights.
pub async fn spoken_filter_on(
    app: &AppHandle,
    _lang: cs_lang::Lang,
    _request: &str,
) -> Option<String> {
    show_filter_setting(app).await
}

/// Even an owner-proven utterance must leave the change to a trusted click.
pub async fn spoken_filter_off(
    app: &AppHandle,
    _lang: cs_lang::Lang,
    _owner_proven: bool,
) -> Option<String> {
    show_filter_setting(app).await
}

async fn show_filter_setting(app: &AppHandle) -> Option<String> {
    let host = app.try_state::<crate::stage::StageHost>()?;
    let args =
        serde_json::Map::from_iter([("key".into(), serde_json::Value::from("owner.voiceGate"))]);
    host.workflows
        .start("settings", &args, cs_server::workflows::Origin::Voice)
        .await
        .ok()?
        .say
}

/// The action an "ignored" line offered, clicked (on the stage or in the
/// window): the filter off, and one line saying how to get it back.
pub async fn turn_off_from_notice(app: &AppHandle, via: &'static str) -> crate::error::Result<()> {
    set_gate(app, false, via).await?;
    let lang = cs_lang::Lang::from_code(
        &app.try_state::<crate::stage::StageHost>()
            .map(|h| h.stage.locale())
            .unwrap_or_default(),
    );
    crate::stage::toast(
        app,
        cs_server::stage::Tone::Info,
        &cs_lang::tr!(lang, owner::FILTER_OFF_DONE),
    );
    Ok(())
}

/// The window's "ignored" line offered to turn the filter off and the user
/// clicked it (`turnOffVoiceFilter` in api.ts).
#[tauri::command]
pub async fn turn_off_voice_filter(app: AppHandle) -> Result<(), String> {
    turn_off_from_notice(&app, "the window's ignored line")
        .await
        .map_err(|e| e.to_string())
}

/// One line at launch: the setting and the state it gives.
pub fn log_at_launch(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let setting = app
            .state::<AppState>()
            .settings
            .lock()
            .await
            .owner_voice_gate;
        let state = gate_state(&app).await;
        log::info!("owner gate at launch: setting {setting:?}, state {state:?}");
    });
}

/// The facts changed (settings, print, voice): the settings document
/// follows, and the clone check runs again if needed.
pub fn refresh(app: &AppHandle) {
    crate::voice_print::schedule(app);
    refresh_after_print(app);
}

/// [`refresh`] without making the print (called once it is made).
pub fn refresh_after_print(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        gate_state(&app).await;
        schedule_clone_check(&app);
        let doc = crate::settings_api::document(&app).await;
        crate::commands::emit(
            &app,
            crate::settings_api::EV_SETTINGS_CHANGED,
            crate::settings_api::SettingsChanged {
                document: doc,
                changed: vec!["owner.gateState".into()],
                by: cs_server::Actor::User,
            },
        );
    });
}

// ---------------------------------------------------------------- first run

/// The owner's steps of the first run, if any are left, once the brain is
/// chosen and no workflow holds the stage: the name, the assistant voice
/// (a fresh installation), the enrolment.
pub fn continue_init(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let flags = app.state::<AppState>().settings.lock().await.init;
        if !flags.owner_steps_due() {
            return;
        }
        let Some(h) = app.try_state::<crate::stage::StageHost>() else {
            return;
        };
        for _ in 0..50 {
            if !h.workflows.active().await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        // Two callers ask at the same moment (the brain choice ending, the
        // Assistant tab opening): the workflow that was waited for may have
        // been these very steps, answered meanwhile. Read again what is
        // left, and leave a workflow still running alone.
        if h.workflows.active().await {
            return;
        }
        let flags = app.state::<AppState>().settings.lock().await.init;
        if !flags.owner_steps_due() {
            return;
        }
        let mut args = serde_json::Map::new();
        args.insert("init".into(), (!flags.name || !flags.voice).into());
        args.insert("voice".into(), (!flags.voice).into());
        match h
            .workflows
            .start("owner_voice", &args, cs_server::workflows::Origin::Click)
            .await
        {
            Ok(_) => log::info!("first run: the owner's steps are shown"),
            Err(e) => log::info!("first run: the owner's steps wait ({})", e.message),
        }
    });
}

/// `continueInitialisation` in api.ts: the Assistant tab with a ready brain
/// shows the owner's first-run steps that are left (none: nothing).
#[tauri::command]
pub async fn continue_initialisation(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let ready = {
        let ctx = crate::settings_api::context(&app).await;
        let s = state.settings.lock().await.clone();
        crate::settings_doc::brain_ready(&s, &ctx)
    };
    let init = state.settings.lock().await.init;
    if ready && !init.brain && init.replay {
        // "Rejouer l'initialisation": the brain choice again, although a
        // brain is ready, as on a first run; the owner's steps follow it.
        crate::brains::start_init_setup(&app).await;
        return Ok(());
    }
    if ready && !init.brain {
        // A brain chosen before the flags existed, or outside the setup.
        update_settings(&state, |s| s.init.brain = true)
            .await
            .map_err(|e| e.to_string())?;
    }
    continue_init(&app);
    Ok(())
}

/// The replay asks the window to load again (it then shows the setup
/// wizard: `SettingsView::init_wizard`).
pub const EV_INIT_REPLAY: &str = "init://replay";

/// "Rejouer l'initialisation": the first-run flags only, then the first
/// run again as a new installation shows it: the window loads again and
/// shows the setup wizard (interface language, the models, "already
/// installed" for those present, the audio check), then the stage shows the
/// brain choice, the name, the assistant voice, its own print and the
/// enrolment. Models, voices, the print and every setting value stay; for a
/// real installation from scratch, the app is launched with `--first-run`.
pub async fn replay_init(app: &AppHandle) -> crate::error::Result<()> {
    update_settings(&app.state::<AppState>(), replay_flags).await?;
    log::info!("first run: replayed (flags cleared, the setup wizard comes first)");
    if let Some(h) = app.try_state::<crate::stage::StageHost>()
        && let Some(s) = h.workflows.status().await
    {
        let _ = h.workflows.cancel(s["workflow_id"].as_str()).await;
    }
    crate::commands::emit(app, EV_INIT_REPLAY, ());
    Ok(())
}

/// What the replay changes: the first-run flags, nothing else (the wizard
/// and the brain choice are asked again).
pub fn replay_flags(s: &mut crate::settings::Settings) {
    s.init = crate::settings::InitFlags {
        wizard: true,
        replay: true,
        ..Default::default()
    };
}

/// `finishSetupWizard` in api.ts: the setup wizard ended. After "Rejouer
/// l'initialisation" its flag is cleared, so that the Assistant tab goes on
/// with the brain choice; outside a replay, nothing.
#[tauri::command]
pub async fn finish_setup_wizard(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    if !state.settings.lock().await.init.wizard {
        return Ok(());
    }
    update_settings(&state, |s| s.init.wizard = false)
        .await
        .map_err(|e| e.to_string())
}

/// `markWizardVoiceChosen` in api.ts: the setup wizard's voice page chose
/// the assistant's voice (adopted and set by the UI through the ordinary
/// commands), so the stage's first-run voice step is not asked again
/// (`continue_init` passes `voice: false`). The assistant's own print still
/// follows it. "Rejouer l'initialisation" clears the flag.
#[tauri::command]
pub async fn mark_wizard_voice_chosen(app: AppHandle) -> Result<(), String> {
    update_settings(&app.state::<AppState>(), wizard_voice_chosen)
        .await
        .map_err(|e| e.to_string())
}

/// `listReadyVoices` in api.ts: the install page's voice choice. The
/// ready-made voices of the first-voice policy in use (ZONOS3-Mini's default
/// voices; Kokoro's presets after the install page fell back to it), listed
/// before the model is installed, and the one the assistant speaks with.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyVoicesDto {
    pub model: cs_engine::ModelId,
    pub model_name: String,
    /// Its model is installed: the voices can be heard and adopted.
    pub installed: bool,
    pub voices: Vec<ReadyVoiceDto>,
    /// The key of the assistant's voice when it is one of these.
    pub current_key: Option<String>,
    /// The voice chosen as the assistant's (the setting, not what an
    /// unset one falls back to), so that the install page reads it here
    /// and does not wait for the whole settings document.
    pub chosen: Option<crate::voices::Voice>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyVoiceDto {
    pub key: String,
    pub label: String,
    pub language: String,
    pub gender: Option<String>,
    pub credit: Option<String>,
    /// Set when the voice is usable with limits (Dutch): why, in English.
    pub limits: Option<String>,
    /// The voice's own licence (SPDX, or "unknown"), when declared.
    pub licence: Option<String>,
    /// The model's default voice for its language: preselected.
    pub is_default: bool,
}

/// `model`: one of the first-run candidates (the model the install page
/// will install), else the policy in use.
#[tauri::command]
pub async fn list_ready_voices(
    app: AppHandle,
    model: Option<cs_engine::ModelId>,
) -> Result<ReadyVoicesDto, String> {
    let state = app.state::<AppState>();
    let policy = match model.and_then(cs_engine::first_voice::for_model) {
        Some(p) => p,
        None => cs_engine::first_voice::active(&state.engine).await,
    };
    let s = state.settings.lock().await.clone();
    let voices = state.engine.list_voices().await;
    let current = crate::assistant::resolve_voice(
        s.assistant_voice_id.as_deref(),
        s.last_voice_id.as_deref(),
        &voices,
    )
    .cloned();
    let chosen = s
        .assistant_voice_id
        .as_deref()
        .and_then(|id| voices.iter().find(|v| v.id == id))
        .cloned()
        .map(crate::voices::Voice::from);
    let offered = policy.voices();
    let current_key = current.as_ref().and_then(|c| {
        offered
            .iter()
            .find(|v| policy.is(c, &v.key))
            .map(|v| v.key.clone())
    });
    Ok(ReadyVoicesDto {
        model: policy.model(),
        model_name: policy.model().display_name().to_string(),
        installed: state.engine.model_installed(policy.model()).await,
        voices: offered
            .into_iter()
            .map(|v| ReadyVoiceDto {
                key: v.key,
                label: v.label,
                language: v.language,
                gender: v.gender,
                credit: v.credit,
                limits: v.limits,
                licence: v.licence,
                is_default: v.default,
            })
            .collect(),
        current_key,
        chosen,
    })
}

/// `previewReadyVoice`: plays a ready-made voice's sample (generated the
/// first time, then cached).
#[tauri::command]
pub async fn preview_ready_voice(app: AppHandle, key: String) -> Result<u64, String> {
    preview_ready_voice_id(&app, &key)
        .await
        .map_err(|e| e.message)
}

/// Plays a ready-made voice's sample; the playback's id once it sounds.
async fn preview_ready_voice_id(app: &AppHandle, key: &str) -> ApiResult<u64> {
    play_ready_voice(app, key, None).await
}

/// Plays `line` said with a ready-made voice not adopted yet (the first
/// run's choice still open); the playback's id once it sounds.
pub(crate) async fn say_with_ready_voice(app: &AppHandle, key: &str, line: &str) -> ApiResult<u64> {
    play_ready_voice(app, key, Some(line)).await
}

/// Generates `line` with a ready-made voice ahead of [`say_with_ready_voice`]
/// (cached; nothing plays), so that it sounds at once when asked.
pub(crate) async fn prepare_ready_line(app: &AppHandle, key: &str, line: &str) -> ApiResult<()> {
    ready_voice_wav(app, key, Some(line)).await.map(|_| ())
}

async fn ready_voice_wav(
    app: &AppHandle,
    key: &str,
    line: Option<&str>,
) -> ApiResult<std::path::PathBuf> {
    let state = app.state::<AppState>();
    let policy = match cs_engine::first_voice::for_key(key) {
        Some(p) => p,
        None => cs_engine::first_voice::active(&state.engine).await,
    };
    match line {
        None => policy.preview(&state.engine, key).await,
        Some(l) => policy.say(&state.engine, key, l).await,
    }
    .map_err(failed)
}

async fn play_ready_voice(app: &AppHandle, key: &str, line: Option<&str>) -> ApiResult<u64> {
    let state = app.state::<AppState>();
    let wav = ready_voice_wav(app, key, line).await?;
    let clip = blocking(move || cs_audio::Clip::load_wav(&wav))
        .await
        .map_err(failed)?
        .map_err(failed)?;
    crate::commands::play_with_track(
        &state,
        app,
        clip,
        crate::clips::Source::Generated(String::new()),
        None,
    )
    .await
    .map_err(failed)
}

/// `adoptReadyVoice`: the ready-made voice becomes a voice of the user's
/// (once) and the assistant's. Resolves with its name.
#[tauri::command]
pub async fn adopt_ready_voice_command(app: AppHandle, key: String) -> Result<String, String> {
    adopt_ready_voice(&app, &key).await
}

/// One default voice's credit, for "Crédits des voix par défaut".
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultVoiceCredit {
    pub id: String,
    pub name: String,
    pub language: String,
    pub gender: String,
    pub licence: String,
    pub licence_url: String,
    pub attribution: String,
    pub url: String,
}

/// `defaultVoiceCredits`: every default voice shipped with the app, with
/// the credit its licence asks for (`default-voices/ATTRIBUTION.md`).
#[tauri::command]
pub fn default_voice_credits() -> Vec<DefaultVoiceCredit> {
    cs_engine::default_voices::all()
        .iter()
        .map(|v| DefaultVoiceCredit {
            id: v.id.clone(),
            name: v.name.clone(),
            language: v.language.clone(),
            gender: v.gender.clone(),
            licence: v.source.licence.clone(),
            licence_url: v.source.licence_url.clone(),
            attribution: v.source.attribution.clone(),
            url: v.source.url.clone(),
        })
        .collect()
}

/// What [`mark_wizard_voice_chosen`] changes: the voice step's flag only.
pub fn wizard_voice_chosen(s: &mut crate::settings::Settings) {
    s.init.voice = true;
}

/// `setAssistantDeclined` in api.ts: the setup wizard's last page answered
/// "Non, pas maintenant" (`true`), or the Assistant destination's "Configurer
/// l'assistant" was pressed (`false`). Declining also closes the microphone
/// the assistant may hold, so nothing listens for it.
#[tauri::command]
pub async fn set_assistant_declined(app: AppHandle, declined: bool) -> Result<(), String> {
    update_settings(&app.state::<AppState>(), |s| {
        s.init.assistant_declined = declined
    })
    .await
    .map_err(|e| e.to_string())?;
    if declined {
        crate::handsfree::stop(&app).await;
    }
    Ok(())
}

/// The skipped enrolment is offered once: true the first time asked.
pub async fn take_enrolment_offer(app: &AppHandle) -> bool {
    if !enrolment_offer_due(app).await {
        return false;
    }
    let state = app.state::<AppState>();
    update_settings(&state, |s| s.init.enrolment_offered = true)
        .await
        .is_ok()
}

/// Whether the next turn offers the enrolment ([`take_enrolment_offer`]).
async fn enrolment_offer_due(app: &AppHandle) -> bool {
    let i = app.state::<AppState>().settings.lock().await.init;
    i.enrolment_skipped && !i.enrolment_offered
}

// ---------------------------------------------------------------- host

/// What `owner_voice` and the tools reach.
pub struct AppOwner {
    pub app: AppHandle,
}

fn failed(e: impl std::fmt::Display) -> ApiError {
    ApiError::failed(e.to_string())
}

#[async_trait]
impl OwnerHost for AppOwner {
    async fn facts(&self) -> OwnerFacts {
        let name = self
            .app
            .state::<AppState>()
            .settings
            .lock()
            .await
            .owner_name
            .clone();
        let present = profile_state(&self.app).await.profile().is_some();
        let g = gate_state(&self.app).await;
        OwnerFacts {
            name,
            voice_profile: if present { "present" } else { "absent" }.into(),
            gate: if g.on() { "on" } else { "off" }.into(),
            gate_off_why: match g {
                GateState::On => None,
                GateState::Off(w) => serde_json::to_value(w)
                    .ok()
                    .and_then(|v| v.as_str().map(String::from)),
            },
        }
    }

    async fn set_name(&self, name: &str) -> ApiResult<()> {
        // The user confirmed it on the stage: theirs, as the settings say.
        crate::settings_api::patch_user(
            &self.app,
            crate::settings_api::one("owner.name", name.to_string()),
        )
        .await
        .map_err(failed)
    }

    async fn assistant_unnamed(&self) -> bool {
        self.app
            .state::<AppState>()
            .settings
            .lock()
            .await
            .assistant_name
            .is_empty()
    }

    async fn set_assistant_name(&self, name: &str) -> ApiResult<()> {
        // Typed or said on the stage's trusted step and confirmed there: the
        // user's change, validated by the setting's own rule.
        crate::settings_api::patch_user(
            &self.app,
            crate::settings_api::one("assistant.name", name.to_string()),
        )
        .await
        .map_err(failed)
    }

    async fn model_download(&self) -> Option<ModelDownload> {
        let sp = self.app.state::<AppState>().engine.speaker().clone();
        let spec = sp.spec()?;
        (!sp.installed()).then(|| ModelDownload {
            id: spec.id.into(),
            name: spec.name.into(),
            bytes: spec.download_bytes(),
            licence: spec.licence.into(),
        })
    }

    async fn install_model(&self, progress: InstallProgress) -> ApiResult<()> {
        install_speaker_model(&self.app, move |f| progress(f))
            .await
            .map_err(|e| match e {
                crate::error::Error::ModelInstallRunning | crate::error::Error::SetupRunning => {
                    ApiError::busy(e.to_string())
                }
                e => failed(e),
            })
    }

    async fn enrol(&self, name: &str, phrases: Vec<Mono>) -> ApiResult<Enrolled> {
        let sp = self.app.state::<AppState>().engine.speaker().clone();
        let p = sp.enrol(name, phrases).await.map_err(failed)?;
        invalidate(&self.app).await;
        refresh(&self.app);
        Ok(Enrolled {
            ready: !p.mean.is_empty(),
            weak_phrases: p.weak_phrases.len(),
        })
    }

    async fn self_test(&self, audio: Mono) -> ApiResult<Option<SelfTest>> {
        let state = self.app.state::<AppState>();
        let ProfileState::Ready(p) = profile_state(&self.app).await else {
            return Ok(None);
        };
        let Some(spec) = state.engine.speaker().spec() else {
            return Ok(None);
        };
        let strictness = state.settings.lock().await.owner_strictness;
        // A test sentence is a few seconds: the longest band's threshold.
        let secs = audio.samples.len() as f32 / audio.rate.max(1) as f32;
        let th = spec.policy.threshold(secs, strictness);
        let s = state
            .engine
            .speaker()
            .score(&p, audio)
            .await
            .map_err(failed)?;
        Ok(Some(SelfTest {
            recognised: s >= th,
            bar: (s / (2.0 * th)).clamp(0.0, 1.0),
        }))
    }

    async fn delete_print(&self) -> ApiResult<()> {
        delete_print(&self.app).await.map_err(failed)
    }

    async fn init_step(&self, step: InitStep, skipped: bool) {
        let r = update_settings(&self.app.state::<AppState>(), |s| match step {
            InitStep::Name => s.init.name = true,
            InitStep::Voice => s.init.voice = true,
            InitStep::Enrolment => {
                s.init.enrolment = true;
                s.init.enrolment_skipped = skipped;
                s.init.enrolment_offered = false;
            }
        })
        .await;
        if let Err(e) = r {
            log::warn!("first run: could not save a step: {e}");
        }
    }

    fn set_enrolling(&self, on: bool) {
        if let Some(o) = owner(&self.app) {
            o.enrolling.store(on, Ordering::SeqCst);
        }
        refresh(&self.app);
    }

    async fn memorise_assistant_voice(&self) -> ApiResult<bool> {
        crate::voice_print::ensure(&self.app, false)
            .await
            .map(|p| p.is_some())
            .map_err(ApiError::failed)
    }

    async fn ready_voices(&self, lang: cs_lang::Lang) -> ReadyVoices {
        let state = self.app.state::<AppState>();
        let policy = cs_engine::first_voice::active(&state.engine).await;
        let s = state.settings.lock().await.clone();
        let voices = state.engine.list_voices().await;
        if !state.engine.model_installed(policy.model()).await {
            return ReadyVoices::default();
        }
        let current = crate::assistant::resolve_voice(
            s.assistant_voice_id.as_deref(),
            s.last_voice_id.as_deref(),
            &voices,
        )
        .cloned();
        ReadyVoices {
            voices: policy
                .voices()
                .into_iter()
                .map(|v| ReadyVoice {
                    current: current.as_ref().is_some_and(|c| policy.is(c, &v.key)),
                    key: v.key,
                    label: v.label,
                    language: v.language,
                    gender: v.gender,
                    credit: v.credit,
                    limits: v.limits,
                })
                .collect(),
            note: policy.note(lang),
        }
    }

    async fn preview_ready_voice(&self, key: &str) -> ApiResult<()> {
        preview_ready_voice_id(&self.app, key).await.map(|_| ())
    }

    async fn adopt_ready_voice(&self, key: &str) -> ApiResult<String> {
        adopt_ready_voice(&self.app, key).await.map_err(failed)
    }
}

/// Downloads the speaker model (CAM++) in the install slot every model
/// shares (`busy` while another install or the setup runs), with its
/// progress on the stage and in the window; then the print is computed from
/// the kept phrases if one waits, and the gate's state follows.
pub async fn install_speaker_model(
    app: &AppHandle,
    progress: impl Fn(f32) + Send + Sync,
) -> crate::error::Result<()> {
    use crate::commands::{TaskGuard, is_running, unless_cancelled};
    use crate::error::Error;
    let state = app.state::<AppState>();
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    let sp = state.engine.speaker().clone();
    let Some(spec) = sp.spec() else {
        return Err(Error::Engine(cs_engine::EngineError::NoSpeakerModel));
    };
    if sp.installed() {
        return Ok(());
    }
    let (_guard, token) =
        TaskGuard::start(&state.model_install).ok_or(Error::ModelInstallRunning)?;
    let tracking = crate::installation::Tracking::start(app, &state, spec.id, spec.name);
    let cb = |p: cs_engine::models::DownloadProgress| {
        tracking.progress(Some(p.downloaded_bytes), Some(p.total_bytes), Some(&p.file));
        if p.total_bytes > 0 {
            progress(p.downloaded_bytes as f32 / p.total_bytes as f32);
        }
    };
    tracking.finish(unless_cancelled(sp.install(&cb, &token).await, &token))?;
    log::info!("speaker model {} installed", spec.id);
    speaker_model_installed(app).await;
    Ok(())
}

/// The speaker model was just installed (here or by the setup): a print
/// enrolled before it is computed now from the kept phrases, and the
/// gate's state follows.
pub async fn speaker_model_installed(app: &AppHandle) {
    invalidate(app).await;
    if let ProfileState::Ready(p) = profile_state(app).await {
        log::info!(
            "owner: the voice print is ready ({} phrases)",
            p.phrases.len()
        );
    }
    refresh(app);
}

/// Deletes the speaker model's files; the print and the phrases stay (the
/// gate waits for the model again).
pub async fn remove_speaker_model(app: &AppHandle) -> crate::error::Result<()> {
    use crate::commands::is_running;
    use crate::error::Error;
    let state = app.state::<AppState>();
    if is_running(&state.setup) {
        return Err(Error::SetupRunning);
    }
    if is_running(&state.model_install) {
        return Err(Error::ModelInstallRunning);
    }
    state.engine.speaker().remove().await?;
    log::info!("speaker model removed");
    invalidate(app).await;
    refresh(app);
    Ok(())
}

/// Deletes the print and the phrases; the gate goes off.
pub async fn delete_print(app: &AppHandle) -> cs_engine::Result<()> {
    let sp = app.state::<AppState>().engine.speaker().clone();
    sp.delete().await?;
    invalidate(app).await;
    if let Some(o) = owner(app) {
        lock(&o.clone).reset();
    }
    log::info!("owner: the voice print was deleted");
    refresh(app);
    Ok(())
}

/// A ready-made voice becomes the assistant's: added once as a voice,
/// then `assistant.voice` (the first-voice policy decides what it is).
pub async fn adopt_ready_voice(app: &AppHandle, key: &str) -> Result<String, String> {
    let state = app.state::<AppState>();
    let before = state.engine.list_voices().await.len();
    let policy = match cs_engine::first_voice::for_key(key) {
        Some(p) => p,
        None => cs_engine::first_voice::active(&state.engine).await,
    };
    let voice = policy
        .adopt(&state.engine, key)
        .await
        .map_err(|e| e.to_string())?;
    if state.engine.list_voices().await.len() != before {
        crate::commands::emit(app, crate::voice_deletion::EV_VOICES_CHANGED, ());
    }
    crate::settings_api::patch_user(
        app,
        crate::settings_api::one("assistant.voice", voice.id.clone()),
    )
    .await
    .map_err(|e| e.to_string())?;
    Ok(voice.name)
}

/// The owner's state for the prompt: the name, the print, the gate, and
/// the one-time offer of a skipped enrolment.
/// `take_offer`: a real turn offers the enrolment once and marks it
/// offered; the prompt cache's warm-up only looks, so its prompt is the
/// one the next turn sends.
pub async fn prompt(app: &AppHandle, lang: cs_agent::PromptLanguage, take_offer: bool) -> String {
    let name = app
        .state::<AppState>()
        .settings
        .lock()
        .await
        .owner_name
        .clone();
    let print = profile_state(app).await.profile().is_some();
    let on = gate_state(app).await.on();
    let offer = if take_offer {
        take_enrolment_offer(app).await
    } else {
        enrolment_offer_due(app).await
    };
    cs_agent::owner_prompt(lang, name.as_deref(), print, on, offer)
}

/// Shared with the stage host: an `Arc` for the workflow definitions.
pub fn host(app: &AppHandle) -> Arc<dyn OwnerHost> {
    Arc::new(AppOwner { app: app.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{InitFlags, Settings};

    /// The voice filter turned off then on again in the settings (the
    /// settings' path invalidates the owner's cache at each change): the
    /// stored print is read again and judged with at once, no restart and
    /// no new enrolment; off, nothing is judged and the print stays.
    #[tokio::test]
    async fn the_filter_off_then_on_runs_again_on_the_stored_print() {
        use cs_agent::owner_gate::OffWhy;
        use cs_engine::speaker::test_double::{self, alice, bob};
        let dir = tempfile::tempdir().unwrap();
        let sp = Arc::new(cs_engine::speaker::SpeakerService::with_registry(
            dir.path(),
            cs_engine::models::ModelStore::new(dir.path().join("models")),
            vec![&test_double::SPEC],
        ));
        let mono = |samples| Mono {
            samples,
            rate: cs_engine::speaker::SAMPLE_RATE,
        };
        let stored = sp
            .enrol("John", (1..=5).map(|i| mono(alice(5.0, i))).collect())
            .await
            .unwrap();
        let o = Owner::default();
        let b = Strictness::Balanced;
        // Never set: on once a print exists.
        assert_eq!(o.gate_state(&sp, None).await, GateState::On);
        assert!(o.gate_on());
        // Off in the settings.
        o.invalidate().await;
        assert_eq!(
            o.gate_state(&sp, Some(false)).await,
            GateState::Off(OffWhy::Disabled)
        );
        assert!(!o.gate_on());
        assert!(o.active(&sp, Some(false), b).await.is_none());
        assert_eq!(sp.load().await.as_ref(), Some(&stored), "the print is kept");
        // On again.
        o.invalidate().await;
        assert_eq!(o.gate_state(&sp, Some(true)).await, GateState::On);
        assert!(o.gate_on());
        let a = o.active(&sp, Some(true), b).await.expect("the gate runs");
        assert_eq!(
            a.profile.mean, stored.mean,
            "the stored print, not a new one"
        );
        assert_eq!(a.profile.created_ms, stored.created_ms);
        // And it judges with it: the owner passes, someone else does not.
        let policy = a.policy;
        let mut gate = OwnerGate::new();
        let own = sp.score(&a.profile, mono(alice(3.0, 42))).await.unwrap();
        let other = sp.score(&a.profile, mono(bob(3.0, 42))).await.unwrap();
        let j = gate.judge_explained(Some(own), 3.0, b, &policy, Duration::ZERO, false);
        assert_eq!(j.verdict, Verdict::Owner);
        assert!(j.proves_owner());
        let j = gate.judge_explained(Some(other), 3.0, b, &policy, Duration::ZERO, false);
        assert_ne!(j.verdict, Verdict::Owner);
    }

    /// The wizard's voice page marks the stage's voice step done, and only
    /// it: the name and the enrolment (with the assistant's own print) stay
    /// to do, and a replay asks again.
    #[test]
    fn the_wizard_voice_marks_only_the_voice_step() {
        let mut s = Settings::default();
        s.init.wizard = true;
        s.init.replay = true;
        wizard_voice_chosen(&mut s);
        assert_eq!(
            s.init,
            InitFlags {
                voice: true,
                wizard: true,
                replay: true,
                ..InitFlags::default()
            }
        );
        assert!(s.init.owner_pending());
        replay_flags(&mut s);
        assert!(!s.init.voice);
    }

    /// "Rejouer l'initialisation" touches the first-run flags and nothing
    /// else: every other value of the settings, the models, the voices and
    /// the print on disk stay (checked on a temporary data root).
    #[test]
    fn replay_touches_only_the_first_run_flags() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("settings.json");
        let mut s = Settings {
            owner_name: Some("John".into()),
            owner_voice_gate: Some(false),
            assistant_voice_id: Some("v1".into()),
            stt_model_id: Some("qwen3-asr".into()),
            ..Settings::default()
        };
        s.init = InitFlags {
            brain: true,
            name: true,
            voice: true,
            enrolment: true,
            enrolment_skipped: true,
            enrolment_offered: true,
            wizard: false,
            replay: false,
            assistant_declined: true,
        };
        crate::settings::save(&path, &s).unwrap();
        for f in [
            "models/whisper/ggml.bin",
            "voices/v1/voice.json",
            "owner/profile.json",
            "owner/enrolment/phrase-1.wav",
        ] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, f).unwrap();
        }
        let before: Vec<(String, Vec<u8>)> = walk(root)
            .into_iter()
            .filter(|(p, _)| !p.ends_with("settings.json"))
            .collect();
        let mut after = crate::settings::load(&path);
        replay_flags(&mut after);
        crate::settings::save(&path, &after).unwrap();
        let loaded = crate::settings::load(&path);
        // The flags cleared; the wizard and the brain choice asked again.
        assert_eq!(
            loaded.init,
            InitFlags {
                wizard: true,
                replay: true,
                ..InitFlags::default()
            }
        );
        assert_eq!(
            Settings {
                init: s.init,
                ..loaded
            },
            s
        );
        let now: Vec<(String, Vec<u8>)> = walk(root)
            .into_iter()
            .filter(|(p, _)| !p.ends_with("settings.json"))
            .collect();
        assert_eq!(before, now);
    }

    fn walk(root: &std::path::Path) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push((p.to_string_lossy().into_owned(), std::fs::read(&p).unwrap()));
                }
            }
        }
        out.sort();
        out
    }
}
