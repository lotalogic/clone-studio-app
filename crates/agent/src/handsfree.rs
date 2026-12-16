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

//! Turn-taking for the hands-free conversation: when the microphone may be
//! heard, what speech does to a turn in progress, and which few words only
//! stop the assistant. Pure logic over a clock the caller gives (tests use
//! fake time); the app feeds it the microphone's detector events.
//!
//! Voice interruption has three modes ([`Interruption`]):
//!
//! - **off**: half-duplex. The detector is deaf while a turn runs and while
//!   the app plays any sound (the assistant's answer, or a clip the user
//!   plays elsewhere), and for [`ECHO_TAIL`] after, so the room's
//!   reverberation of the last word is not heard as the user.
//! - **speakers**: the microphone's audio goes through the echo canceller
//!   (cs-audio `aec`), which removes what the app plays, so the detector
//!   always hears. Some echo remains, so while the app's sound may be in the
//!   microphone (playing, and [`ECHO_TAIL`] after) speech needs a stricter
//!   confirmation ([`OVER_ECHO`]) before it counts.
//! - **headphones**: the microphone cannot hear the speakers: always hears,
//!   normal confirmation, no echo canceller.
//!
//! In the last two, confirmed speech during a turn that has spoken or acted
//! interrupts it: the answer stops at once and the new utterance becomes
//! the next turn. Speech during a turn that is still silent (transcribing,
//! thinking, nothing said aloud, no tool called) is the user going on with
//! their request, in every mode: the request is set aside quietly and sent
//! again with the new words (`crate::continuation`). Speech is never queued
//! behind an answer.

use crate::PromptLanguage;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How long the app's sound may still be in the microphone after the last
/// sound it played: deaf that long (off), stricter that long (speakers).
pub const ECHO_TAIL: Duration = Duration::from_millis(300);

/// Extra room for loud playback and device latency, measured from the recorded
/// playback end on the capture clock. This tail only applies to actual playback.
pub const PLAYBACK_ECHO_TAIL: Duration = Duration::from_millis(700);

/// How long a pause ends an utterance, in words the user can choose from.
/// `HandsFreeResponsiveness` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Responsiveness {
    /// 0.5 s: answers sooner; a hesitation may cut a sentence.
    Quick,
    /// 0.7 s: the usual end-of-turn pause in conversation.
    #[default]
    Balanced,
    /// 1.1 s: for people who pause while thinking.
    Patient,
}

impl Responsiveness {
    pub fn trailing_silence_secs(self) -> f32 {
        match self {
            Self::Quick => 0.5,
            Self::Balanced => 0.7,
            Self::Patient => 1.1,
        }
    }
}

/// Whether, and how, the user can interrupt the assistant by speaking.
/// `HandsFreeInterruption` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Interruption {
    /// Half-duplex: the assistant cannot be interrupted by voice.
    Off,
    /// Loudspeakers: echo cancellation, stricter confirmation over the
    /// assistant's voice.
    #[default]
    Speakers,
    /// Headphones: no echo to cancel.
    Headphones,
}

impl Interruption {
    /// The microphone's audio needs the echo canceller.
    pub fn cancels_echo(self) -> bool {
        self == Self::Speakers
    }

    /// The detector hears while a turn runs (and speech interrupts it).
    pub fn barge_in(self) -> bool {
        self != Self::Off
    }
}

/// What confirms speech in the detector (cs-audio `VoiceDetector`, which
/// this crate cannot name): a frame at `start_threshold` opens a candidate,
/// and `min_speech_secs` of frames at `confirm_threshold` or more confirm it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Confirmation {
    pub start_threshold: f32,
    pub confirm_threshold: f32,
    pub min_speech_secs: f32,
}

/// At rest: the detector's own defaults (Silero's 0.5, its 0.35 hysteresis,
/// 250 ms of voice; see cs-audio `VadOptions`).
pub const NORMAL: Confirmation = Confirmation {
    start_threshold: 0.5,
    confirm_threshold: 0.35,
    min_speech_secs: 0.25,
};

/// Over the assistant's own voice on loudspeakers. What the echo canceller
/// leaves of it (the first second before AEC3 converges, the speaker's
/// distortion) can make Silero score a few frames as speech; real speech
/// over it scores high for long. Chosen on the offline simulation
/// (`echo_sim` in src-tauri, 36 simulated rooms): on 107 min of echo alone,
/// the normal confirmation interrupted once (during convergence), this one
/// and the stricter ones never; over double talk it confirmed 351 of 480
/// interruptions, median 0.43 s after the user's onset, against 338 and
/// 0.48 s for start 0.6 / 0.35 s, and 317 and 0.54 s for 0.7 / 0.4 s.
/// Raise these first if the assistant cuts itself off on a real laptop.
pub const OVER_ECHO: Confirmation = Confirmation {
    start_threshold: 0.5,
    confirm_threshold: 0.5,
    min_speech_secs: 0.3,
};

/// What the app is doing at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// Since any fixed origin (the caller's clock).
    pub now: Duration,
    /// A turn runs that the user would be talking over: it has said
    /// something aloud or called a tool (or it is a spoken notice). A turn
    /// still silent (transcribing, thinking) does not count: speech then
    /// continues the request ([`TurnState::Silent`]).
    pub turn_audible: bool,
    /// The app plays a sound.
    pub playing: bool,
}

/// Whether the microphone's audio counts now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ear {
    Hearing,
    /// Hearing, but the app's sound may be in the microphone: confirm
    /// speech with [`OVER_ECHO`].
    Guarded,
    /// Drop the audio and forget any utterance in progress.
    Deaf,
}

impl Ear {
    /// How the detector should confirm speech now (`Deaf`: irrelevant).
    pub fn confirmation(self) -> Confirmation {
        match self {
            Self::Guarded => OVER_ECHO,
            Self::Hearing | Self::Deaf => NORMAL,
        }
    }
}

/// The turn in progress, for what the user's speech does to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnState {
    /// No turn, no request on its way.
    Idle,
    /// A request on its way or running that has said nothing aloud and
    /// called no tool: transcribing, held for more speech, thinking.
    Silent,
    /// A turn that has spoken or acted, or a spoken notice.
    Audible,
}

/// What confirmed speech does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnSpeech {
    /// Nothing runs: listen to the end of the utterance.
    Listen,
    /// Barge-in: stop the turn in progress (its speech first), then listen.
    Interrupt,
    /// The user goes on with the request in progress, which has said and
    /// done nothing yet: set it aside quietly, and send it again with these
    /// words added (`crate::continuation`).
    Continue,
    /// The turn waits for this very speech (a question on the stage): its
    /// spoken question goes quiet, the turn goes on, then listen.
    Hush,
}

/// The half-duplex gate and the barge-in rule.
#[derive(Debug, Clone)]
pub struct TurnTaking {
    mode: Interruption,
    tail: Duration,
    /// Deaf (off) or guarded (speakers) until then, after the last busy
    /// moment.
    until: Option<Duration>,
}

impl TurnTaking {
    pub fn new(mode: Interruption) -> Self {
        Self {
            mode,
            tail: ECHO_TAIL,
            until: None,
        }
    }

    pub fn mode(&self) -> Interruption {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Interruption) {
        self.mode = mode;
    }

    /// Call for every chunk of audio, in time order.
    pub fn ear(&mut self, m: Moment) -> Ear {
        let (busy, quiet) = match self.mode {
            Interruption::Headphones => {
                self.until = None;
                return Ear::Hearing;
            }
            Interruption::Off => (m.turn_audible || m.playing, Ear::Deaf),
            // Only sound echoes: a turn that thinks is silent.
            Interruption::Speakers => (m.playing, Ear::Guarded),
        };
        if busy {
            self.until = Some(m.now + self.tail);
            return quiet;
        }
        match self.until {
            Some(t) if m.now < t => quiet,
            _ => {
                self.until = None;
                Ear::Hearing
            }
        }
    }

    /// Evaluate the captured chunk even when the listener processes it after
    /// playback has ended. In speaker mode, double talk needs a usable echo
    /// reference and an unsaturated microphone.
    pub fn ear_for_capture(&mut self, m: Moment, exposed: bool, echo_usable: bool) -> Ear {
        let ear = self.ear(m);
        match self.mode {
            Interruption::Off if exposed => Ear::Deaf,
            Interruption::Speakers if exposed || ear == Ear::Guarded => {
                if echo_usable {
                    Ear::Guarded
                } else {
                    Ear::Deaf
                }
            }
            _ => ear,
        }
    }

    /// The detector confirmed speech (only ever while not [`Ear::Deaf`]).
    /// Only the assistant's turn is interrupted; a clip the user plays is
    /// theirs to stop. A silent turn is continued in every mode: nothing is
    /// being said over, and half-duplex hears then too.
    pub fn on_speech(&self, turn: TurnState) -> OnSpeech {
        match turn {
            TurnState::Idle => OnSpeech::Listen,
            TurnState::Silent => OnSpeech::Continue,
            TurnState::Audible if self.mode.barge_in() => OnSpeech::Interrupt,
            TurnState::Audible => OnSpeech::Listen,
        }
    }

    /// The detector confirmed speech while the running turn waits for the
    /// user's spoken answer (the gate then counts no turn as running): the
    /// answer must not cancel the turn that asked, but it must not be
    /// talked over either, so with interruption on the question goes quiet.
    /// Half-duplex never hears over the assistant's sound in the first
    /// place.
    pub fn on_awaited_speech(&self) -> OnSpeech {
        if self.mode.barge_in() {
            OnSpeech::Hush
        } else {
            OnSpeech::Listen
        }
    }
}

/// "Arrête !", "Stop, stop.", "Tais-toi s'il te plaît": a stop command in
/// `lang` or English (`files/<code>/hands_free.toml`: the words that only
/// stop the assistant, said alone, repeated or with "please"; anything
/// longer is a request for the model).
pub fn is_stop_command(text: &str, lang: PromptLanguage) -> bool {
    let lex = cs_lang::lexicon(lang);
    let mut norm = cs_lang::fold(text);
    if let Some(rest) = lex.strip_end(cs_lang::lex::voice::POLITE, &norm) {
        norm = rest;
    }
    if norm.is_empty() {
        return false;
    }
    let is_stop = |s: &str| lex.is(cs_lang::lex::hands_free::STOP, s);
    if is_stop(&norm) {
        return true;
    }
    // "stop stop", "chut chut".
    let words: Vec<&str> = norm.split(' ').collect();
    words.len() <= 3 && words.iter().all(|w| is_stop(w))
}

/// "Attends", "une seconde", "hold on": words that cut an answer being
/// spoken (`files/<code>/hands_free.toml`, `barge_in`) without being an
/// order anywhere else, said alone, repeated, with "please" or mixed with
/// stop words. Unlike a stop word they do not cancel the turn when nothing
/// plays; the echo check takes them as an interruption even while the
/// canceller is weak, once they are not the answer's own words.
pub fn is_barge_in(text: &str, lang: PromptLanguage) -> bool {
    let lex = cs_lang::lexicon(lang);
    let mut norm = cs_lang::fold(text);
    if let Some(rest) = lex.strip_end(cs_lang::lex::voice::POLITE, &norm) {
        norm = rest;
    }
    if norm.is_empty() {
        return false;
    }
    let is_barge = |s: &str| lex.is(cs_lang::lex::hands_free::BARGE_IN, s);
    let is_stop = |s: &str| lex.is(cs_lang::lex::hands_free::STOP, s);
    if is_barge(&norm) {
        return true;
    }
    // "wait wait", "wait, stop".
    let words: Vec<&str> = norm.split(' ').collect();
    words.len() <= 3
        && words.iter().any(|w| is_barge(w))
        && words.iter().all(|w| is_barge(w) || is_stop(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, turn_audible: bool, playing: bool) -> Moment {
        Moment {
            now: Duration::from_millis(ms),
            turn_audible,
            playing,
        }
    }

    #[test]
    fn half_duplex_is_deaf_during_turns_and_sound_and_for_the_tail() {
        let mut t = TurnTaking::new(Interruption::Off);
        assert_eq!(t.ear(at(0, false, false)), Ear::Hearing);
        // A turn: thinking, then speaking.
        assert_eq!(t.ear(at(100, true, false)), Ear::Deaf);
        assert_eq!(t.ear(at(2000, true, true)), Ear::Deaf);
        assert_eq!(t.ear(at(4980, true, true)), Ear::Deaf);
        // The turn ended with its last sentence at 5000 ms; chunks come
        // every 20 ms.
        assert_eq!(t.ear(at(5000, false, false)), Ear::Deaf);
        assert_eq!(t.ear(at(4980 + 299, false, false)), Ear::Deaf);
        assert_eq!(t.ear(at(4980 + 300, false, false)), Ear::Hearing);
        // A clip played from another screen counts too.
        assert_eq!(t.ear(at(9000, false, true)), Ear::Deaf);
        assert_eq!(t.ear(at(9100, false, false)), Ear::Deaf);
        assert_eq!(t.ear(at(9400, false, false)), Ear::Hearing);
        // Never interrupts.
        assert_eq!(t.on_speech(TurnState::Audible), OnSpeech::Listen);
    }

    #[test]
    fn loud_or_unreferenced_playback_cannot_start_a_turn() {
        let quiet = at(5000, false, false);
        let mut off = TurnTaking::new(Interruption::Off);
        assert_eq!(off.ear_for_capture(quiet, true, true), Ear::Deaf);
        let mut speakers = TurnTaking::new(Interruption::Speakers);
        assert_eq!(speakers.ear_for_capture(quiet, true, false), Ear::Deaf);
        assert_eq!(speakers.ear_for_capture(quiet, true, true), Ear::Guarded);
        assert_eq!(speakers.ear_for_capture(quiet, false, false), Ear::Hearing);
        let mut headphones = TurnTaking::new(Interruption::Headphones);
        assert_eq!(headphones.ear_for_capture(quiet, true, false), Ear::Hearing);
    }

    #[test]
    fn headphones_always_hear_and_interrupt_turns_only() {
        let mut t = TurnTaking::new(Interruption::Headphones);
        assert_eq!(t.ear(at(0, true, true)), Ear::Hearing);
        assert_eq!(t.on_speech(TurnState::Audible), OnSpeech::Interrupt);
        assert_eq!(t.on_speech(TurnState::Idle), OnSpeech::Listen);
        // Turned off mid-answer: deaf again, with the tail.
        t.set_mode(Interruption::Off);
        assert_eq!(t.ear(at(10, true, true)), Ear::Deaf);
        assert_eq!(t.ear(at(20, false, false)), Ear::Deaf);
        assert_eq!(t.ear(at(320, false, false)), Ear::Hearing);
    }

    #[test]
    fn speakers_hear_through_the_echo_with_a_stricter_confirmation() {
        let mut t = TurnTaking::new(Interruption::Speakers);
        assert!(t.mode().cancels_echo());
        // Thinking makes no sound: normal confirmation, and it interrupts.
        assert_eq!(t.ear(at(0, true, false)), Ear::Hearing);
        assert_eq!(t.on_speech(TurnState::Audible), OnSpeech::Interrupt);
        // Speaking: guarded, and for the tail after the sound.
        assert_eq!(t.ear(at(1000, true, true)), Ear::Guarded);
        assert_eq!(t.ear(at(3000, true, true)), Ear::Guarded);
        assert_eq!(t.ear(at(3020, true, false)), Ear::Guarded);
        assert_eq!(t.ear(at(3299, false, false)), Ear::Guarded);
        assert_eq!(t.ear(at(3300, false, false)), Ear::Hearing);
        // A clip the user plays echoes too, but is not interrupted.
        assert_eq!(t.ear(at(5000, false, true)), Ear::Guarded);
        assert_eq!(t.on_speech(TurnState::Idle), OnSpeech::Listen);
        // Stricter means: higher thresholds, more voice.
        let (n, g) = (Ear::Hearing.confirmation(), Ear::Guarded.confirmation());
        assert!(g.start_threshold >= n.start_threshold);
        assert!(g.confirm_threshold > n.confirm_threshold);
        assert!(g.min_speech_secs > n.min_speech_secs);
        assert_eq!(Ear::Deaf.confirmation(), NORMAL);
    }

    #[test]
    fn a_silent_turn_is_continued_in_every_mode() {
        for mode in [
            Interruption::Off,
            Interruption::Speakers,
            Interruption::Headphones,
        ] {
            let mut t = TurnTaking::new(mode);
            assert_eq!(t.on_speech(TurnState::Silent), OnSpeech::Continue);
            assert_eq!(t.on_speech(TurnState::Idle), OnSpeech::Listen);
            // Thinking, nothing playing: half-duplex hears too.
            assert_eq!(t.ear(at(0, false, false)), Ear::Hearing, "{mode:?}");
        }
        assert_eq!(
            TurnTaking::new(Interruption::Off).on_speech(TurnState::Audible),
            OnSpeech::Listen
        );
    }

    #[test]
    fn an_awaited_answer_hushes_the_question_and_never_interrupts() {
        for mode in [Interruption::Speakers, Interruption::Headphones] {
            let t = TurnTaking::new(mode);
            assert_eq!(t.on_awaited_speech(), OnSpeech::Hush);
        }
        let t = TurnTaking::new(Interruption::Off);
        assert_eq!(t.on_awaited_speech(), OnSpeech::Listen);
    }

    #[test]
    fn interruption_modes_serialise_and_default_to_speakers() {
        assert_eq!(Interruption::default(), Interruption::Speakers);
        assert_eq!(
            serde_json::to_value([
                Interruption::Off,
                Interruption::Speakers,
                Interruption::Headphones
            ])
            .unwrap(),
            serde_json::json!(["off", "speakers", "headphones"])
        );
        assert!(!Interruption::Off.barge_in());
        assert!(Interruption::Headphones.barge_in() && !Interruption::Headphones.cancels_echo());
    }

    #[test]
    fn stop_commands() {
        #[allow(non_snake_case)]
        let (French, English) = (PromptLanguage::French, PromptLanguage::English);
        for s in [
            "Stop.",
            "Arrête !",
            "Arrête-toi.",
            "Tais-toi s'il te plaît.",
            "Annule",
            "Chut, chut.",
            "Stop stop",
            "Ça suffit !",
        ] {
            assert!(is_stop_command(s, French), "{s}");
        }
        for s in [
            "Stop!",
            "Stop it, please.",
            "Be quiet.",
            "Shut up",
            "Cancel.",
        ] {
            assert!(is_stop_command(s, English), "{s}");
        }
        for s in [
            "Arrête de parler de Bruce Willis et dis-moi l'heure.",
            "Stop la musique",
            "Merci",
            "Oui",
            "",
            "Annule la demande de clonage",
        ] {
            assert!(!is_stop_command(s, French), "{s}");
        }
        assert!(!is_stop_command("Silence is golden", English));
        assert!(is_stop_command("Stop", French));
    }

    #[test]
    fn responsiveness_levels() {
        assert_eq!(Responsiveness::default(), Responsiveness::Balanced);
        let all = [
            Responsiveness::Quick,
            Responsiveness::Balanced,
            Responsiveness::Patient,
        ];
        let secs: Vec<f32> = all.iter().map(|r| r.trailing_silence_secs()).collect();
        assert!(secs.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(
            serde_json::to_value(all).unwrap(),
            serde_json::json!(["quick", "balanced", "patient"])
        );
    }
}
