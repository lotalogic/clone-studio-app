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

//! Speech heard over the assistant's own answer on loudspeakers: pause the
//! answer, check whether the voice was the user's or the assistant's own
//! echo, then stop it or let it go on.
//!
//! The echo canceller leaves part of the assistant's voice in the
//! microphone at times (the first second of a playback before it has the
//! echo path again, a loud speaker it cannot model), and Silero then scores
//! the assistant's own first words as speech. Cutting the answer at once
//! made the assistant interrupt itself; worse, every cut playback was too
//! short for the canceller to converge, so the next one was cut too (seen
//! on 2026-11-25: five answers in 45 s cut within their first second, the
//! "interruptions" transcribed as "voilà" and "Tu veux peut-être", the
//! first words of the very sentences being played).
//!
//! So on loudspeakers, confirmed speech while the app's sound may be in the
//! microphone only *holds* the answer (its sound fades out at once, as a
//! cut would, the turn goes on); then, whichever comes first:
//!
//! - the voice goes on after our own sound is silent ([`SETTLE`], then
//!   [`GOES_ON_SECS`] more of voice): an echo cannot outlast its source, so
//!   it is the user: stop;
//! - the utterance ends and its transcript is compared with what was being
//!   said ([`own_echo`]): the assistant's own words go on, a stop word or
//!   other words stop it, no words (junk) go on;
//! - nothing comes in time ([`TRANSCRIPT_WAIT`], [`HOLD_MAX`]): stop (the
//!   user first, as before); the utterance was lost ([`LOST_AFTER`] with no
//!   voice and nothing delivered): go on.
//!
//! Pure logic over a clock the caller gives; the app holds the sound and
//! applies the outcome.

use std::time::Duration;

use crate::PromptLanguage;
use crate::handsfree::{is_barge_in, is_stop_command};

/// From the hold to the moment our own sound can no longer be in the
/// microphone: the fade (8 ms), the output latency (28 ms on the MacBook's
/// speakers, up to ~250 ms on Bluetooth) and the room's reverberation.
pub const SETTLE: Duration = Duration::from_millis(500);
/// Voiced seconds heard after [`SETTLE`] that only the user can have said.
pub const GOES_ON_SECS: f32 = 0.3;
/// No voice and no utterance for this long: the detector dropped it.
pub const LOST_AFTER: Duration = Duration::from_millis(1000);
/// From the utterance's end to its transcript: it usually takes 0.1 to
/// 0.3 s.
pub const TRANSCRIPT_WAIT: Duration = Duration::from_secs(2);
/// Voiced seconds of the utterance under check before it is compared with
/// the assistant's voice print (the trial's shortest reliable band is
/// 0.8 s; a second leaves room for the onset).
pub const PRINT_LOOK_SECS: f32 = 1.0;
/// A hold never lasts longer than this.
pub const HOLD_MAX: Duration = Duration::from_secs(8);
/// Words of the sentence beyond the point where it was held that still
/// count as possibly heard (the timing of words is estimated).
pub const MARGIN_WORDS: usize = 2;
/// Below this echo return loss enhancement the canceller leaves much of our
/// own sound in the microphone (a converged one on loudspeakers gives
/// 15 to 25 dB; it starts near 0 dB): the evidence of an interruption must
/// then be stronger.
pub const WEAK_ERLE_DB: f32 = 12.0;
/// [`GOES_ON_SECS`] with a weak canceller: the room's reverberation and the
/// residual echo can carry 0.3 s of voice past [`SETTLE`].
pub const GOES_ON_WEAK_SECS: f32 = 0.5;
/// With a weak canceller, a transcript of fewer words than this that is not
/// the answer's is not taken for the user: a residual echo transcribes as
/// one or two words of nothing (a stop word still stops).
pub const OTHER_WORDS_WEAK_MIN: usize = 2;

/// Why a hold ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Stop: voice went on after our sound was silent.
    VoiceWentOn,
    /// Stop: the transcript is not what was being said.
    OtherWords { matched: usize, words: usize },
    /// Stop: a stop word ("Stop.", "Arrête").
    StopWord,
    /// Stop: no transcript in time, or it failed.
    NoTranscript,
    /// Stop: held for [`HOLD_MAX`].
    TooLong,
    /// Go on: the transcript is the assistant's own words.
    OwnWords { matched: usize, words: usize },
    /// Go on: no words (noise, a breath, junk).
    NotSpeech,
    /// Go on: the utterance vanished before it was delivered.
    Lost,
    /// Go on: the voice is the assistant's own, by its voice print.
    OwnVoice,
    /// Go on: with a weak canceller, too few words to tell the user from a
    /// residual echo ([`OTHER_WORDS_WEAK_MIN`]).
    TooFewWords { words: usize },
}

/// What to do with the held answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Nothing held.
    Idle,
    /// Not decided yet.
    Wait,
    /// The user interrupted: the answer stops for good.
    Stop(Why),
    /// Echo or nothing: the answer goes on from where it was held.
    Release(Why),
}

/// The utterance under check, as transcribed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard<'a> {
    Words(&'a str),
    /// Judged junk: no words to act on.
    NotSpeech,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    /// The utterance is being heard.
    Listening {
        /// Its voiced seconds once our sound was silent.
        baseline: Option<f32>,
        quiet_since: Option<Duration>,
    },
    /// Delivered, its transcript awaited.
    Transcribing { since: Duration },
}

/// One hold at a time. The caller's clock is any monotonic origin.
#[derive(Debug, Clone, Default)]
pub struct EchoHold {
    since: Option<Duration>,
    phase: Option<Phase>,
    /// What the assistant may have been heard saying when it was held.
    spoken: Vec<String>,
    /// The voice was compared with the assistant's print (once per hold).
    print_looked: bool,
    /// The canceller was weak when the hold began (see [`WEAK_ERLE_DB`]).
    weak: bool,
}

impl EchoHold {
    /// Confirmed speech over the answer: hold it. `spoken`: the text that
    /// may be in the microphone (see [`spoken_prefix`]). False when a hold
    /// is already on.
    pub fn begin(&mut self, now: Duration, spoken: Vec<String>) -> bool {
        self.begin_with(now, spoken, None)
    }

    /// [`Self::begin`] knowing the canceller's echo return loss enhancement
    /// at that moment (`None`: unknown, taken as weak).
    pub fn begin_with(&mut self, now: Duration, spoken: Vec<String>, erle_db: Option<f32>) -> bool {
        if self.since.is_some() {
            return false;
        }
        self.weak = erle_db.is_none_or(|e| e < WEAK_ERLE_DB);
        self.since = Some(now);
        self.phase = Some(Phase::Listening {
            baseline: None,
            quiet_since: None,
        });
        self.spoken = spoken;
        self.print_looked = false;
        true
    }

    /// The voice under check may be compared with the assistant's print
    /// now: held, not compared yet, and [`PRINT_LOOK_SECS`] of it heard.
    pub fn take_print_look(&mut self, voiced: f32) -> bool {
        if self.since.is_some() && !self.print_looked && voiced >= PRINT_LOOK_SECS {
            self.print_looked = true;
            return true;
        }
        false
    }

    /// The print says the voice is the assistant's own: the answer goes on
    /// at once, without waiting for the transcript. Nothing when no hold.
    pub fn on_own_voice(&mut self) -> Step {
        if self.since.is_none() {
            return Step::Idle;
        }
        self.end(Step::Release(Why::OwnVoice))
    }

    pub fn active(&self) -> bool {
        self.since.is_some()
    }

    /// When the hold began.
    pub fn since(&self) -> Option<Duration> {
        self.since
    }

    fn end(&mut self, step: Step) -> Step {
        self.since = None;
        self.phase = None;
        self.spoken.clear();
        self.print_looked = false;
        step
    }

    /// Every chunk of audio: `voiced` is the utterance in progress's voiced
    /// seconds (`None` when none is confirmed), `voice` whether the
    /// detector hears voice at all.
    pub fn on_audio(&mut self, now: Duration, voiced: Option<f32>, voice: bool) -> Step {
        let Some(since) = self.since else {
            return Step::Idle;
        };
        let held = now.saturating_sub(since);
        if held >= HOLD_MAX {
            return self.end(Step::Stop(Why::TooLong));
        }
        match self.phase.as_mut() {
            Some(Phase::Listening {
                baseline,
                quiet_since,
            }) => {
                if held >= SETTLE {
                    let base = *baseline.get_or_insert(voiced.unwrap_or(0.0));
                    let goes_on = if self.weak {
                        GOES_ON_WEAK_SECS
                    } else {
                        GOES_ON_SECS
                    };
                    if voiced.is_some_and(|v| v - base >= goes_on - 1e-4) {
                        return self.end(Step::Stop(Why::VoiceWentOn));
                    }
                }
                if voice {
                    *quiet_since = None;
                } else {
                    let q = *quiet_since.get_or_insert(now);
                    if now.saturating_sub(q) >= LOST_AFTER {
                        return self.end(Step::Release(Why::Lost));
                    }
                }
                Step::Wait
            }
            Some(Phase::Transcribing { since }) => {
                if now.saturating_sub(*since) >= TRANSCRIPT_WAIT {
                    return self.end(Step::Stop(Why::NoTranscript));
                }
                Step::Wait
            }
            None => Step::Wait,
        }
    }

    /// The detector delivered an utterance: true when it is the one under
    /// check (its transcript decides).
    pub fn delivered(&mut self, now: Duration) -> bool {
        match self.phase {
            Some(Phase::Listening { .. }) => {
                self.phase = Some(Phase::Transcribing { since: now });
                true
            }
            _ => false,
        }
    }

    /// The transcript of the utterance under check.
    pub fn on_heard(&mut self, heard: Heard<'_>, lang: PromptLanguage) -> Step {
        if !matches!(self.phase, Some(Phase::Transcribing { .. })) {
            return Step::Idle;
        }
        let step = match heard {
            Heard::Failed => Step::Stop(Why::NoTranscript),
            Heard::NotSpeech => Step::Release(Why::NotSpeech),
            Heard::Words(t) if is_stop_command(t, lang) => Step::Stop(Why::StopWord),
            Heard::Words(t) => {
                let m = own_echo(t, &self.spoken);
                if m.echo {
                    Step::Release(Why::OwnWords {
                        matched: m.matched,
                        words: m.words,
                    })
                } else if is_barge_in(t, lang) {
                    Step::Stop(Why::StopWord)
                } else if self.weak && m.words < OTHER_WORDS_WEAK_MIN {
                    Step::Release(Why::TooFewWords { words: m.words })
                } else {
                    Step::Stop(Why::OtherWords {
                        matched: m.matched,
                        words: m.words,
                    })
                }
            }
        };
        self.end(step)
    }

    /// The answer ended or was stopped some other way.
    pub fn clear(&mut self) {
        self.end(Step::Idle);
    }
}

/// How much of a transcript is the assistant's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EchoMatch {
    /// The transcript's words found, in order, in what was said.
    pub matched: usize,
    pub words: usize,
    pub echo: bool,
}

fn words(t: &str) -> Vec<String> {
    cs_engine::stt::junk::normalise(t)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// One edit (substitution, insertion, deletion) at most.
fn within_one_edit(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (s, l) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if l.len() - s.len() > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < s.len() && j < l.len() {
        if s[i] == l[j] {
            i += 1;
            j += 1;
            continue;
        }
        edits += 1;
        if edits > 1 {
            return false;
        }
        if s.len() == l.len() {
            i += 1;
        }
        j += 1;
    }
    edits + (l.len() - j) + (s.len() - i) <= 1
}

/// The same word, as speech recognition may give it back from an echo: equal,
/// or for words of 4 letters or more one letter off or cut short.
fn same_word(heard: &str, said: &str) -> bool {
    if heard == said {
        return true;
    }
    let short = heard.chars().count().min(said.chars().count());
    short >= 4
        && (within_one_edit(heard, said) || said.starts_with(heard) || heard.starts_with(said))
}

/// Whether `heard` is the assistant's own voice saying (part of) `spoken`:
/// at least two thirds of its words found in order in `spoken`, and more
/// than one short word (a lone "oui" or "non" is the user's, even when the
/// sentence has it).
pub fn own_echo(heard: &str, spoken: &[String]) -> EchoMatch {
    let h = words(heard);
    let s: Vec<String> = spoken.iter().flat_map(|t| words(t)).collect();
    let mut matched = 0;
    let mut from = 0;
    for w in &h {
        if let Some(k) = s[from.min(s.len())..].iter().position(|x| same_word(w, x)) {
            matched += 1;
            from += k + 1;
        }
    }
    let n = h.len();
    let long_enough = n >= 2 || h.first().is_some_and(|w| w.chars().count() >= 4);
    EchoMatch {
        matched,
        words: n,
        echo: n > 0 && long_enough && matched * 3 >= n * 2,
    }
}

/// The part of a sentence that may have been heard after `played_secs` of
/// its `duration_secs`: the words up to there by an even pace, plus
/// [`MARGIN_WORDS`]. Words after the point where it was held were never
/// played, so they cannot be an echo.
pub fn spoken_prefix(text: &str, played_secs: f64, duration_secs: f64) -> String {
    let all: Vec<&str> = text.split_whitespace().collect();
    let fraction = if duration_secs > 0.0 {
        (played_secs / duration_secs).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let k = ((fraction * all.len() as f64).ceil() as usize + MARGIN_WORDS).min(all.len());
    all[..k].join(" ")
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_held_answer_resumes_at_once_on_its_own_voice_by_print() {
        let ms = Duration::from_millis;
        let mut h = EchoHold::default();
        assert_eq!(h.on_own_voice(), Step::Idle);
        assert!(h.begin(ms(0), vec!["Voilà ce que j'ai trouvé.".into()]));
        assert!(!h.take_print_look(0.5));
        assert!(h.take_print_look(1.0));
        assert!(!h.take_print_look(1.5), "once per hold");
        assert_eq!(h.on_own_voice(), Step::Release(Why::OwnVoice));
        assert!(!h.active());
        // No transcript is awaited afterwards.
        assert!(!h.delivered(ms(900)));
        // A new hold may look again.
        assert!(h.begin(ms(2000), Vec::new()));
        assert!(h.take_print_look(1.2));
    }

    use super::*;

    const FR: PromptLanguage = PromptLanguage::French;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn said(t: &str) -> Vec<String> {
        vec![t.to_string()]
    }

    /// The transcripts of the self-interruptions of 2026-11-25, against the
    /// sentence that was playing, held where it was cut.
    #[test]
    fn the_assistants_own_first_words_are_echo() {
        let s = spoken_prefix("Voilà Google Actualité.", 0.4, 1.6);
        assert!(own_echo("voilà", &said(&s)).echo, "{s}");
        let s = spoken_prefix(
            "Tu veux peut-être ouvrir un article de l'Humanité sur Google Actualité ? Je regarde.",
            1.0,
            5.0,
        );
        assert!(own_echo("Tu veux peut-être", &said(&s)).echo, "{s}");
        // Recognised a little off.
        assert!(own_echo("Tu veut peut être", &said(&s)).echo);
    }

    #[test]
    fn the_users_words_are_not_echo() {
        let s = said(&spoken_prefix(
            "Je n'ai pas bien compris, John. Tu veux dire quoi par « dans l'ambiguateur » ?",
            2.5,
            4.0,
        ));
        for t in [
            "Ouvre la page dans le navigateur.",
            "Non, attends.",
            "dans l'Humanité",
            "non",
            "oui",
        ] {
            assert!(!own_echo(t, &s).echo, "{t}");
        }
        // A lone short word the sentence has is still the user's.
        assert!(!own_echo("oui", &said("Oui John")).echo);
        // Words after the hold point were never played.
        let s = spoken_prefix(
            "Je regarde les nouvelles du jour sur le site du Monde.",
            0.5,
            4.0,
        );
        assert!(!own_echo("le site du Monde", &said(&s)).echo, "{s}");
        // Nothing said: nothing matches.
        assert!(!own_echo("voilà", &[]).echo);
        assert!(!own_echo("", &said("Voilà")).echo);
    }

    #[test]
    fn prefix_follows_the_playback() {
        assert_eq!(spoken_prefix("a b c d e f g h i j", 0.0, 2.0), "a b");
        assert_eq!(
            spoken_prefix("a b c d e f g h i j", 1.0, 2.0),
            "a b c d e f g"
        );
        assert_eq!(spoken_prefix("a b c", 9.0, 2.0), "a b c");
        assert_eq!(spoken_prefix("a b c", 1.0, 0.0), "a b c");
    }

    #[test]
    fn a_weak_canceller_needs_more_than_a_word_or_a_reverberation() {
        // Weak (8 dB): 0.4 s of voice past the settle is not enough, one
        // word that is not the answer's goes on, a stop word still stops.
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Voilà Google"), Some(8.0)));
        assert_eq!(h.on_audio(ms(1600), Some(0.3), true), Step::Wait);
        assert_eq!(h.on_audio(ms(1800), Some(0.7), true), Step::Wait);
        assert!(h.delivered(ms(2000)));
        assert_eq!(
            h.on_heard(Heard::Words("Bonjour."), FR),
            Step::Release(Why::TooFewWords { words: 1 })
        );
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Voilà Google"), None));
        assert!(h.delivered(ms(1200)));
        assert_eq!(
            h.on_heard(Heard::Words("Stop."), FR),
            Step::Stop(Why::StopWord)
        );
        // Weak, but 0.5 s past the settle, or two words of the user's: stop.
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Voilà Google"), Some(8.0)));
        assert_eq!(h.on_audio(ms(1600), Some(0.3), true), Step::Wait);
        assert_eq!(
            h.on_audio(ms(2000), Some(0.8), true),
            Step::Stop(Why::VoiceWentOn)
        );
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Voilà Google"), Some(8.0)));
        assert!(h.delivered(ms(1200)));
        assert!(matches!(
            h.on_heard(Heard::Words("Change de voix."), FR),
            Step::Stop(Why::OtherWords { .. })
        ));
        // Weak, one word, but a barge-in word that is not the answer's: stop.
        for heard in [
            "Attends.",
            "Attends, attends.",
            "Une seconde s'il te plaît.",
        ] {
            let mut h = EchoHold::default();
            assert!(h.begin_with(ms(1000), said("Voilà Google"), Some(8.0)));
            assert!(h.delivered(ms(1200)));
            assert_eq!(
                h.on_heard(Heard::Words(heard), FR),
                Step::Stop(Why::StopWord),
                "{heard}"
            );
        }
        // The same word when the answer says it is its own echo.
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Attends un peu"), Some(8.0)));
        assert!(h.delivered(ms(1200)));
        assert!(matches!(
            h.on_heard(Heard::Words("Attends."), FR),
            Step::Release(Why::OwnWords { .. })
        ));
        // Converged (20 dB): one word that is not the answer's stops, as
        // before, and 0.3 s past the settle is enough.
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Voilà Google"), Some(20.0)));
        assert!(h.delivered(ms(1200)));
        assert!(matches!(
            h.on_heard(Heard::Words("Bonjour."), FR),
            Step::Stop(Why::OtherWords { .. })
        ));
        let mut h = EchoHold::default();
        assert!(h.begin_with(ms(1000), said("Voilà Google"), Some(20.0)));
        assert_eq!(h.on_audio(ms(1600), Some(0.3), true), Step::Wait);
        assert_eq!(
            h.on_audio(ms(1800), Some(0.6), true),
            Step::Stop(Why::VoiceWentOn)
        );
    }

    fn held(spoken: &str) -> EchoHold {
        let mut h = EchoHold::default();
        // The rules measured before the weak-canceller ones: a converged
        // canceller.
        assert!(h.begin_with(ms(1000), said(spoken), Some(20.0)));
        assert!(!h.begin(ms(1010), said(spoken)), "one hold at a time");
        h
    }

    #[test]
    fn an_echo_transcript_resumes_the_answer() {
        let mut h = held("Voilà Google");
        // Echo: voice for a moment, then the trailing silence; delivered.
        assert_eq!(h.on_audio(ms(1100), Some(0.35), true), Step::Wait);
        assert_eq!(h.on_audio(ms(1600), Some(0.4), true), Step::Wait);
        assert_eq!(h.on_audio(ms(1700), Some(0.4), true), Step::Wait);
        assert!(h.delivered(ms(2000)));
        assert_eq!(h.on_audio(ms(2100), None, false), Step::Wait);
        assert_eq!(
            h.on_heard(Heard::Words("Voilà."), FR),
            Step::Release(Why::OwnWords {
                matched: 1,
                words: 1
            })
        );
        assert!(!h.active());
        // Decided: later events change nothing.
        assert_eq!(h.on_heard(Heard::Words("Stop"), FR), Step::Idle);
        assert_eq!(h.on_audio(ms(3000), None, false), Step::Idle);
        assert!(!h.delivered(ms(3000)));
    }

    #[test]
    fn other_words_or_a_stop_word_stop_it() {
        let mut h = held("Je n'ai pas bien compris");
        assert!(h.delivered(ms(1900)));
        assert_eq!(
            h.on_heard(Heard::Words("Ouvre la page dans le navigateur."), FR),
            Step::Stop(Why::OtherWords {
                matched: 0,
                words: 6
            })
        );
        let mut h = held("Stop, je m'arrête là");
        assert!(h.delivered(ms(1900)));
        // A stop word stops, even if the sentence had it.
        assert_eq!(
            h.on_heard(Heard::Words("Stop."), FR),
            Step::Stop(Why::StopWord)
        );
    }

    #[test]
    fn junk_goes_on_and_a_failed_transcript_stops() {
        let mut h = held("Voilà");
        assert!(h.delivered(ms(1900)));
        assert_eq!(
            h.on_heard(Heard::NotSpeech, FR),
            Step::Release(Why::NotSpeech)
        );
        let mut h = held("Voilà");
        assert!(h.delivered(ms(1900)));
        assert_eq!(h.on_heard(Heard::Failed, FR), Step::Stop(Why::NoTranscript));
    }

    #[test]
    fn no_transcript_in_time_stops_it() {
        let mut h = held("Voilà");
        assert!(h.delivered(ms(1900)));
        assert_eq!(h.on_audio(ms(3800), None, false), Step::Wait);
        assert_eq!(
            h.on_audio(ms(3900), None, false),
            Step::Stop(Why::NoTranscript)
        );
        // Too late: the answer was stopped already.
        assert_eq!(h.on_heard(Heard::Words("voilà"), FR), Step::Idle);
    }

    #[test]
    fn voice_after_our_sound_is_silent_is_the_user() {
        let mut h = held("Voilà Google Actualité");
        // Before the settle, any amount of voice may still be the echo.
        assert_eq!(h.on_audio(ms(1400), Some(0.8), true), Step::Wait);
        // At the settle: the baseline.
        assert_eq!(h.on_audio(ms(1500), Some(0.9), true), Step::Wait);
        assert_eq!(h.on_audio(ms(1700), Some(1.1), true), Step::Wait);
        assert_eq!(
            h.on_audio(ms(1800), Some(1.2), true),
            Step::Stop(Why::VoiceWentOn)
        );
        // Its utterance, delivered later, is an ordinary piece.
        assert!(!h.delivered(ms(2500)));
    }

    #[test]
    fn a_lost_utterance_lets_the_answer_go_on_and_holds_end() {
        let mut h = held("Voilà");
        assert_eq!(h.on_audio(ms(1100), None, false), Step::Wait);
        assert_eq!(h.on_audio(ms(2000), None, false), Step::Wait);
        assert_eq!(h.on_audio(ms(2100), None, false), Step::Release(Why::Lost));
        // Voice in between resets the wait.
        let mut h = held("Voilà");
        assert_eq!(h.on_audio(ms(1100), None, false), Step::Wait);
        assert_eq!(h.on_audio(ms(1900), None, true), Step::Wait);
        assert_eq!(h.on_audio(ms(2500), None, false), Step::Wait);
        assert_eq!(h.on_audio(ms(3400), None, false), Step::Wait);
        assert_eq!(h.on_audio(ms(3500), None, false), Step::Release(Why::Lost));
        // Never longer than the maximum.
        let mut h = held("Voilà");
        assert_eq!(h.on_audio(ms(8999), Some(0.1), true), Step::Wait);
        assert_eq!(
            h.on_audio(ms(9000), Some(0.1), true),
            Step::Stop(Why::TooLong)
        );
        // Cleared by the answer's end.
        let mut h = held("Voilà");
        h.clear();
        assert!(!h.active());
        assert!(h.begin(ms(5000), said("x")));
    }
}
