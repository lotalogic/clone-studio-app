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

//! `owner_voice`: the owner's part of the first run, and the recording of
//! their voice print at any time ("enregistre ma voix", Assistant settings
//! → Ma voix → Refaire). `forget_owner_voice`: deleting the print, on a
//! trusted confirm.
//!
//! | step | answer | next |
//! |---|---|---|
//! | `owner-name` | text: "Comment vous appelez-vous ?" (typed, or said: "je m'appelle X", "X", matched in code). A name said (or relayed by the model) stays on the page, in the field, with "X, c'est bien ça ?" and Oui / Non, le corriger / Annuler; typed + Enter (or Oui) keeps it; Annuler (before a name: Plus tard) skips the name | `assistant-name` (first run, the assistant unnamed), `owner-voice-choice` (first run, with ready-made voices) or `owner-intro` |
//! | `assistant-name` | first run, only while the assistant has no name (there is no default one; the wizard asks it too): text, "Comment voulez-vous m'appeler ?" (typed, or said: "appelle-toi X", "X", matched in code), confirmed on the same page like the first name; Plus tard skips it (the assistant stays unnamed: no voice wake until named) | `owner-voice-choice` or `owner-intro` |
//! | `owner-voice-choice` | a ready-made voice: every one on offer (ZONOS3-Mini's default voices: a woman and a man per language; Kokoro's 54 after a fallback), the user's language first, the others in folded groups per language with their count; each with Listen (generated on demand, cached) and "Choisir cette voix"; the voice of the user's language preselected ("Continuer avec …") | `owner-assistant-print`, then `owner-intro` |
//! | `owner-intro` | start / later ("Plus tard": done, the gate stays off) | `owner-mic` or `owner-phrase` |
//! | `owner-mic` | a microphone, or keep | `owner-phrase` |
//! | `owner-phrase` ×6 (+2) | take (ends by itself once the phrase was read), checked against the phrase's reading time; "redo" goes back one phrase; after two refusals the next usable take is kept, or "skip" | next phrase; one or two more when the kept phrases hold too little speech; then `owner-install`/`owner-compute` |
//! | `owner-result` | test / redo / done | `owner-test` / `owner-intro` / end |
//! | `owner-test` | take | `owner-result` (with the outcome as a bar) |
//!
//! The takes go through the stage's recorder and the reference slot
//! (`ReferenceHost::record_take`, then `reference_audio`): the assistant is
//! silent and deaf meanwhile (the host's take rules). The slot is emptied
//! at the end. The phrases are written to cover varied sounds (vowels,
//! nasals, fricatives, plosives), 6 per language (plus 2 spare), about 5 s
//! each. The user's words are not transcribed: a print needs enough of the
//! voice, not the exact words, and a text match would refuse accents and
//! hesitations.

use super::{Ctx, Expect, Field, Input, ModelAnswer, Next, Opt, Step, Workflow, WorkflowDef};
use crate::audio_devices::{AudioDevice, DeviceKind, SwitchFor, Target};
use crate::owner::{InitStep, ModelDownload, OwnerHost, ReadyVoice, SelfTest};
use crate::reference::{AutoEnd, TakeEnded};
use crate::stage::protocol::Node;
use async_trait::async_trait;
use cs_engine::speaker::quality::{self, PhraseQuality, QualityIssue};
use cs_engine::zonos::audio::Mono;
use cs_lang::mt;
use cs_lang::{Lang, tr, trn};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// A second pass "a little further from the microphone" may be asked for
/// by the speaker trial; off until it says so.
pub const FAR_PASS: bool = false;
/// One phrase takes at most this long (the reader may start late, after
/// reading it on screen; the take ends by itself once it was read).
const PHRASE_MAX_SECS: f32 = 25.0;
/// Phrases read in an ordinary enrolment...
const PHRASES: usize = 6;
/// ...and asked for at most in addition when they hold too little speech.
const EXTRA_PHRASES: usize = 2;
/// Refusals of one phrase after which a usable take is kept, and the
/// phrase may be skipped.
const MAX_REFUSALS: u8 = 2;
const TEST_MAX_SECS: f32 = 10.0;

fn text(id: &str, s: impl Into<String>) -> Node {
    Node::trusted(id, "text").prop("text", s.into())
}

/// The phrases to read, per language (English for the others): six, then
/// two more asked only when the six together hold too little speech
/// ([`quality::MIN_TOTAL_SPEECH_SECS`]). Each takes about 5 s to read (60
/// to 75 letters): with 3 to 4 s phrases a refused take cost the user most
/// of a phrase's worth of speech, and the total came short.
pub fn phrases(language: &str) -> Vec<String> {
    use cs_lang::texts::owner_voice::phrases as p;
    let lang = Lang::from_code(language);
    [p::P1, p::P2, p::P3, p::P4, p::P5, p::P6, p::P7, p::P8]
        .iter()
        .map(|k| cs_lang::text(lang, *k, &[]))
        .collect()
}

/// "Je m'appelle John", "John", "my name is Jo": the first name, or
/// `None` when the words do not have one of these shapes.
pub fn spoken_name(lang: Lang, said: &str) -> Option<String> {
    spoken_name_as(lang, said, cs_lang::pat::owner_voice::NAME)
}

/// "Appelle-toi Nova", "Nova": the name given to the assistant.
pub fn spoken_assistant_name(lang: Lang, said: &str) -> Option<String> {
    spoken_name_as(lang, said, cs_lang::pat::owner_voice::ASSISTANT_NAME)
}

/// A name said with one of `pattern`'s shapes, or alone.
fn spoken_name_as(lang: Lang, said: &str, pattern: cs_lang::Pattern) -> Option<String> {
    let lex = cs_lang::lexicon(lang);
    // "je m'appelle {name}", "my name is {name}"… or the whole utterance.
    let rest = lex
        .pattern(pattern, said)
        .and_then(|c| c.get("name").map(str::to_string))
        .unwrap_or_else(|| said.to_string());
    let clean: String = rest
        .chars()
        .map(|c| {
            if c.is_alphabetic() || c == '-' || c == '\'' || c == '’' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let rest: Vec<&str> = clean.split_whitespace().collect();
    if rest.is_empty() || rest.len() > 3 {
        return None;
    }
    let name = rest
        .iter()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    (!name.is_empty() && name.chars().count() <= 40).then_some(name)
}

/// An utterance on the first-name step, read in code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameReply {
    /// "oui", "c'est ça", "exact": the name shown is right.
    Yes,
    /// "non", "corrige", with the right name when it came along ("non,
    /// c'est Marie").
    No(Option<String>),
    /// "annule", "passe", "plus tard": no name for now.
    Skip,
    /// "je m'appelle John", "John".
    Name(String),
}

/// What an utterance on the first-name step says; `has_name`: a name is
/// shown for confirmation (a yes or a no mean nothing before). `None`:
/// code cannot tell.
pub fn name_reply(lang: Lang, said: &str, has_name: bool) -> Option<NameReply> {
    name_reply_as(lang, said, has_name, spoken_name)
}

/// The same, on the step naming the assistant.
pub fn assistant_name_reply(lang: Lang, said: &str, has_name: bool) -> Option<NameReply> {
    name_reply_as(lang, said, has_name, spoken_assistant_name)
}

fn name_reply_as(
    lang: Lang,
    said: &str,
    has_name: bool,
    spoken_name: fn(Lang, &str) -> Option<String>,
) -> Option<NameReply> {
    use super::voice::{is_cancel, normalise};
    use cs_lang::lex::owner_voice as w;
    let lex = cs_lang::lexicon(lang);
    let u = normalise(said);
    if u.is_empty() {
        return None;
    }
    if is_cancel(lang, said) || lex.is(w::NAME_SKIP, &u) {
        return Some(NameReply::Skip);
    }
    if lex.is(w::NAME_YES, &u) {
        return has_name.then_some(NameReply::Yes);
    }
    let toks = cs_lang::tokens(said);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    // "Non", "non non", "non, c'est Marie", "corrige : Marie".
    let mut at = 0;
    while let Some(n) = lex.starts_at(w::NAME_NO, &words, at) {
        at += n;
    }
    // The original words from token `i` on (case and hyphens kept).
    let from = |i: usize| toks.get(i).map_or("", |t| &said[t.start..]);
    if at > 0 {
        if !has_name {
            return None;
        }
        let rest = from(at);
        let rest_u = normalise(rest);
        let name = (!rest_u.is_empty() && !lex.is(w::NAME_YES, &rest_u))
            .then(|| spoken_name(lang, rest))
            .flatten();
        return Some(NameReply::No(name));
    }
    // "Oui, John": the name again (or another one).
    if words.len() > 1 && lex.word(w::YES_LEAD, words[0]) {
        return spoken_name(lang, from(1)).map(NameReply::Name);
    }
    spoken_name(lang, said).map(NameReply::Name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// The first name: asked, then confirmed on the same page.
    Name,
    /// First run, the assistant unnamed: its name, asked and confirmed the
    /// same way.
    AssistantName,
    VoiceChoice,
    Intro,
    Mic,
    Phrase(usize),
    /// First run, once the assistant's voice is chosen: its own voice print
    /// is made (a few seconds, nothing to answer).
    AssistantPrint,
    /// The speaker model is missing: download it (size, licence) or later.
    InstallOffer,
    Install,
    Compute,
    Result,
    Test,
}

impl At {
    fn is_progress(self) -> bool {
        matches!(self, At::Install | At::Compute | At::AssistantPrint)
    }
}

struct OwnerVoice {
    host: Arc<dyn OwnerHost>,
    lang: Lang,
    language: String,
    init: bool,
    at: At,
    history: Vec<At>,
    name: String,
    /// The user said "non" to the name shown: they type or say it again.
    correcting: bool,
    /// Moves the keyboard focus to the name field (each "Non, le corriger").
    focus: u32,
    /// The name given to the assistant on its step.
    assistant_name: String,
    /// First run with an unnamed assistant: its name is asked.
    ask_assistant_name: bool,
    presets: Vec<ReadyVoice>,
    voices_note: Option<String>,
    /// The other language whose group of voices is unfolded (one at a time,
    /// so the list stays short: Kokoro, the fallback, has 28 English voices).
    open_group: Option<String>,
    /// The preset listened to last ("celle-là").
    listened: Option<usize>,
    mics: Vec<AudioDevice>,
    mic_name: Option<String>,
    takes: Vec<Option<Mono>>,
    /// Speech counted in each kept take.
    speech: Vec<f32>,
    /// Refused takes per phrase.
    refusals: Vec<u8>,
    /// Phrases asked beyond the six (too little speech in all).
    extra: usize,
    ready: Option<bool>,
    /// Phrases of the new print that sound unlike the others.
    weak_phrases: usize,
    /// The model to download, when the offer is shown.
    download: Option<ModelDownload>,
    /// The assistant voice's print step was shown (first run, once).
    print_done: bool,
    test: Option<SelfTest>,
    notice: Option<String>,
}

pub struct Def {
    pub host: Arc<dyn OwnerHost>,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "owner_voice"
    }
    /// Its phrases are recorded and the assistant's own voice is measured
    /// between them: nothing else may speak meanwhile.
    fn exclusive_audio(&self) -> bool {
        true
    }
    fn description(&self) -> String {
        mt!(workflows::owner_voice::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::owner_voice::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let init = args.get("init").and_then(Value::as_bool).unwrap_or(false);
        let facts = self.host.facts().await;
        let ask_assistant_name = init && self.host.assistant_unnamed().await;
        let given = args
            .get("name")
            .and_then(Value::as_str)
            .and_then(|n| spoken_name(ctx.lang, n));
        let name = given.clone().or(facts.name.clone()).unwrap_or_default();
        let mics = match ctx.host.audio_devices() {
            Some(h) => h.list().await.map(|l| l.inputs).unwrap_or_default(),
            None => Vec::new(),
        };
        let want_voice = init && args.get("voice").and_then(Value::as_bool).unwrap_or(true);
        let ready = if want_voice {
            self.host.ready_voices(ctx.lang).await
        } else {
            Default::default()
        };
        let (presets, voices_note) = (ready.voices, ready.note);
        let language = ctx.host.default_language().await;
        self.host.set_enrolling(true);
        // A name known already (given, or a replay of the first run) is
        // shown in the field, to be confirmed on the same page.
        let at = if init || name.is_empty() {
            At::Name
        } else {
            At::Intro
        };
        let mut presets = presets;
        // The user's language first, then the others by language.
        let lang = language.split(['-', '_']).next().unwrap_or("").to_string();
        presets.sort_by_key(|p| (p.language != lang, p.language.clone()));
        // The assistant's voice, when it is one of them, first of its
        // language's group (`crate::current`); the groups keep their order.
        let presets = crate::current::ordered(
            presets,
            &[(crate::current::Role::Assistant, &|p: &ReadyVoice| p.current)],
        );
        Ok(Box::new(OwnerVoice {
            host: self.host.clone(),
            lang: ctx.lang,
            language,
            init,
            at,
            history: Vec::new(),
            name,
            correcting: false,
            focus: 0,
            assistant_name: String::new(),
            ask_assistant_name,
            presets,
            voices_note,
            open_group: None,
            listened: None,
            mics,
            mic_name: None,
            takes: vec![None; PHRASES + EXTRA_PHRASES],
            speech: vec![0.0; PHRASES + EXTRA_PHRASES],
            refusals: vec![0; PHRASES + EXTRA_PHRASES],
            extra: 0,
            ready: None,
            weak_phrases: 0,
            download: None,
            print_done: false,
            test: None,
            notice: None,
        }))
    }
}

/// A number of seconds as said in the user's language ("1,5" in French).
fn secs(lang: Lang, x: f32) -> String {
    cs_lang::decimal(lang, f64::from(x.max(0.0)), 1)
}

/// Why a take was refused, in plain words: what was wrong, from what was
/// measured and how the take ended.
fn issue_text(
    lang: Lang,
    i: QualityIssue,
    q: &PhraseQuality,
    expected: f32,
    ended: Option<TakeEnded>,
) -> String {
    match i {
        QualityIssue::TooLittleSpeech => {
            let (heard, need) = (q.speech_secs, PhraseQuality::min_speech_for(expected));
            let (heard, need) = (secs(lang, heard), secs(lang, need));
            match ended {
                Some(TakeEnded::Stop) => tr!(lang, owner_voice::RECORDING_WAS_STOPPED_BEFORE),
                Some(TakeEnded::Auto) => {
                    tr!(
                        lang,
                        owner_voice::TAKE_ENDED_EARLY,
                        heard = heard,
                        need = need
                    )
                }
                _ => tr!(lang, owner_voice::HEARD_PART, heard = heard, need = need),
            }
        }
        QualityIssue::TooQuiet => tr!(lang, owner_voice::HEARD_TOO_FAINTLY_MOVE),
        QualityIssue::Clipped => tr!(lang, owner_voice::SOUND_CLIPS_VOICE_COMES),
        QualityIssue::TooNoisy => tr!(lang, owner_voice::TOO_MUCH_NOISE_AROUND),
    }
}

/// Added once a phrase was refused [`MAX_REFUSALS`] times.
fn way_out(lang: Lang) -> String {
    tr!(lang, owner_voice::IF_STILL_DOES_NOT)
}

impl OwnerVoice {
    /// A name step is shown: the owner's first name or the assistant's.
    fn naming(&self) -> bool {
        matches!(self.at, At::Name | At::AssistantName)
    }

    /// The name the step shows.
    fn shown_name(&self) -> &str {
        if self.at == At::AssistantName {
            &self.assistant_name
        } else {
            &self.name
        }
    }

    fn shown_name_mut(&mut self) -> &mut String {
        if self.at == At::AssistantName {
            &mut self.assistant_name
        } else {
            &mut self.name
        }
    }

    /// How a name is said on this step.
    fn spoken_name_fn(&self) -> fn(Lang, &str) -> Option<String> {
        if self.at == At::AssistantName {
            spoken_assistant_name
        } else {
            spoken_name
        }
    }

    fn name_reply(&self, said: &str) -> Option<NameReply> {
        let has = !self.shown_name().is_empty();
        if self.at == At::AssistantName {
            assistant_name_reply(self.lang, said, has)
        } else {
            name_reply(self.lang, said, has)
        }
    }

    fn go(&mut self, to: At) {
        if !self.at.is_progress() {
            self.history.push(self.at);
        }
        self.notice = None;
        self.at = to;
    }

    /// The phrases of an ordinary enrolment.
    fn count(&self) -> usize {
        phrases(&self.language).len().min(PHRASES)
    }

    /// The phrases asked so far: the six and the extra ones.
    fn asked(&self) -> usize {
        (self.count() + self.extra)
            .min(phrases(&self.language).len())
            .min(self.takes.len())
    }

    fn total_speech(&self) -> f32 {
        self.takes
            .iter()
            .zip(&self.speech)
            .filter(|(t, _)| t.is_some())
            .map(|(_, s)| s)
            .sum()
    }

    fn reset_takes(&mut self) {
        let n = PHRASES + EXTRA_PHRASES;
        self.takes = vec![None; n];
        self.speech = vec![0.0; n];
        self.refusals = vec![0; n];
        self.extra = 0;
    }

    /// After phrase `i` was kept or skipped: the next phrase; when all
    /// were asked, one more while the kept ones hold too little speech
    /// (two at most), then the print.
    async fn after_phrase(&mut self, i: usize) -> Next {
        self.notice = None;
        if i + 1 < self.asked() {
            // The redo button goes back one phrase: no history entry.
            self.at = At::Phrase(i + 1);
            return Next::Show;
        }
        let total = self.total_speech();
        let kept = self.takes.iter().filter(|t| t.is_some()).count();
        if total < quality::MIN_TOTAL_SPEECH_SECS
            && self.extra < EXTRA_PHRASES
            && self.count() + self.extra < phrases(&self.language).len()
        {
            self.extra += 1;
            log::info!(
                "owner_voice: {kept} phrase(s) kept, {total:.1} s of speech in all (under {:.0} s): one more phrase",
                quality::MIN_TOTAL_SPEECH_SECS
            );
            self.at = At::Phrase(self.asked() - 1);
            self.notice = Some(tr!(self.lang, owner_voice::ONE_MORE_SENTENCE_HAVE));
            return Next::Show;
        }
        log::info!(
            "owner_voice: enrolment recorded: {kept} phrase(s) kept, {total:.1} s of speech in all"
        );
        if kept == 0 {
            // Every phrase skipped: nothing to make a print from.
            self.reset_takes();
            self.go(At::Intro);
            self.notice = Some(tr!(self.lang, owner_voice::NO_SENTENCE_WAS_KEPT));
            return Next::Show;
        }
        self.history.push(self.at);
        self.download = self.host.model_download().await;
        self.at = if self.download.is_some() {
            At::InstallOffer
        } else {
            At::Compute
        };
        Next::Show
    }

    /// The name shown is the user's: saved, and the flow goes on.
    async fn keep_name(&mut self) -> Result<Next, String> {
        if self.at == At::AssistantName {
            return self.keep_assistant_name().await;
        }
        if self.name.is_empty() {
            return Err(tr!(self.lang, owner_voice::SAY_TYPE_FIRST_NAME));
        }
        self.host
            .set_name(&self.name)
            .await
            .map_err(|e| e.message)?;
        self.host.init_step(InitStep::Name, false).await;
        self.correcting = false;
        let next = self.after_name();
        self.go(next);
        Ok(Next::Show)
    }

    /// The assistant's name shown is the one the user gives it: saved (as
    /// the user's change), and the flow goes on.
    async fn keep_assistant_name(&mut self) -> Result<Next, String> {
        if self.assistant_name.is_empty() {
            return Err(tr!(self.lang, owner_voice::SAY_TYPE_ASSISTANT_NAME));
        }
        if let Err(e) = self.host.set_assistant_name(&self.assistant_name).await {
            log::info!(
                "owner_voice: the assistant's name was refused: {}",
                e.message
            );
            self.correcting = true;
            self.focus += 1;
            return Err(tr!(self.lang, owner_voice::ASSISTANT_NAME_INVALID));
        }
        self.ask_assistant_name = false;
        self.correcting = false;
        let next = self.after_assistant_name();
        self.go(next);
        Ok(Next::Show)
    }

    /// "Annuler" / "Plus tard": no name for now; the flow goes on (the
    /// first run does not ask again; the settings keep the way to set it).
    async fn skip_name(&mut self) -> Next {
        if self.at == At::AssistantName {
            // The assistant stays unnamed; the settings name it later.
            log::info!("owner_voice: the assistant's name was skipped");
            self.assistant_name.clear();
            self.ask_assistant_name = false;
            self.correcting = false;
            let next = self.after_assistant_name();
            self.go(next);
            return Next::Show;
        }
        log::info!("owner_voice: the first name was skipped");
        self.name.clear();
        self.correcting = false;
        self.host.init_step(InitStep::Name, true).await;
        let next = self.after_name();
        self.go(next);
        Next::Show
    }

    fn after_name(&self) -> At {
        if self.init && self.ask_assistant_name {
            At::AssistantName
        } else {
            self.after_assistant_name()
        }
    }

    fn after_assistant_name(&self) -> At {
        if self.init && !self.presets.is_empty() {
            At::VoiceChoice
        } else {
            self.after_voice()
        }
    }

    /// First run: the assistant's own voice print, once; then the intro.
    fn after_voice(&self) -> At {
        if self.init && !self.print_done {
            At::AssistantPrint
        } else {
            At::Intro
        }
    }

    fn first_take_step(&self) -> At {
        if self.mics.len() > 1 && self.mic_name.is_none() {
            At::Mic
        } else {
            At::Phrase(0)
        }
    }

    /// The user's language code ("fr").
    fn user_code(&self) -> &str {
        self.language.split(['-', '_']).next().unwrap_or("")
    }

    /// A ready-made voice speaks the user's language.
    fn own_language_has_voice(&self) -> bool {
        self.presets.iter().any(|p| p.language == self.user_code())
    }

    /// The language listed first: the user's, English when it has no voice.
    fn first_language(&self) -> &str {
        if self.own_language_has_voice() {
            self.user_code()
        } else {
            "en"
        }
    }

    /// The other languages, as folded groups: (code, number of voices),
    /// the largest first.
    fn groups(&self) -> Vec<(String, usize)> {
        let first = self.first_language();
        let mut g: Vec<(String, usize)> = Vec::new();
        for p in self.presets.iter().filter(|p| p.language != first) {
            match g.iter_mut().find(|(l, _)| *l == p.language) {
                Some(e) => e.1 += 1,
                None => g.push((p.language.clone(), 1)),
            }
        }
        g.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        g
    }

    /// The voices listed now (indexes in `presets`), in the order shown:
    /// the first language's, then the unfolded group's.
    fn visible(&self) -> Vec<usize> {
        let first = self.first_language().to_string();
        let mut v: Vec<usize> = (0..self.presets.len())
            .filter(|&i| self.presets[i].language == first)
            .collect();
        if let Some(g) = &self.open_group {
            v.extend((0..self.presets.len()).filter(|&i| &self.presets[i].language == g));
        }
        v
    }

    /// The voice preselected: the assistant's when it is one of these, else
    /// the first of the user's language (English when none), as the
    /// first-voice policy gives a fresh installation.
    fn preselected(&self) -> Option<usize> {
        self.presets.iter().position(|p| p.current).or_else(|| {
            let first = self.first_language();
            self.presets.iter().position(|p| p.language == first)
        })
    }

    /// The first listed voice of `gender` ("female", "male").
    fn by_gender(&self, gender: &str) -> Option<usize> {
        self.visible()
            .into_iter()
            .find(|&i| self.presets[i].gender.as_deref() == Some(gender))
    }

    /// One voice of the list: its name, what it is, Listen, Choose.
    /// One compact line per voice: play, the name, the gender (and limits)
    /// small, the suggested or current mark, Choose. Its item actions come
    /// back as `listen-<i>` and `pick-<i>`.
    fn voice_list(&self, id: &str, indices: &[usize]) -> Node {
        let lang = self.lang;
        let items: Vec<serde_json::Value> = indices
            .iter()
            .map(|&i| {
                let p = &self.presets[i];
                let mut meta = Vec::new();
                match p.gender.as_deref() {
                    Some("female") => meta.push(tr!(lang, voice_for_model::FEMALE_TAG)),
                    Some("male") => meta.push(tr!(lang, voice_for_model::MALE_TAG)),
                    _ => {}
                }
                if p.limits.is_some() {
                    meta.push(
                        tr!(lang, owner_voice::USABLE_LIMITS_SOME_WORDS)
                            .trim_start_matches([' ', '·'])
                            .to_string(),
                    );
                }
                let mut item = serde_json::json!({
                    "id": i.to_string(),
                    "title": p.label,
                    "actions": [
                        {"id": "listen", "label": tr!(lang, voice_for_model::LISTEN, voice = p.label), "icon": "play"},
                        {"id": "pick", "label": tr!(lang, voice_for_model::USE, voice = p.label), "icon": "check", "tone": "primary"},
                    ],
                });
                if !meta.is_empty() {
                    item["meta"] = meta.join(" · ").into();
                }
                if p.current {
                    item["current"] = "assistant".into();
                } else if Some(i) == self.preselected() {
                    item["badge"] = tr!(lang, owner_voice::SUGGESTED)
                        .trim_start_matches([' ', '·'])
                        .to_string()
                        .into();
                }
                item
            })
            .collect();
        Node::trusted(id, "list")
            .prop("items", items)
            .prop("density", "compact")
    }

    /// The words that name a language's group ("anglais", "les voix
    /// anglaises", "english"), normalised: its name in the assistant's
    /// language (with the language's adjective endings) and in English.
    fn group_words(code: &str, lang: Lang) -> Vec<String> {
        use super::voice::normalise;
        let own = Self::lang_name(code, lang);
        let en = Self::lang_name(code, Lang::English);
        let mut w = vec![normalise(&en), normalise(&own)];
        for suffix in cs_lang::own_forms(lang, cs_lang::lex::owner_voice::NAME_ENDINGS) {
            w.push(normalise(&format!("{own}{suffix}")));
        }
        w
    }

    /// A language's name mid-sentence ("anglais"), its code when unknown.
    fn lang_name(code: &str, lang: Lang) -> String {
        super::language_name_mid(lang, code).unwrap_or_else(|| code.to_string())
    }

    async fn pick_voice(&mut self, i: usize) -> Result<Next, String> {
        let p = self.presets.get(i).cloned().ok_or("unknown voice")?;
        let name = self
            .host
            .adopt_ready_voice(&p.key)
            .await
            .map_err(|e| e.message)?;
        for (j, q) in self.presets.iter_mut().enumerate() {
            q.current = j == i;
        }
        self.host.init_step(InitStep::Voice, false).await;
        let next = self.after_voice();
        self.go(next);
        self.notice = None;
        log::info!("owner_voice: the assistant now speaks with {name}");
        Ok(Next::Show)
    }

    async fn listen(&mut self, i: usize) -> Result<Next, String> {
        let p = self.presets.get(i).cloned().ok_or("unknown voice")?;
        self.listened = Some(i);
        self.host
            .preview_ready_voice(&p.key)
            .await
            .map_err(|e| e.message)?;
        Ok(Next::Show)
    }

    async fn use_mic(&mut self, ctx: &Ctx<'_>, i: usize) -> Result<(), String> {
        let d = self.mics.get(i).cloned().ok_or("unknown microphone")?;
        if !d.selected {
            let h = ctx
                .host
                .audio_devices()
                .ok_or_else(|| mt!(workflows::owner_voice::NO_MIC_SWITCH))?;
            h.switch(
                DeviceKind::Input,
                Target::Device(d.id.clone()),
                SwitchFor::Take,
            )
            .await
            .map_err(|e| e.message)?;
            for m in &mut self.mics {
                m.selected = m.id == d.id;
            }
        }
        self.mic_name = Some(d.name);
        Ok(())
    }

    fn result_say(&self) -> String {
        let lang = self.lang;
        match self.ready {
            Some(true) => tr!(lang, owner_voice::VOICE_PRINT_READY_LISTEN),
            _ => tr!(lang, owner_voice::VOICE_RECORDED_FILTER_TURN),
        }
    }

    fn mb(lang: Lang, bytes: u64) -> String {
        tr!(
            lang,
            owner_voice::MEGABYTES,
            n = (bytes as f64 / 1e6).round() as u64
        )
    }
}

#[async_trait]
impl Workflow for OwnerVoice {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut s = match self.at {
            At::Name | At::AssistantName => {
                use cs_lang::texts::owner_voice as k;
                let mine = self.at == At::AssistantName;
                // The owner's step's text, or the assistant's.
                let pick = |assistant: cs_lang::Text, owner: cs_lang::Text| {
                    cs_lang::text(lang, if mine { assistant } else { owner }, &[])
                };
                let name = if mine {
                    &self.assistant_name
                } else {
                    &self.name
                };
                let has = !name.is_empty();
                // Said once per state: the question, "X, c'est bien ça ?"
                // for each new name, the request to say it again.
                let say = if !has {
                    pick(k::WHAT_ASSISTANT_NAME, k::WHAT_FIRST_NAME)
                } else if self.correcting {
                    pick(k::ALL_RIGHT_SAY_TYPE_ASSISTANT, k::ALL_RIGHT_SAY_TYPE)
                } else {
                    tr!(lang, owner_voice::IS_THAT_RIGHT, name = name)
                };
                let label = pick(k::ASSISTANT_NAME, k::FIRST_NAME);
                let mut field = Field::text("text", label).value(name.clone());
                if has {
                    field = field.help(say.clone());
                }
                let mut s = Step::new(
                    if mine { "assistant-name" } else { "owner-name" },
                    pick(k::ASSISTANT_NAME_TITLE, k::NAME_TITLE),
                    say,
                    Expect::Form {
                        fields: vec![field],
                        submit: if has {
                            tr!(lang, owner_voice::YES)
                        } else {
                            tr!(lang, owner_voice::CONTINUE)
                        },
                    },
                );
                s.can_back = false;
                s.can_cancel = false;
                s.focus = self.focus;
                s.body.push(text(
                    "lead",
                    pick(k::ASSISTANT_NAME_LEAD, k::USE_ADDRESS_TYPE_SAY),
                ));
                let mut row = Node::trusted("name-actions", "stack")
                    .prop("direction", "row")
                    .prop("gap", "sm");
                if has {
                    row = row
                        .child(
                            Node::trusted("act-correct", "button")
                                .prop("label", tr!(lang, owner_voice::NO_CHANGE))
                                .prop("tone", "secondary"),
                        )
                        .child(
                            Node::trusted("act-skip", "button")
                                .prop("label", tr!(lang, owner_voice::CANCEL))
                                .prop("tone", "secondary")
                                .prop("icon", "close"),
                        );
                } else {
                    row = row.child(
                        Node::trusted("act-skip", "button")
                            .prop("label", tr!(lang, owner_voice::LATER))
                            .prop("tone", "secondary"),
                    );
                }
                s.after.push(row);
                s
            }
            At::VoiceChoice => {
                let mut options = Vec::new();
                if let Some(i) = self.preselected() {
                    let p = &self.presets[i];
                    options.push(
                        Opt::new(
                            &format!("v{i}"),
                            tr!(lang, owner_voice::CONTINUE_WITH, voice = p.label),
                        )
                        .icon("check")
                        .said(lang, cs_lang::lex::owner_voice::KEEP_SUGGESTED),
                    );
                }
                let mut s = Step::new(
                    "owner-voice-choice",
                    tr!(lang, owner_voice::MY_ASSISTANT_VOICE),
                    tr!(lang, owner_voice::CHOOSE_MY_VOICE_SAY),
                    Expect::Choice { options },
                );
                if !self.own_language_has_voice() {
                    let l = Self::lang_name(self.user_code(), lang);
                    s.body.push(text(
                        "no-voice-for-language",
                        tr!(lang, owner_voice::NO_VOICE_FOR_LANGUAGE, language = l),
                    ));
                }
                if let Some(n) = &self.voices_note {
                    s.body.push(text("lead", n.clone()));
                }
                let first = self.first_language().to_string();
                s.body.push(
                    Node::trusted("voices-first", "heading")
                        .prop("level", 3)
                        .prop(
                            "text",
                            tr!(
                                lang,
                                owner_voice::VOICES_IN,
                                language = Self::lang_name(&first, lang)
                            ),
                        ),
                );
                let own: Vec<usize> = (0..self.presets.len())
                    .filter(|&i| self.presets[i].language == first)
                    .collect();
                s.body.push(self.voice_list("act-voices", &own));
                let groups = self.groups();
                if !groups.is_empty() {
                    s.body.push(
                        Node::trusted("voices-others", "heading")
                            .prop("level", 3)
                            .prop("text", tr!(lang, owner_voice::OTHER_LANGUAGES)),
                    );
                }
                for (code, n) in groups {
                    let open = self.open_group.as_deref() == Some(code.as_str());
                    let name = cs_lang::capitalised(&Self::lang_name(&code, lang));
                    s.body.push(
                        Node::trusted(format!("act-group-{code}"), "button")
                            .prop("label", trn!(lang, owner_voice::GROUP, n, language = name))
                            .prop("tone", "secondary")
                            .prop("icon", if open { "close" } else { "plus" }),
                    );
                    if open {
                        let more: Vec<usize> = (0..self.presets.len())
                            .filter(|&i| self.presets[i].language == code)
                            .collect();
                        s.body
                            .push(self.voice_list(&format!("act-more-{code}"), &more));
                    }
                }
                s
            }
            At::Intro => {
                let mut s = Step::new(
                    "owner-intro",
                    tr!(lang, owner_voice::LISTEN_ONLY),
                    tr!(lang, owner_voice::CAN_LEARN_RECOGNISE_VOICE),
                    Expect::Choice {
                        options: vec![
                            Opt::new("start", tr!(lang, owner_voice::START))
                                .icon("mic")
                                .said(lang, cs_lang::lex::owner_voice::START),
                            Opt::new("later", tr!(lang, owner_voice::LATER))
                                .said(lang, cs_lang::lex::owner_voice::LATER),
                        ],
                    },
                );
                s.can_back = !self.history.is_empty();
                s.body.push(text(
                    "what",
                    tr!(lang, owner_voice::WHAT_KEPT_RECORDED_SENTENCES),
                ));
                s.body.push(
                    Node::trusted("limit", "text")
                        .prop("text", tr!(lang, owner_voice::FILTER_NOT_LOCK_RECORDING))
                        .prop("tone", "muted"),
                );
                s
            }
            At::Mic => {
                let current = self
                    .mics
                    .iter()
                    .find(|m| m.selected)
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                let mut options: Vec<Opt> = self
                    .mics
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let o = Opt::new(&format!("in{i}"), m.name.clone()).icon("mic");
                        if m.selected {
                            o.describe(tr!(lang, owner_voice::USE_NOW))
                        } else {
                            o
                        }
                    })
                    .collect();
                options.push(
                    Opt::new("keep", tr!(lang, owner_voice::KEEP_MIC, device = current))
                        .icon("check")
                        .said(lang, cs_lang::lex::owner_voice::KEEP_MIC),
                );
                Step::new(
                    "owner-mic",
                    tr!(lang, owner_voice::CHOOSE_MICROPHONE),
                    tr!(lang, owner_voice::WHICH_MIC, device = current),
                    Expect::Choice { options },
                )
            }
            At::Phrase(i) => {
                let n = self.asked();
                let extra = i >= self.count();
                let line = phrases(&self.language).swap_remove(i);
                let mut s = Step::new(
                    "owner-phrase",
                    if extra {
                        tr!(lang, owner_voice::ONE_MORE_TITLE)
                    } else {
                        tr!(lang, owner_voice::SENTENCE_OF, i = i + 1, n = n)
                    },
                    if i == 0 {
                        tr!(lang, owner_voice::PRESS_RECORD_READ_SENTENCE)
                    } else if extra {
                        tr!(lang, owner_voice::ONE_MORE_SENTENCE_HAVE)
                    } else {
                        tr!(lang, owner_voice::NEXT_SENTENCE)
                    },
                    Expect::Take {
                        max_secs: PHRASE_MAX_SECS,
                        auto_end: Some(AutoEnd::Phrase),
                        expect_secs: Some(quality::expected_read_secs(&line)),
                    },
                );
                s.body.push(
                    Node::trusted("phrase", "text")
                        .prop("text", line)
                        .prop("size", "lg"),
                );
                s.body.push(
                    Node::trusted("count", "progress")
                        .prop("fraction", (i as f64 / n as f64).min(1.0))
                        .prop(
                            "label",
                            tr!(lang, owner_voice::SENTENCES_DONE, i = i, n = n),
                        ),
                );
                s.body.push(text(
                    "quiet",
                    match &self.mic_name {
                        Some(m) => tr!(lang, owner_voice::QUIET_WITH_MIC, device = m),
                        None => tr!(lang, owner_voice::STAY_QUIET_WHILE_RECORD),
                    },
                ));
                let mut row = Node::trusted("phrase-actions", "stack")
                    .prop("direction", "row")
                    .prop("gap", "sm");
                let mut actions = 0;
                if i > 0 {
                    row = row.child(
                        Node::trusted("act-redo", "button")
                            .prop("label", tr!(lang, owner_voice::REDO_PREVIOUS_SENTENCE))
                            .prop("tone", "secondary"),
                    );
                    actions += 1;
                }
                if self.refusals[i] >= MAX_REFUSALS {
                    row = row.child(
                        Node::trusted("act-skip", "button")
                            .prop("label", tr!(lang, owner_voice::SKIP_SENTENCE))
                            .prop("tone", "secondary"),
                    );
                    actions += 1;
                }
                if actions > 0 {
                    s.body.push(row);
                }
                s
            }
            At::AssistantPrint => Step::new(
                "owner-assistant-print",
                tr!(lang, owner_voice::MY_OWN_VOICE),
                tr!(lang, owner_voice::AM_MEMORISING_MY_OWN),
                Expect::Progress {
                    label: tr!(lang, owner_voice::MEMORISING_MY_OWN_VOICE),
                },
            ),
            At::InstallOffer => {
                let d = self.download.clone().unwrap_or(ModelDownload {
                    id: String::new(),
                    name: String::new(),
                    bytes: 0,
                    licence: String::new(),
                });
                let size = Self::mb(lang, d.bytes);
                // Downloading accepts the model's licence: a trusted confirm,
                // its box ticked by a click, never a spoken word nor a
                // model's answer (`user_only`).
                let say = format!(
                    "{} {}",
                    tr!(lang, owner_voice::DOWNLOAD_ASK, size = size),
                    tr!(lang, approvals::install::LICENCE_CLICK)
                );
                let mut s = Step::new(
                    "owner-install-offer",
                    tr!(lang, owner_voice::VOICE_RECOGNITION),
                    say,
                    Expect::Confirm {
                        title: tr!(lang, approvals::install::TITLE, name = d.name),
                        check: tr!(lang, approvals::install::LICENCE_CHECK, licence = d.licence),
                        confirm: tr!(
                            lang,
                            approvals::install::CONFIRM,
                            licence = d.licence,
                            size = size
                        ),
                        cancel: tr!(lang, owner_voice::LATER),
                        decline: true,
                        alt: None,
                    },
                );
                s.body.push(text(
                    "install-facts",
                    tr!(
                        lang,
                        owner_voice::INSTALL_FACTS,
                        model = d.name,
                        size = size,
                        licence = d.licence
                    ),
                ));
                s.body.push(text(
                    "install-later",
                    tr!(lang, owner_voice::LATER_SENTENCES_ARE_KEPT),
                ));
                s
            }
            At::Install => {
                let name = self
                    .download
                    .as_ref()
                    .map(|d| d.name.clone())
                    .unwrap_or_default();
                let mut s = Step::new(
                    "owner-install",
                    tr!(lang, owner_voice::INSTALLING, model = name),
                    "",
                    Expect::Progress {
                        label: tr!(lang, owner_voice::PREPARING),
                    },
                );
                // The block follows the shared install slot (phase, bytes,
                // detail); its Cancel stops the download.
                s.install = self.download.as_ref().map(|d| d.id.clone());
                s.cancellable = true;
                s
            }
            At::Compute => Step::new(
                "owner-compute",
                tr!(lang, owner_voice::VOICE_PRINT),
                "",
                Expect::Progress {
                    label: tr!(lang, owner_voice::COMPUTING_PRINT),
                },
            ),
            At::Result => {
                let mut options = Vec::new();
                if self.ready == Some(true) {
                    options.push(
                        Opt::new("test", tr!(lang, owner_voice::TRY))
                            .icon("mic")
                            .said(lang, cs_lang::lex::owner_voice::TRY),
                    );
                }
                options.push(
                    Opt::new("redo", tr!(lang, owner_voice::RECORD_AGAIN))
                        .said(lang, cs_lang::lex::owner_voice::RECORD_AGAIN),
                );
                options.push(
                    Opt::new("done", tr!(lang, owner_voice::DONE))
                        .icon("check")
                        .said(lang, cs_lang::lex::owner_voice::DONE),
                );
                let mut s = Step::new(
                    "owner-result",
                    tr!(lang, owner_voice::VOICE_PRINT),
                    self.result_say(),
                    Expect::Choice { options },
                );
                s.can_back = false;
                if self.weak_phrases > 0 && self.test.is_none() {
                    s.body.push(
                        Node::trusted("weak-phrases", "notice")
                            .prop("tone", "warning")
                            .prop("text", tr!(lang, owner_voice::SOME_SENTENCES_DO_NOT)),
                    );
                }
                if let Some(r) = self.test {
                    s.body.push(
                        Node::trusted("test-result", "progress")
                            // Rounded: a bar needs no more, and the score's
                            // last float digits differ between platforms
                            // (summation order, FMA), which the scene
                            // fixtures would see.
                            .prop(
                                "fraction",
                                (f64::from(r.bar.clamp(0.0, 1.0)) * 1e4).round() / 1e4,
                            )
                            .prop(
                                "label",
                                if r.recognised {
                                    tr!(lang, owner_voice::RECOGNISED)
                                } else {
                                    tr!(lang, owner_voice::NOT_RECOGNISED)
                                },
                            ),
                    );
                }
                s
            }
            At::Test => Step::new(
                "owner-test",
                tr!(lang, owner_voice::TEST_TITLE),
                tr!(lang, owner_voice::PRESS_RECORD_SAY_ANY),
                Expect::Take {
                    max_secs: TEST_MAX_SECS,
                    auto_end: Some(AutoEnd::Free),
                    expect_secs: None,
                },
            ),
        };
        if self.naming() || self.at == At::Result {
            s.can_back = false;
        } else if !matches!(self.at, At::Intro) {
            s.can_back = !self.history.is_empty();
        }
        if s.notice.is_none() {
            s.notice = self.notice.clone();
        }
        s
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match (self.at, input) {
            // Typed, then Enter or Oui: that name, kept.
            (At::Name | At::AssistantName, Input::Form(m)) => {
                let typed = m.get("text").and_then(Value::as_str).unwrap_or("").trim();
                if !typed.is_empty() {
                    // "Je m'appelle John" typed: the name; else as typed.
                    let name = (self.spoken_name_fn())(lang, typed)
                        .filter(|n| n.split_whitespace().count() < typed.split_whitespace().count())
                        .unwrap_or_else(|| typed.chars().take(40).collect());
                    *self.shown_name_mut() = name;
                }
                self.keep_name().await
            }
            (At::Name | At::AssistantName, Input::Action(a)) if a == "confirm" => {
                self.keep_name().await
            }
            (At::Name | At::AssistantName, Input::Action(a))
                if a == "correct" && !self.shown_name().is_empty() =>
            {
                // The name stays in the field, selected: the next one said
                // or typed replaces it.
                self.correcting = true;
                self.focus += 1;
                Ok(Next::Show)
            }
            (At::Name | At::AssistantName, Input::Action(a)) if a == "skip" => {
                Ok(self.skip_name().await)
            }
            (At::VoiceChoice, Input::Choice(c)) => {
                let i = c
                    .strip_prefix('v')
                    .and_then(|n| n.parse::<usize>().ok())
                    .ok_or("unknown voice")?;
                self.pick_voice(i).await
            }
            (At::VoiceChoice, Input::Action(a)) => {
                if let Some(code) = a.strip_prefix("group-") {
                    self.open_group = if self.open_group.as_deref() == Some(code) {
                        None
                    } else if self.presets.iter().any(|p| p.language == code) {
                        Some(code.to_string())
                    } else {
                        return Err("unknown language".into());
                    };
                    return Ok(Next::Show);
                }
                if let Some(i) = a
                    .strip_prefix("pick-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    return self.pick_voice(i).await;
                }
                let i = a
                    .strip_prefix("listen-")
                    .and_then(|n| n.parse::<usize>().ok())
                    .ok_or("unknown action")?;
                self.listen(i).await
            }
            (At::Intro, Input::Choice(c)) if c == "later" => {
                self.host.init_step(InitStep::Enrolment, true).await;
                self.host.set_enrolling(false);
                Ok(Next::Done(json!({
                    "skipped": true,
                    "say": tr!(lang, owner_voice::ALL_RIGHT_ANOTHER_TIME),
                })))
            }
            (At::Intro, Input::Choice(_)) => {
                let next = self.first_take_step();
                self.go(next);
                Ok(Next::Show)
            }
            (At::Mic, Input::Choice(c)) => {
                if let Some(i) = c.strip_prefix("in").and_then(|n| n.parse::<usize>().ok()) {
                    self.use_mic(ctx, i).await?;
                } else {
                    self.mic_name = self
                        .mics
                        .iter()
                        .find(|m| m.selected)
                        .map(|m| m.name.clone());
                }
                self.go(At::Phrase(0));
                Ok(Next::Show)
            }
            (At::Phrase(i), Input::Action(a)) if a == "redo" && i > 0 => {
                self.takes[i - 1] = None;
                self.speech[i - 1] = 0.0;
                self.refusals[i - 1] = 0;
                self.at = At::Phrase(i - 1);
                self.notice = None;
                Ok(Next::Show)
            }
            (At::Phrase(i), Input::Action(a))
                if a == "skip" && self.refusals[i] >= MAX_REFUSALS =>
            {
                log::info!(
                    "owner_voice: phrase {} skipped after {} refusal(s)",
                    i + 1,
                    self.refusals[i]
                );
                self.takes[i] = None;
                self.speech[i] = 0.0;
                Ok(self.after_phrase(i).await)
            }
            (At::Phrase(i), Input::Take(r)) => {
                let facts = match r {
                    Ok(f) => f,
                    Err(e) => {
                        // Nothing heard (the take was dropped), or it failed.
                        self.refusals[i] = self.refusals[i].saturating_add(1);
                        log::info!(
                            "owner_voice: phrase {} take: none ({e}); refusal {}",
                            i + 1,
                            self.refusals[i]
                        );
                        return Err(if self.refusals[i] >= MAX_REFUSALS {
                            e + &way_out(lang)
                        } else {
                            e
                        });
                    }
                };
                let audio = ctx.host.reference_audio().await.map_err(|e| e.message)?;
                let expected = quality::expected_read_secs(&phrases(&self.language)[i]);
                let q = quality::analyse(&audio.samples, audio.rate);
                let issue = q.issues(expected).first().copied();
                let rescued = issue.is_some() && self.refusals[i] >= MAX_REFUSALS && q.usable();
                log::info!(
                    "owner_voice: phrase {} take: {:.2} s, speech {:.2} s (needs {:.2} s of ~{:.1} s to read), level {:.1} dBFS, floor {:.1} dBFS, SNR {:.1} dB, clipped {:.3} %, ended by {}: {}",
                    i + 1,
                    q.duration_secs,
                    q.speech_secs,
                    PhraseQuality::min_speech_for(expected),
                    expected,
                    q.level_dbfs,
                    q.noise_dbfs,
                    q.snr_db(),
                    100.0 * q.clipped_fraction,
                    facts.ended.map_or("unknown", TakeEnded::as_str),
                    match issue {
                        None => "accepted".to_string(),
                        Some(x) if rescued => format!(
                            "accepted despite {x:?} after {} refusals (usable)",
                            self.refusals[i]
                        ),
                        Some(x) => format!("refused ({x:?}), refusal {}", self.refusals[i] + 1),
                    }
                );
                if let Some(x) = issue
                    && !rescued
                {
                    self.refusals[i] = self.refusals[i].saturating_add(1);
                    let mut why = issue_text(lang, x, &q, expected, facts.ended);
                    if self.refusals[i] >= MAX_REFUSALS {
                        why.push_str(&way_out(lang));
                    }
                    return Err(why);
                }
                self.takes[i] = Some(audio);
                self.speech[i] = q.speech_secs;
                Ok(self.after_phrase(i).await)
            }
            // Only the trusted confirm's click, its box ticked, accepts the
            // licence and starts the download.
            (At::InstallOffer, Input::Confirm(Some(_))) => {
                self.at = At::Install;
                Ok(Next::Show)
            }
            (At::InstallOffer, Input::Action(a)) if a == "decline" => {
                // The phrases are kept; the print is made once a model is
                // installed.
                self.at = At::Compute;
                Ok(Next::Show)
            }
            (At::Result, Input::Choice(c)) => match c.as_str() {
                "test" => {
                    self.go(At::Test);
                    Ok(Next::Show)
                }
                "redo" => {
                    self.reset_takes();
                    self.test = None;
                    self.go(At::Phrase(0));
                    Ok(Next::Show)
                }
                _ => {
                    self.host.init_step(InitStep::Enrolment, false).await;
                    ctx.host.discard_reference().await;
                    self.host.set_enrolling(false);
                    Ok(Next::Done(json!({
                        "ready": self.ready == Some(true),
                        "say": tr!(lang, owner_voice::DONE_SAID),
                    })))
                }
            },
            (At::Test, Input::Take(r)) => {
                r?;
                let audio = ctx.host.reference_audio().await.map_err(|e| e.message)?;
                self.test = self.host.self_test(audio).await.map_err(|e| e.message)?;
                self.at = At::Result;
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, owner_voice::ANSWER_DOES_NOT_FIT)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        match self.at {
            At::AssistantPrint => {
                match self.host.memorise_assistant_voice().await {
                    Ok(made) => log::info!(
                        "owner_voice: the assistant's own voice print {}",
                        if made {
                            "is ready"
                        } else {
                            "waits for the speaker model"
                        }
                    ),
                    Err(e) => log::warn!(
                        "owner_voice: the assistant's own voice print was not made: {}",
                        e.message
                    ),
                }
                self.print_done = true;
                self.at = At::Intro;
                Next::Show
            }
            At::Install => {
                // The block follows the shared install slot's status
                // (`Step::install`), not this fraction.
                let lang = ctx.lang;
                let progress: crate::owner::InstallProgress = std::sync::Arc::new(|_: f32| {});
                if let Err(e) = self.host.install_model(progress).await {
                    // The phrases are made into a print later.
                    log::warn!(
                        "owner_voice: the speaker model could not be installed: {}",
                        e.message
                    );
                    self.notice = Some(tr!(lang, owner_voice::MODEL_COULD_NOT_DOWNLOADED));
                }
                self.at = At::Compute;
                Next::Show
            }
            At::Compute => {
                let phrases: Vec<Mono> = self.takes.iter().flatten().cloned().collect();
                match self.host.enrol(&self.name, phrases).await {
                    Ok(e) => {
                        self.ready = Some(e.ready);
                        self.weak_phrases = e.weak_phrases;
                        self.at = At::Result;
                    }
                    Err(e) => {
                        self.notice = Some(e.message);
                        self.at = At::Intro;
                    }
                }
                Next::Show
            }
            _ => Next::Show,
        }
    }

    fn back(&mut self) -> bool {
        match self.history.pop() {
            Some(p) => {
                self.at = p;
                self.notice = None;
                true
            }
            None => false,
        }
    }

    async fn cleanup(&mut self, ctx: &Ctx<'_>) {
        ctx.host.discard_reference().await;
        self.host.set_enrolling(false);
    }

    /// The first name, said at its step: "je m'appelle John", "John",
    /// "non, c'est Marie"; the assistant's at its own.
    fn spoken_values(&self, said: &str) -> Option<Map<String, Value>> {
        if !self.naming() {
            return None;
        }
        match self.name_reply(said)? {
            NameReply::Name(n) | NameReply::No(Some(n)) => {
                let mut m = Map::new();
                m.insert("name".into(), n.into());
                Some(m)
            }
            _ => None,
        }
    }

    /// "Annule" on the first name skips it, as its Annuler button does:
    /// the first run goes on without a name.
    fn cancel_as(&self) -> Option<Input> {
        self.naming().then(|| Input::Action("skip".into()))
    }

    /// A name the model relays is shown for confirmation, like one said;
    /// "oui", "non", "annule" are the page's answers.
    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        if !self.naming() {
            return None;
        }
        let said = answer
            .as_str()
            .or_else(|| answer.get("text").and_then(Value::as_str))
            .or_else(|| answer.get("name").and_then(Value::as_str))?;
        let action = |a: &str| Some(ModelAnswer::Input(Input::Action(a.into())));
        let value = |n: String| {
            let mut m = Map::new();
            m.insert("name".into(), n.into());
            Some(ModelAnswer::Values(m))
        };
        match self.name_reply(said) {
            Some(NameReply::Yes) => action("confirm"),
            Some(NameReply::No(None)) => action("correct"),
            Some(NameReply::Skip) => action("skip"),
            Some(NameReply::Name(n) | NameReply::No(Some(n))) => value(n),
            None => {
                let n = said.trim();
                if n.is_empty() || n.chars().count() > 40 {
                    None
                } else {
                    value(n.to_string())
                }
            }
        }
    }

    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let name = values
            .get("name")
            .and_then(Value::as_str)
            .and_then(|n| (self.spoken_name_fn())(self.lang, n))
            .ok_or_else(|| mt!(workflows::owner_voice::TAKES_NAME))?;
        // On the name step the page stays: the field shows it, to confirm.
        *self.shown_name_mut() = name;
        self.correcting = false;
        Ok(vec!["name".into()])
    }

    fn slots(&self) -> Value {
        json!({
            "name": self.name,
            "assistant_name": self.assistant_name,
            "phrases_recorded": self.takes.iter().filter(|t| t.is_some()).count(),
            "phrases_asked": self.asked(),
        })
    }

    /// "Écoute la deuxième", "la suivante", "celle-là", "refais".
    fn spoken_answer(
        &self,
        step: &Step,
        said: &str,
        lang: cs_lang::Lang,
    ) -> Option<super::voice::Spoken> {
        use super::voice::{Spoken, normalise, ordinal};
        use cs_lang::lex::owner_voice as w;
        let lex = cs_lang::lexicon(lang);
        let u = normalise(said);
        // The words after a lead ("écoute …"), when there are some.
        let after = |c: cs_lang::Concept, text: &str| -> Option<String> {
            lex.strip_start(c, text).filter(|r| !r.is_empty())
        };
        match self.at {
            At::Name | At::AssistantName => {
                let has = !self.shown_name().is_empty();
                let reply = if self.at == At::AssistantName {
                    assistant_name_reply(lang, said, has)
                } else {
                    name_reply(lang, said, has)
                };
                return match reply? {
                    NameReply::Yes => Some(Spoken::Input(Input::Action("confirm".into()))),
                    // With a name: read as a value first (`spoken_values`);
                    // here it only marks the answer as one the page expects.
                    NameReply::No(_) if has => Some(Spoken::Input(Input::Action("correct".into()))),
                    NameReply::Skip => Some(Spoken::Input(Input::Action("skip".into()))),
                    _ => None,
                };
            }
            At::Phrase(i) if self.refusals[i] >= MAX_REFUSALS && lex.is(w::SKIP_PHRASE, &u) => {
                return Some(Spoken::Input(Input::Action("skip".into())));
            }
            At::Phrase(i) if i > 0 => {
                if lex.is(w::REDO_PHRASE, &u) {
                    return Some(Spoken::Input(Input::Action("redo".into())));
                }
            }
            At::VoiceChoice => {
                let shown = self.visible();
                let gender = |x: &str| -> Option<&'static str> {
                    let x = after(w::GENDER_ARTICLES, x).unwrap_or_else(|| x.to_string());
                    if lex.is(w::MALE, &x) {
                        Some("male")
                    } else if lex.is(w::FEMALE, &x) {
                        Some("female")
                    } else {
                        None
                    }
                };
                // A voice named in the list: "la deuxième", "la voix
                // d'homme", "l'autre", "la suivante".
                let named = |rest: &str| -> Option<usize> {
                    if lex.is(w::NEXT_VOICE, rest) {
                        return match self
                            .listened
                            .and_then(|l| shown.iter().position(|&v| v == l))
                        {
                            Some(k) => shown.get(k + 1).copied(),
                            None => shown.first().copied(),
                        };
                    }
                    if lex.is(w::OTHER_VOICE, rest) {
                        return shown.iter().copied().find(|&i| Some(i) != self.listened);
                    }
                    if let Some(g) = gender(rest) {
                        return self.by_gender(g);
                    }
                    shown.get(ordinal(lang, rest, shown.len())?).copied()
                };
                if let Some(rest) = after(w::LISTEN_LEAD, &u) {
                    let i = named(&rest)?;
                    return Some(Spoken::Input(Input::Action(format!("listen-{i}"))));
                }
                if lex.is(w::THAT_ONE, &u) {
                    let i = self.listened?;
                    return Some(Spoken::Input(Input::Action(format!("pick-{i}"))));
                }
                let pick = after(w::PICK_LEAD, &u).unwrap_or_else(|| u.clone());
                if let Some(i) = named(&pick) {
                    return Some(Spoken::Input(Input::Action(format!("pick-{i}"))));
                }
                // A language: its group unfolds ("les voix anglaises").
                let rest = after(w::SHOW_LEAD, &u).unwrap_or_else(|| u.clone());
                let rest = after(w::VOICES_LEAD, &rest).unwrap_or(rest);
                let rest = lex
                    .strip_end(w::VOICES_TAIL, &rest)
                    .filter(|r| !r.is_empty())
                    .unwrap_or(rest);
                if let Some((code, _)) = self
                    .groups()
                    .into_iter()
                    .find(|(c, _)| Self::group_words(c, lang).contains(&rest))
                {
                    return Some(Spoken::Input(Input::Action(format!("group-{code}"))));
                }
            }
            _ => {}
        }
        super::voice::match_spoken(step, said, lang)
    }
}

// ---------------------------------------------------------------- forget

/// `forget_owner_voice`: one trusted confirm, then the print is deleted.
pub struct ForgetDef {
    pub host: Arc<dyn OwnerHost>,
}

struct Forget {
    host: Arc<dyn OwnerHost>,
    lang: Lang,
}

#[async_trait]
impl WorkflowDef for ForgetDef {
    fn name(&self) -> &'static str {
        "forget_owner_voice"
    }
    fn description(&self) -> String {
        mt!(workflows::forget_owner_voice::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::forget_owner_voice::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        _: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        if self.host.facts().await.voice_profile != "present" {
            return Err(mt!(workflows::forget_owner_voice::NO_PRINT));
        }
        Ok(Box::new(Forget {
            host: self.host.clone(),
            lang: ctx.lang,
        }))
    }
}

#[async_trait]
impl Workflow for Forget {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut s = Step::new(
            "owner-forget",
            tr!(lang, owner_voice::DELETE_VOICE_PRINT),
            tr!(lang, owner_voice::DELETE_VOICE_PRINT_TICK),
            Expect::Confirm {
                title: tr!(lang, owner_voice::DELETE_PRINT_RECORDED_SENTENCES),
                check: tr!(lang, owner_voice::UNDERSTAND_ASSISTANT_LISTEN_EVERY),
                confirm: tr!(lang, owner_voice::DELETE),
                cancel: tr!(lang, owner_voice::KEEP),
                decline: false,
                alt: None,
            },
        );
        s.can_back = false;
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match input {
            Input::Confirm(Some(_)) => {
                self.host.delete_print().await.map_err(|e| e.message)?;
                Ok(Next::Done(json!({
                    "deleted": true,
                    "say": tr!(lang, owner_voice::VOICE_PRINT_DELETED),
                })))
            }
            Input::Confirm(None) => Err(tr!(lang, owner_voice::TICK_BOX_CONFIRM)),
            _ => Err(mt!(workflows::owner_voice::USER_ONLY)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
}
