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

//! The reference being prepared for a new voice, as the in-app assistant
//! reaches it: what the New voice screens do through Tauri commands
//! (record a take, import a range of a video or a file, clean it, choose a
//! version, transcribe it, play it), behind one host trait so that the
//! tools and the stage's host-bound blocks share it.
//!
//! The rules stay in code, here and in the host: ranges of 3 to 20 s, a
//! take trimmed and cut at a pause, a video or file range kept whole.
//! Nothing here clones: the prepared reference becomes a voice only through
//! `request_voice_clone`, which the user approves (with consent) on the
//! stage or in the app window.
//!
//! The host keeps one reference at a time (the app's `reference` clip
//! slot, shared with the New voice screen).

use async_trait::async_trait;
use cs_engine::zonos::audio::Mono;
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use crate::studio::ApiResult;

/// A range imported from a video or a file: 3 to 20 s, kept whole.
pub const MIN_RANGE_SECS: f64 = 3.0;
pub const MAX_RANGE_SECS: f64 = 20.0;
/// A recorded take stops by itself after this long.
pub const MAX_TAKE_SECS: f32 = 30.0;
/// Less speech than this cannot be cloned.
pub const MIN_SPEECH_SECS: f64 = 3.0;

/// How the reference was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ReferenceKind {
    Recording,
    Video,
    File,
}

/// What the reference is now: the facts a model reads and tells the user.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ReferenceFacts {
    pub kind: ReferenceKind,
    /// Length of what will be cloned, in seconds.
    pub duration_secs: f64,
    /// Silence removed at both ends (recordings only).
    pub trimmed_secs: f64,
    /// Speech cut after the kept part (recordings longer than 10 s, cut at
    /// a pause).
    pub cut_secs: f64,
    /// A recording that stopped at the 30 s limit (its end may be cut).
    pub capped: bool,
    /// Too short to clone (under 3 s): record or choose again.
    pub too_short: bool,
    /// Once cleaned: the version in use, "original" or "cleaned".
    pub version: Option<String>,
    /// True when measured background noise (`cs_engine::note_quality`) warrants
    /// proposing denoising before cloning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noisy: bool,
    /// Estimated speech-to-noise ratio (dB) when measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr_db: Option<f32>,
    /// How a take ended (set by the stage's recorder), for the logs.
    #[serde(skip)]
    pub ended: Option<TakeEnded>,
}

/// A file the user named, read but not decoded.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ProbedFile {
    pub file_name: String,
    pub duration_secs: f64,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u16,
    /// A video file: only its sound is used.
    pub is_video: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct CleanedFacts {
    /// The cleaners that ran, in order.
    pub cleaners: Vec<String>,
    pub secs: f64,
    /// The reference now in use: the cleaned version.
    pub reference: ReferenceFacts,
}

/// Whether cleaning can run, and whether the user wants it by default.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct CleaningOffer {
    /// A cleaner is installed.
    pub available: bool,
    /// The user's setting "clean the reference" (on by default).
    pub enabled: bool,
}

/// What a host can play without a model round trip.
#[derive(Debug, Clone, PartialEq)]
pub enum HostClip {
    /// The reference being prepared, in the version in use.
    Reference,
    ReferenceOriginal,
    ReferenceCleaned,
    /// `[start, end]` of a file the host probed.
    FileRange {
        path: PathBuf,
        start: f64,
        end: f64,
    },
    /// A whole file the host registered, from its start (two minutes at
    /// most): a voice note being chosen. Not a selection, so not bound by
    /// the 20 s of [`HostClip::FileRange`].
    WholeFile {
        path: PathBuf,
    },
    /// The recording of a pending clone request (approval card).
    CloneRequest(String),
    /// The ready-made voice's sample prepared last
    /// (`WorkflowHost::design_preview`).
    Designed,
    /// A clip of the voices isolated last (`isolate_voices`).
    Isolation(crate::isolation::IsolationClip),
    /// A version of a file open in the audio editor (`audio_workbench`).
    Edited(crate::editing::EditClip),
    /// The voice message generated last (`send_voice_message`).
    VoiceMessage,
    /// A generated audio of the Generate list, by id (`generated_audio`).
    Generated(String),
}

/// How a playback ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayEnd {
    /// Its last sample reached the speaker.
    Finished,
    /// A Stop (or the app) stopped it.
    Stopped,
    /// Another playback replaced it.
    Cut,
    /// The output device failed.
    Failed,
}

/// A playback that started ([`ReferenceHost::play_tracked`]).
pub struct Played {
    /// The host's playback id (0: unknown).
    pub id: u64,
    /// Its length, when known.
    pub secs: Option<f64>,
    /// Resolves when it ends; `None`: the host does not report ends (the
    /// stage then ends the player after `secs`).
    pub ended: Option<tokio::sync::oneshot::Receiver<PlayEnd>>,
    /// Whether it is paused now (the user's pause, its place kept), as
    /// the host follows it; `None`: the host cannot pause.
    pub paused: Option<tokio::sync::watch::Receiver<bool>>,
}

impl Played {
    pub fn untracked() -> Self {
        Self {
            id: 0,
            secs: None,
            ended: None,
            paused: None,
        }
    }
}

/// How a take ends by itself: after the user has spoken and gone quiet.
/// Reading a script allows longer pauses mid-text than speaking freely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoEnd {
    Script,
    Free,
    /// One short sentence to read (the owner's voice enrolment): a few
    /// seconds of speech, a short pause ends it.
    Phrase,
    /// A voice message in the user's own voice: kept whole, up to
    /// [`MAX_MESSAGE_SECS`], into a slot of its own (never the reference).
    Message,
}

/// Longest take of a voice message in the user's own voice.
pub const MAX_MESSAGE_SECS: f32 = 300.0;

impl AutoEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Free => "free",
            Self::Phrase => "phrase",
            Self::Message => "message",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "script" => Some(Self::Script),
            "free" => Some(Self::Free),
            "phrase" => Some(Self::Phrase),
            "message" => Some(Self::Message),
            _ => None,
        }
    }

    /// Speech (seconds above the noise) before a pause may end the take:
    /// the scripts take 8 to 10 s to read, so a breath in the middle of
    /// one does not end it. A phrase with a known reading time scales it
    /// ([`TakeEnd::expecting`]).
    fn min_speech(self) -> f64 {
        match self {
            Self::Script => 5.0,
            Self::Free => 3.0,
            Self::Phrase => 1.5,
            // "I'm on my way" is a whole message.
            Self::Message => 1.0,
        }
    }

    /// Trailing silence that ends the take once enough was said. A phrase
    /// read aloud has comma pauses of 0.3 to 1 s.
    fn trailing(self) -> f64 {
        match self {
            Self::Script => 2.0,
            Self::Free => 1.5,
            Self::Phrase => 1.5,
            // A message has thinking pauses; the long pause still ends it.
            Self::Message => 2.5,
        }
    }

    /// Nothing heard this long after the start: the take is dropped. A
    /// phrase is read on screen first, so its reader starts later.
    fn no_speech(self) -> f64 {
        match self {
            Self::Script | Self::Free | Self::Message => TakeEnd::NO_SPEECH,
            Self::Phrase => TakeEnd::NO_SPEECH_PHRASE,
        }
    }
}

/// How a take ended, for the logs and the refusal messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeEnded {
    /// [`TakeEnd`] heard the user speak and go quiet.
    Auto,
    /// The Stop button (or a press).
    Stop,
    /// The take's length limit.
    Cap,
}

impl TakeEnded {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Stop => "stop button",
            Self::Cap => "cap",
        }
    }
}

/// What [`TakeEnd::feed`] concludes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakeState {
    Going,
    /// The user spoke and went quiet: stop and keep the take.
    Ended,
    /// Nothing said in [`TakeEnd::NO_SPEECH`]: stop, discard, ask again.
    NoSpeech,
}

/// The end of a take from the microphone's level frames (the take's own,
/// since the hands-free listener and its detector are suspended while a
/// recording has the microphone): a frame is speech when it is well above
/// the quietest level heard (the room) and above a floor; the take ends
/// after [`AutoEnd`]'s trailing silence once enough speech was heard, or
/// after [`TakeEnd::LONG_PAUSE`] whatever was said; with no speech at all
/// within [`TakeEnd::NO_SPEECH`] it gives up. The 30 s cap, the Stop button
/// and a press stay.
#[derive(Debug, Clone)]
pub struct TakeEnd {
    rules: AutoEnd,
    /// The reading time of the phrase, when known.
    expected: Option<f64>,
    floor_db: f32,
    last_t: Option<f64>,
    voiced: f64,
    first_voice: Option<f64>,
    last_voice: Option<f64>,
}

impl TakeEnd {
    /// A frame this far above the room's level is speech...
    const ABOVE_FLOOR_DB: f32 = 12.0;
    /// ...and never below this. (15 dB and -45 dBFS missed most of a voice
    /// read at -45 dBFS RMS on a MacBook: its 40 ms frames rarely passed.)
    const MIN_SPEECH_DB: f32 = -50.0;
    /// Voice heard this long: the user has started.
    const STARTED: f64 = 0.3;
    pub const LONG_PAUSE: f64 = 4.0;
    pub const NO_SPEECH: f64 = 8.0;
    pub const NO_SPEECH_PHRASE: f64 = 12.0;

    pub fn new(rules: AutoEnd) -> Self {
        Self {
            rules,
            expected: None,
            floor_db: 0.0,
            last_t: None,
            voiced: 0.0,
            first_voice: None,
            last_voice: None,
        }
    }

    /// A phrase expected to take `secs` to read: a pause ends it only once
    /// half its reading time was heard as voice and three quarters of it
    /// has passed since the first word, so a pause mid-sentence does not.
    pub fn expecting(mut self, secs: f64) -> Self {
        if secs.is_finite() && secs > 0.0 {
            self.expected = Some(secs);
        }
        self
    }

    fn min_speech(&self) -> f64 {
        match self.expected {
            Some(e) => (0.5 * e).clamp(self.rules.min_speech(), 4.0),
            None => self.rules.min_speech(),
        }
    }

    fn min_span(&self) -> f64 {
        self.expected.map_or(0.0, |e| 0.75 * e)
    }

    /// The level byte of a frame (as the presence's: -60 to 0 dBFS over
    /// 0 to 255) in dBFS.
    pub fn level_db(level: u8) -> f32 {
        -60.0 + f32::from(level) / 255.0 * 60.0
    }

    /// A frame at `t` seconds since the take started.
    pub fn feed(&mut self, t: f64, db: f32) -> TakeState {
        let dt = self.last_t.map(|l| (t - l).clamp(0.0, 0.1)).unwrap_or(0.0);
        if self.last_t.is_none() || db < self.floor_db {
            self.floor_db = db;
        }
        self.last_t = Some(t);
        let threshold = (self.floor_db + Self::ABOVE_FLOOR_DB).max(Self::MIN_SPEECH_DB);
        if db > threshold {
            self.voiced += dt;
            self.first_voice.get_or_insert(t);
            self.last_voice = Some(t);
        }
        let started = self.voiced >= Self::STARTED;
        match self.last_voice {
            Some(v) if started => {
                let quiet = t - v;
                let span = t - self.first_voice.unwrap_or(t);
                if (self.voiced >= self.min_speech()
                    && span >= self.min_span()
                    && quiet >= self.rules.trailing())
                    || quiet >= Self::LONG_PAUSE
                {
                    TakeState::Ended
                } else {
                    TakeState::Going
                }
            }
            _ if t >= self.rules.no_speech() => TakeState::NoSpeech,
            _ => TakeState::Going,
        }
    }
}

/// After a sound, the room still rings this long in the microphone.
pub const ECHO_GUARD: std::time::Duration = std::time::Duration::from_millis(700);

/// A take never contains the assistant's voice: how long to wait before it
/// may start (`None`: now). `playing`: a sound plays; `since_end`: time
/// since the last sound ended (`None`: none played yet).
pub fn take_wait(
    playing: bool,
    since_end: Option<std::time::Duration>,
) -> Option<std::time::Duration> {
    if playing {
        return Some(ECHO_GUARD);
    }
    match since_end {
        Some(s) if s < ECHO_GUARD => Some(ECHO_GUARD - s),
        _ => None,
    }
}

/// Spectrum frames of the microphone while a take records: 24 band bytes
/// and a level byte (as the presence's).
pub type FrameSink = Arc<dyn Fn([u8; 24], u8) + Send + Sync>;

/// The reference pipeline of the host.
#[async_trait]
pub trait ReferenceHost: Send + Sync + 'static {
    /// The language preselected for a new voice (the system's).
    async fn default_language(&self) -> String;
    async fn cleaning(&self) -> CleaningOffer;
    /// Records a take from the microphone into the reference, until `stop`
    /// or `max_secs`; returns it trimmed and cut like the New voice take.
    /// Hands-free listening is suspended meanwhile (a recording has the
    /// microphone). `busy` while something else records.
    async fn record_take(
        &self,
        max_secs: f32,
        stop: CancellationToken,
        frames: FrameSink,
    ) -> ApiResult<ReferenceFacts>;
    /// Downloads `[start, end]` of a YouTube video into the reference
    /// (checked: 3 to 20 s).
    /// Records a voice message in the user's own voice, until `stop` or
    /// `max_secs` ([`MAX_MESSAGE_SECS`] at most), into a slot of its own:
    /// whole, never trimmed nor cut, never the reference. The assistant is
    /// silent and deaf meanwhile, as for a take.
    async fn record_message(
        &self,
        _max_secs: f32,
        _stop: CancellationToken,
        _frames: FrameSink,
    ) -> ApiResult<ReferenceFacts> {
        Err(crate::studio::ApiError::unavailable(cs_lang::mt!(
            workflows::host::NO_PAGE
        )))
    }
    async fn import_video(&self, url: &str, start: f64, end: f64) -> ApiResult<ReferenceFacts>;
    /// [`ReferenceHost::import_video`], the audio downloaded again (the
    /// one stored kept until the new one is complete).
    async fn import_video_again(
        &self,
        url: &str,
        start: f64,
        end: f64,
    ) -> ApiResult<ReferenceFacts> {
        self.import_video(url, start, end).await
    }
    /// What the download memory holds for this video and range (`None`:
    /// nothing known here).
    async fn recall_video(
        &self,
        _url: &str,
        _start: f64,
        _end: f64,
    ) -> Option<cs_engine::downloads::VideoRecall> {
        None
    }
    async fn probe_file(&self, path: &std::path::Path) -> ApiResult<ProbedFile>;
    async fn import_file(
        &self,
        path: &std::path::Path,
        start: f64,
        end: f64,
    ) -> ApiResult<ReferenceFacts>;
    /// Plays on the speakers, replacing what was playing. Returns once it
    /// started.
    async fn play(&self, clip: HostClip) -> ApiResult<()>;
    /// [`ReferenceHost::play`], with the playback it started and how its
    /// end is heard: the stage's players follow it (playing from this
    /// return to `ended`, never by a guess). The default is untracked.
    async fn play_tracked(&self, clip: HostClip) -> ApiResult<Played> {
        self.play(clip).await.map(|()| Played::untracked())
    }
    /// [`ReferenceHost::play_tracked`], starting `start_secs` into the clip
    /// (a seek on an idle player). The default starts it from the start
    /// and moves it at once, which lets a few milliseconds of the start be
    /// heard; a host that can start further in overrides it.
    async fn play_tracked_at(&self, clip: HostClip, start_secs: f64) -> ApiResult<Played> {
        let played = self.play_tracked(clip).await?;
        if start_secs > 0.0 {
            self.seek_playing(start_secs).await;
        }
        Ok(played)
    }
    async fn stop_playing(&self);
    /// Moves the clip playing or paused now to `secs` into it (a paused
    /// one stays paused there); the assistant's own speech is never moved.
    /// Returns where it is now (clamped to the clip), `None` when nothing
    /// moved: no clip, or the host cannot seek.
    async fn seek_playing(&self, _secs: f64) -> Option<f64> {
        None
    }
    /// Pauses the clip playing now, its place kept (the assistant's own
    /// speech is never paused). False when nothing pauses: nothing plays,
    /// it is paused already, or the host cannot pause.
    async fn pause_playing(&self) -> bool {
        false
    }
    /// Resumes the paused clip where it was. False when none is paused.
    async fn resume_playing(&self) -> bool {
        false
    }
    async fn clean(&self) -> ApiResult<CleanedFacts>;
    /// `cleaned` or `original`.
    async fn choose_version(&self, cleaned: bool) -> ApiResult<ReferenceFacts>;
    /// What is said in the reference (exactly what would be cloned).
    async fn transcribe(&self, language: &str) -> ApiResult<String>;
    async fn reference(&self) -> Option<ReferenceFacts>;
    /// The reference as it will be cloned, for a clone request.
    async fn reference_audio(&self) -> ApiResult<Mono>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Frames every 40 ms over `secs`, speech where `speaking(t)`.
    fn run(rules: AutoEnd, secs: f64, speaking: impl Fn(f64) -> bool) -> (TakeState, f64) {
        let mut e = TakeEnd::new(rules);
        let mut t = 0.0;
        while t <= secs {
            let db = if speaking(t) { -20.0 } else { -55.0 };
            let s = e.feed(t, db);
            if s != TakeState::Going {
                return (s, t);
            }
            t += 0.04;
        }
        (TakeState::Going, t)
    }

    #[test]
    fn a_take_ends_after_trailing_silence() {
        // Free speech from 1 s to 6 s, then quiet: ends 1.5 s after.
        let (s, t) = run(AutoEnd::Free, 20.0, |t| (1.0..6.0).contains(&t));
        assert_eq!(s, TakeState::Ended);
        assert!((7.4..7.7).contains(&t), "{t}");
        // A script read with a 1.8 s breath at 4 s: not cut there; ends
        // 2 s after the last word.
        let (s, t) = run(AutoEnd::Script, 30.0, |t| {
            (0.5..4.0).contains(&t) || (5.8..10.0).contains(&t)
        });
        assert_eq!(s, TakeState::Ended);
        assert!((11.9..12.2).contains(&t), "{t}");
    }

    #[test]
    fn a_phrase_ends_soon_after_it_is_read() {
        let (s, t) = run(AutoEnd::Phrase, 20.0, |t| (0.5..3.5).contains(&t));
        assert_eq!(s, TakeState::Ended);
        assert!((4.9..5.2).contains(&t), "{t}");
        assert_eq!(AutoEnd::parse("phrase"), Some(AutoEnd::Phrase));
    }

    fn run_with(
        mut e: TakeEnd,
        secs: f64,
        speaking: impl Fn(f64) -> bool,
        voice_db: f32,
        room_db: f32,
    ) -> (TakeState, f64) {
        let mut t = 0.0;
        while t <= secs {
            let s = e.feed(t, if speaking(t) { voice_db } else { room_db });
            if s != TakeState::Going {
                return (s, t);
            }
            t += 0.04;
        }
        (TakeState::Going, t)
    }

    #[test]
    fn a_phrase_waits_for_a_late_reader_and_its_pauses() {
        let phrase = || TakeEnd::new(AutoEnd::Phrase).expecting(4.5);
        // Read on screen first: starts 10 s after Record, not dropped.
        let (s, t) = run_with(phrase(), 30.0, |t| (10.0..14.5).contains(&t), -38.0, -58.0);
        assert_eq!(s, TakeState::Ended);
        assert!((15.9..16.2).contains(&t), "{t}");
        // Nothing at all: dropped after 12 s.
        let (s, t) = run_with(phrase(), 30.0, |_| false, -38.0, -58.0);
        assert_eq!(s, TakeState::NoSpeech);
        assert!((11.9..12.1).contains(&t), "{t}");
        // A 1.8 s pause after the first words (1.5 s read): not the end; it
        // ends 1.5 s after the last word.
        let (s, t) = run_with(
            phrase(),
            30.0,
            |t| (0.8..2.3).contains(&t) || (4.1..7.0).contains(&t),
            -38.0,
            -58.0,
        );
        assert_eq!(s, TakeState::Ended);
        assert!((8.4..8.7).contains(&t), "{t}");
        // A quiet voice (-46 dBFS frames over a -60 dBFS room) is heard.
        let (s, t) = run_with(phrase(), 30.0, |t| (1.0..5.5).contains(&t), -46.0, -60.0);
        assert_eq!(s, TakeState::Ended);
        assert!((6.9..7.2).contains(&t), "{t}");
    }

    #[test]
    fn a_short_pause_does_not_end_it() {
        // 2 s said, then a 1.6 s pause, then more: under the minimum
        // speech, the pause is not the end.
        let (s, _) = run(AutoEnd::Free, 5.5, |t| {
            (0.5..2.5).contains(&t) || (4.1..5.5).contains(&t)
        });
        assert_eq!(s, TakeState::Going);
        // A long pause ends it whatever was said.
        let (s, t) = run(AutoEnd::Script, 20.0, |t| (0.5..2.0).contains(&t));
        assert_eq!(s, TakeState::Ended);
        assert!((5.9..6.2).contains(&t), "{t}");
    }

    #[test]
    fn nothing_said_gives_up_after_eight_seconds() {
        let (s, t) = run(AutoEnd::Free, 20.0, |_| false);
        assert_eq!(s, TakeState::NoSpeech);
        assert!((7.9..8.1).contains(&t), "{t}");
        // A noisy room is its own floor: steady noise is not speech.
        let mut e = TakeEnd::new(AutoEnd::Free);
        let mut last = TakeState::Going;
        for i in 0..250 {
            last = e.feed(f64::from(i) * 0.04, -38.0);
        }
        assert_eq!(last, TakeState::NoSpeech);
        assert_eq!(TakeEnd::level_db(0), -60.0);
        assert_eq!(TakeEnd::level_db(255), 0.0);
    }

    #[test]
    fn a_take_never_starts_over_a_sound() {
        let ms = Duration::from_millis;
        assert_eq!(take_wait(true, None), Some(ECHO_GUARD));
        assert_eq!(take_wait(true, Some(ms(5000))), Some(ECHO_GUARD));
        assert_eq!(take_wait(false, Some(ms(200))), Some(ms(500)));
        assert_eq!(take_wait(false, Some(ms(700))), None);
        assert_eq!(take_wait(false, None), None);
    }
}
