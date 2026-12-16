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

//! A clip the app plays at the user's request (a voice sample, a preview,
//! an isolated voice's excerpt, the reference, a generated audio) is not
//! the user speaking. Pure logic over times the caller gives (tests use
//! fake time); the app wires it (`src-tauri`: `clips.rs` keeps the clip's
//! span, `handsfree.rs` the utterance's, `assistant.rs` decides).
//!
//! On loudspeakers the echo canceller removes most of a clip, but not the
//! first half second of a playback (AGENTS.md, "the echo check"), and the
//! detector may confirm what is left as speech. An utterance that
//! overlaps a clip in time is then the clip's echo unless one of these
//! says it is the user:
//!
//! - **it outlasts the clip**: voice still heard [`OUTLAST`] after the clip
//!   stopped (an echo cannot outlast its source by more than the room's
//!   tail);
//! - **the voice is the owner's while the clip's is not**: scored against
//!   the owner's print at the full threshold of its length (no recent-tier
//!   leniency), and the clip's own voice scored under the clone threshold
//!   against that print.
//!
//! When the clip's voice is the owner's own (a clone of the user, a take of
//! their voice), voice identity cannot tell the echo from the user: timing
//! is the only discriminator, so only an utterance that outlasts the clip
//! counts. The same holds when the clip's voice is not known yet (scored
//! in the background when the clip starts) or there is no print at all.
//!
//! What this costs: a short word said over a clip ("suivant") is dropped.
//! The one exception is a **transport command** ([`judge_transport`]):
//! "stop", "pause", "reprends", the whole utterance, act on the playback
//! leniently, because they are harmless and reversible (a stopped clip is
//! played again with one press, a paused one resumes where it was) and the
//! owner's voice mixed with the clip's sound scores low against the print.

use std::time::Duration;

/// After a clip stops, an utterance that started within this long may still
/// be its echo (the same window as the assistant's own voice rule,
/// `owner_gate::ECHO_TAIL`).
pub const CLIP_TAIL: Duration = crate::owner_gate::ECHO_TAIL;
/// Voice heard this long after the clip stopped is not its echo (the
/// room's reverberation and the detector's frames end well before).
pub const OUTLAST: Duration = Duration::from_millis(600);

/// A clip's playback, on the caller's clock. `end`: `None` while it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClipSpan {
    pub start: Duration,
    pub end: Option<Duration>,
}

/// The utterance's voiced span (pre-roll and trailing silence left out),
/// on the same clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpeechSpan {
    pub start: Duration,
    pub end: Duration,
}

/// How an utterance sits against a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlap {
    /// Before the clip, or after its tail: the clip has nothing to do with it.
    Apart,
    /// During the clip or its tail, ended before [`OUTLAST`] past its end.
    Within,
    /// Started over the clip (or its tail) and went on past it.
    Outlasts,
}

/// Where `speech` sits against `clip`. A clip still playing when the
/// utterance ended is never outlasted.
pub fn overlap(speech: SpeechSpan, clip: ClipSpan) -> Overlap {
    if speech.end <= clip.start {
        return Overlap::Apart;
    }
    match clip.end {
        None => Overlap::Within,
        Some(end) if speech.start >= end + CLIP_TAIL => Overlap::Apart,
        Some(end) if speech.end >= end + OUTLAST => Overlap::Outlasts,
        Some(_) => Overlap::Within,
    }
}

/// What the clip guard concludes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipVerdict {
    /// Not over a clip: the usual path.
    Apart,
    /// The clip's echo: no answer, no request, the clip is not cut.
    Echo(EchoWhy),
    /// The user, over the clip: the usual path.
    User(UserWhy),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoWhy {
    /// The clip's voice is the owner's (or may be): only timing can tell.
    OwnerLikeClip,
    /// The utterance is not the owner's at the full threshold (or there is
    /// no print to tell).
    NotVerified,
    /// The voice filter is off: who spoke is not looked at, only timing.
    TimingOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserWhy {
    /// Voice went on after the clip stopped.
    Outlasts,
    /// The owner's voice over a clip of someone else's.
    OwnerOverOtherVoice,
}

impl std::fmt::Display for ClipVerdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Apart => write!(f, "not over a clip"),
            Self::Echo(EchoWhy::OwnerLikeClip) => write!(
                f,
                "the clip's echo (the clip's voice is or may be the owner's: timing only, and it did not outlast the clip)"
            ),
            Self::Echo(EchoWhy::NotVerified) => write!(
                f,
                "the clip's echo (within the clip, not the owner's voice at the full threshold)"
            ),
            Self::Echo(EchoWhy::TimingOnly) => write!(
                f,
                "the clip's echo (within the clip; the voice filter is off: timing only)"
            ),
            Self::User(UserWhy::Outlasts) => write!(f, "the user (voice went on after the clip)"),
            Self::User(UserWhy::OwnerOverOtherVoice) => {
                write!(
                    f,
                    "the user (the owner's voice over a clip of another voice)"
                )
            }
        }
    }
}

/// The verdict for an utterance at `overlap` with a clip.
/// `clip_owner_like`: the clip's voice scored at the clone threshold
/// against the owner's print (`None`: not known, or no print).
/// `owner_verified`: the utterance passed the owner's full threshold for
/// its length, without the recent or expected-answer tiers.
pub fn judge(overlap: Overlap, clip_owner_like: Option<bool>, owner_verified: bool) -> ClipVerdict {
    match overlap {
        Overlap::Apart => ClipVerdict::Apart,
        Overlap::Outlasts => ClipVerdict::User(UserWhy::Outlasts),
        Overlap::Within => match clip_owner_like {
            Some(false) if owner_verified => ClipVerdict::User(UserWhy::OwnerOverOtherVoice),
            Some(false) => ClipVerdict::Echo(EchoWhy::NotVerified),
            // The owner-voice conflict: the clip's echo would pass any
            // voice check, so only timing counts.
            Some(true) | None => ClipVerdict::Echo(EchoWhy::OwnerLikeClip),
        },
    }
}

/// [`judge`] with the voice filter off: the owner's score is not a reason
/// either way, so only timing decides (within the clip or its tail: its
/// echo; outlasting it: the user).
pub fn judge_by_timing(overlap: Overlap) -> ClipVerdict {
    match overlap {
        Overlap::Apart => ClipVerdict::Apart,
        Overlap::Outlasts => ClipVerdict::User(UserWhy::Outlasts),
        Overlap::Within => ClipVerdict::Echo(EchoWhy::TimingOnly),
    }
}

/// A transport command over a clip passes when the voice is not clearly
/// someone else's: the owner's score at least this, the recent tier of
/// CAM++'s policy (`Policy::recent_threshold`), which another voice reaches
/// at 0.5 s 2.8 to 3.8 % of the time in the speaker trial. Reasoned, not
/// measured in a room: the owner's "stop" said over a clip on loudspeakers
/// scored 0.25 (their voice mixed with the clip's residual echo), under
/// every band.
pub const TRANSPORT_OWNER_FLOOR: f32 = 0.25;

/// What the voice says about a transport command said over a clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransportEvidence {
    /// The utterance against the owner's print; `None`: no print, the gate
    /// off, or no score in time.
    pub owner: Option<f32>,
    /// The utterance matches the clip's own voice at the trial threshold of
    /// its length (`None`: the clip's voice is not known).
    pub clip_voice: Option<bool>,
    /// The clip's voice is the owner's (or may be): matching it says
    /// nothing, the owner's own "stop" would match it too.
    pub clip_owner_like: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportVerdict {
    /// Act on the playback.
    Act,
    /// The clip saying the word itself (its voice): the strict guard.
    ClipTalking,
    /// Clearly another voice: the strict guard.
    OtherVoice,
}

impl std::fmt::Display for TransportVerdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Act => "acted on the playback",
            Self::ClipTalking => "the clip's own voice: left to the clip guard",
            Self::OtherVoice => "not the owner's voice: left to the clip guard",
        })
    }
}

/// The lenient rule for a transport command over a clip: dropped only when
/// it is the clip's own voice (when that can tell: not for a clip of the
/// owner's voice) or clearly not the owner's. Without a print or with the
/// gate off (`owner` is `None`) the transcript alone decides; the
/// clip-voice check stays, since it is about the clip, not the owner (the
/// echo canceller rarely leaves a clean one-word transcript of the clip:
/// the second line of defence).
pub fn judge_transport(e: TransportEvidence) -> TransportVerdict {
    if e.clip_voice == Some(true) && !e.clip_owner_like {
        return TransportVerdict::ClipTalking;
    }
    match e.owner {
        // NaN is no score at all: never the owner's.
        Some(s) if s.is_nan() || s < TRANSPORT_OWNER_FLOOR => TransportVerdict::OtherVoice,
        _ => TransportVerdict::Act,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn speech(a: u64, b: u64) -> SpeechSpan {
        SpeechSpan {
            start: ms(a),
            end: ms(b),
        }
    }

    fn clip(a: u64, b: Option<u64>) -> ClipSpan {
        ClipSpan {
            start: ms(a),
            end: b.map(ms),
        }
    }

    #[test]
    fn where_an_utterance_sits_against_a_clip() {
        // The clip plays from 10 s to 13 s.
        let c = clip(10_000, Some(13_000));
        // Before it.
        assert_eq!(overlap(speech(8_000, 9_500), c), Overlap::Apart);
        // Its first second leaks through the canceller: within.
        assert_eq!(overlap(speech(10_100, 10_900), c), Overlap::Within);
        // In its tail.
        assert_eq!(overlap(speech(12_800, 13_400), c), Overlap::Within);
        assert_eq!(overlap(speech(13_200, 13_500), c), Overlap::Within);
        // Started over it, went on: the user.
        assert_eq!(overlap(speech(12_000, 14_000), c), Overlap::Outlasts);
        // After the tail: apart.
        assert_eq!(overlap(speech(14_600, 15_500), c), Overlap::Apart);
        // Still playing when the utterance ended: never outlasted.
        let playing = clip(10_000, None);
        assert_eq!(overlap(speech(10_500, 30_000), playing), Overlap::Within);
    }

    #[test]
    fn speech_over_a_clip_is_its_echo_unless_it_is_clearly_the_user() {
        use ClipVerdict::*;
        // A clip of someone else's voice (the isolated voice of a film).
        assert_eq!(
            judge(Overlap::Within, Some(false), false),
            Echo(EchoWhy::NotVerified)
        );
        assert_eq!(
            judge(Overlap::Within, Some(false), true),
            User(UserWhy::OwnerOverOtherVoice)
        );
        // Outlasting it: the user, whatever the voices.
        for owner_like in [Some(true), Some(false), None] {
            assert_eq!(
                judge(Overlap::Outlasts, owner_like, false),
                User(UserWhy::Outlasts)
            );
        }
        assert_eq!(judge(Overlap::Apart, Some(true), false), Apart);
    }

    /// The case that defeats voice identity: a clone of the owner played
    /// through the loudspeakers. Its echo scores as the owner, so the score
    /// is ignored and timing decides.
    #[test]
    fn a_clip_of_the_owners_own_voice_is_judged_by_timing_only() {
        let c = clip(0, Some(3_000));
        // The clone's first words leak: the owner's voice by the print.
        let leak = overlap(speech(200, 1_100), c);
        assert_eq!(
            judge(leak, Some(true), true),
            ClipVerdict::Echo(EchoWhy::OwnerLikeClip)
        );
        // Not scored yet (the clip just started): the same.
        assert_eq!(
            judge(leak, None, true),
            ClipVerdict::Echo(EchoWhy::OwnerLikeClip)
        );
        // The owner talks on after the clip: the user.
        let talk = overlap(speech(2_500, 4_200), c);
        assert_eq!(
            judge(talk, Some(true), true),
            ClipVerdict::User(UserWhy::Outlasts)
        );
    }

    #[test]
    fn with_the_voice_filter_off_only_timing_decides() {
        let c = clip(0, Some(3_000));
        assert_eq!(
            judge_by_timing(overlap(speech(200, 1_100), c)),
            ClipVerdict::Echo(EchoWhy::TimingOnly)
        );
        assert_eq!(
            judge_by_timing(overlap(speech(2_500, 4_200), c)),
            ClipVerdict::User(UserWhy::Outlasts)
        );
        assert_eq!(
            judge_by_timing(overlap(speech(5_000, 6_000), c)),
            ClipVerdict::Apart
        );
    }

    fn ev(
        owner: Option<f32>,
        clip_voice: Option<bool>,
        clip_owner_like: bool,
    ) -> TransportEvidence {
        TransportEvidence {
            owner,
            clip_voice,
            clip_owner_like,
        }
    }

    #[test]
    fn a_transport_command_over_a_clip_is_judged_leniently() {
        use TransportVerdict::*;
        // The case of the report: the owner's "stop" over a clip of another
        // voice, scoring 0.25 to 0.37: under every band, still acted on.
        for s in [0.25, 0.3, 0.36] {
            assert_eq!(judge_transport(ev(Some(s), Some(false), false)), Act);
        }
        // No score (too short, not in time), or no print / gate off.
        assert_eq!(judge_transport(ev(None, None, false)), Act);
        assert_eq!(judge_transport(ev(None, Some(false), false)), Act);
        // Clearly another voice.
        assert_eq!(judge_transport(ev(Some(0.08), None, false)), OtherVoice);
        assert_eq!(judge_transport(ev(Some(f32::NAN), None, false)), OtherVoice);
        // The clip saying "stop" itself.
        assert_eq!(
            judge_transport(ev(Some(0.3), Some(true), false)),
            ClipTalking
        );
        assert_eq!(judge_transport(ev(None, Some(true), false)), ClipTalking);
        // A clip of the owner's voice: matching it tells nothing.
        assert_eq!(judge_transport(ev(Some(0.6), Some(true), true)), Act);
    }
}
