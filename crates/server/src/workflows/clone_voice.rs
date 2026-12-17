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

//! `clone_voice`: the New voice flow of the app (`src/screens/newVoice/`),
//! as a workflow. Same choices, rules and wording:
//!
//! | step | expects | then |
//! |---|---|---|
//! | `mode` | choice: script, free, video, file, designed | the first value missing |
//! | `details` | form: name, language | the first value missing |
//! | `model` | choice among the voice models (not installed / other language: disabled); skipped when one only fits | `record`, `video` or `file` |
//! | `mic` | choice among the microphones, the current one kept by default (skipped with one input, or given up front as `mic`); the choice becomes the app's input | `record` |
//! | `record` | take (recorder, 30 s at most; the script shown in script mode; ends by itself after the user spoke and went quiet, or drops a silent take after 8 s) | `review` |
//! | `video` | form: link, start, end (3 to 20 s) | `video-known` (that exact range was taken before: download memory) or `review` |
//! | `video-known` | choice: `reuse` (default: the stored audio, cut again), `again` (downloaded again, the old audio kept until the new one is complete) | `review` |
//! | `file` | file browser, Finder button, form: path | `range` |
//! | `range` | range over the file (3 to 20 s, playable) | `review` |
//! | `review` | choice: continue, again (player of the reference) | `cleaning`, `transcribing` or `consent` |
//! | `cleaning` | none (cleans, when a cleaner is installed and the setting is on) | `version` |
//! | `version` | choice: cleaned, original (a player for each) | `transcribing` or `consent` |
//! | `transcribing` | none | `transcript` |
//! | `transcript` | text (models that need it, not in script mode) | `consent` |
//! | `consent` | confirm, **user only** (the consent box of the mode) | `cloning` |
//! | `cloning` | none (clones) | `result` |
//! | `result` | choice: listen, finish | done |
//!
//! A ready-made voice (mode `designed`, OmniVoice installed): `mode` →
//! `gallery` (choice of [`cs_engine::GALLERY`]'s cards, narrowed by what the
//! user described: "une voix de femme") → `designing` (none: the card's
//! sample, generated the first time) → `playing` (none: it plays) →
//! `audition` (choice: add, replay, other; a player of the sample) →
//! `details` when the name is not known yet → `cloning` (adopts the sample:
//! no consent, nobody's voice is cloned) → `result`. Its values: `card`
//! (an id) and `voice` (a description, ids of `slots::is_look_id`).
//!
//! Its values (mode, name, language, model) may come at any step and in
//! any order ([`super::slots`], `fill`): the step shown is always the first
//! one still missing a value, and its prompt asks only for that.
//!
//! Rules kept from the app: a take is trimmed and cut at a pause by the
//! host and refused under 3 s of speech; a video or file range is 3 to 20
//! s and kept whole; the model must be installed and speak the language;
//! changing the language after a scripted take drops it; the transcript is
//! checked only for models that need one (script mode sends the script as
//! fallback); cancelling removes the reference.

use async_trait::async_trait;
use cs_engine::design::{Age, Gender, Pitch, VoiceSpec};
use cs_engine::{DesignedPreview, GALLERY, GalleryCard, ModelId, ModelInfo, VoiceMeta};
use cs_lang::mt;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

use super::browser::FileBrowser;
use super::params::{ConfirmField, ConfirmOutcome, Param, Source as ParamSource, Ty};
use super::slots::{self, ReadCtx};
use super::{
    Ctx, Expect, Field, Input, Next, Opt, Step, VoiceOrder, VoiceText, Workflow, WorkflowDef, voice,
};
use crate::audio_devices::{AudioDevice, DeviceKind, Match, SwitchFor, Target, match_device};
use crate::reference::{
    AutoEnd, CleaningOffer, HostClip, MAX_RANGE_SECS, MAX_TAKE_SECS, MIN_RANGE_SECS, ProbedFile,
    ReferenceFacts, ReferenceKind,
};
use crate::stage::Consent;
use crate::stage::protocol::Node;
use cs_lang::{Lang, tr, trn};

/// The voice languages (ids). Each one's script to read and first words
/// are in its own language file (`clone_voice.script`, `first_words`:
/// `src/lib/scripts.ts`, checked by a test).
pub const LANGUAGES: &[&str] = &["fr", "en", "de", "es", "it", "pt", "nl"];

/// The languages in which the ready-made voices were measured (the trial
/// of 2026-11-21, `design.rs`).
pub const DESIGN_CHECKED: &[&str] = &["fr", "en"];

/// The first words of a new voice, in its language (English's when the
/// language has none).
fn first_words(language: &str) -> String {
    tr!(Lang::from_code(language), clone_voice::FIRST_WORDS)
}

/// A voice language's name, in `lang`.
fn lang_name(id: &str, lang: Lang) -> String {
    super::language_name(lang, id).unwrap_or_else(|| id.to_string())
}

/// The text to read in a voice language.
pub fn script(id: &str) -> Option<String> {
    LANGUAGES
        .contains(&id)
        .then(|| tr!(Lang::from_code(id), clone_voice::SCRIPT))
}

/// "1:05.3", "65", "1:02:03" in seconds.
/// What to do with a video or audio link, as the words say: `isolate` (the
/// voices separated, one chosen) or `range` (an excerpt; also when two
/// times are given, "from 1:05 to 1:15"). `None`: not said.
pub fn link_use_said(lang: Lang, text: &str) -> Option<&'static str> {
    use cs_lang::lex::clone_voice::link_use as w;
    let lex = cs_lang::lexicon(lang);
    if lex.has(w::ISOLATE, text) {
        return Some(LINK_ISOLATE);
    }
    if lex.has(w::RANGE, text) || said_range(text).is_some() {
        return Some(LINK_RANGE);
    }
    None
}

/// The two clock times said in `text` ("1:05" … "1:15"), in order: a word
/// holding a colon that reads as a time. `None` unless exactly two.
pub fn said_range(text: &str) -> Option<(String, String)> {
    let times: Vec<String> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_digit()))
        .filter(|w| w.contains(':') && parse_time(w).is_some())
        .map(String::from)
        .collect();
    match times.as_slice() {
        [a, b] => Some((a.clone(), b.clone())),
        _ => None,
    }
}

/// [`link_use_said`]'s values, and the parameter's options.
pub const LINK_ISOLATE: &str = "isolate";
pub const LINK_RANGE: &str = "range";

pub fn parse_time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    if s.is_empty() {
        return None;
    }
    let mut total = 0.0;
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    for (i, p) in parts.iter().enumerate() {
        let v: f64 = p
            .trim()
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite() && *v >= 0.0)?;
        if i > 0 && v >= 60.0 {
            return None;
        }
        total = total * 60.0 + v;
    }
    Some(total)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Script,
    Free,
    Video,
    File,
    /// A ready-made voice (OmniVoice's voice design).
    Designed,
}

impl Mode {
    fn from_id(s: &str) -> Option<Self> {
        match s {
            "script" => Some(Self::Script),
            "free" => Some(Self::Free),
            "video" => Some(Self::Video),
            "file" => Some(Self::File),
            "designed" => Some(Self::Designed),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Free => "free",
            Self::Video => "video",
            Self::File => "file",
            Self::Designed => "designed",
        }
    }
}

// ---------------------------------------------------------------- ready-made voices

/// "Femme · jeune adulte · voix grave": a card's label, from its spec (the
/// React UI builds the same from `src/i18n/`).
pub fn spec_label(spec: &VoiceSpec, lang: Lang) -> String {
    let female = spec.gender == Gender::Female;
    let mut parts = vec![if female {
        tr!(lang, clone_voice::look::WOMAN)
    } else {
        tr!(lang, clone_voice::look::MAN)
    }];
    if let Some(a) = spec.age {
        parts.push(match a {
            Age::Child => tr!(lang, clone_voice::look::CHILD),
            Age::Teenager => tr!(lang, clone_voice::look::TEENAGER),
            Age::YoungAdult => tr!(lang, clone_voice::look::YOUNG_ADULT),
            Age::MiddleAged => tr!(lang, clone_voice::look::MIDDLE_AGED),
            Age::Elderly if female => tr!(lang, clone_voice::look::ELDERLY_FEMALE),
            Age::Elderly => tr!(lang, clone_voice::look::ELDERLY_MALE),
        });
    }
    if let Some(p) = spec.pitch {
        parts.push(match p {
            Pitch::VeryLow => tr!(lang, clone_voice::look::VERY_LOW),
            Pitch::Low => tr!(lang, clone_voice::look::LOW),
            Pitch::Moderate => tr!(lang, clone_voice::look::MODERATE),
            Pitch::High => tr!(lang, clone_voice::look::HIGH),
            Pitch::VeryHigh => tr!(lang, clone_voice::look::VERY_HIGH),
        });
    }
    parts.join(" · ")
}

/// Whether a card fits a description (`slots::is_look_id` ids): every
/// attribute said is the card's.
fn card_fits(c: &GalleryCard, look: &[String]) -> bool {
    look.iter().all(|w| match w.as_str() {
        "female" => c.spec.gender == Gender::Female,
        "male" => c.spec.gender == Gender::Male,
        "young-adult" => c.spec.age == Some(Age::YoungAdult),
        "middle-aged" => c.spec.age == Some(Age::MiddleAged),
        "elderly" => c.spec.age == Some(Age::Elderly),
        "low" => matches!(c.spec.pitch, Some(Pitch::Low | Pitch::VeryLow)),
        "high" => matches!(c.spec.pitch, Some(Pitch::High | Pitch::VeryHigh)),
        _ => false,
    })
}

/// A description given as values: ids, or words read like speech.
fn parse_look(lang: Lang, s: &str) -> Option<Vec<String>> {
    let ids: Vec<String> = s
        .split([',', ' '])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    let known = |w: &str| slots::is_look_id(w);
    if !ids.is_empty() && ids.iter().all(|w| known(w)) {
        return Some(ids);
    }
    let v = slots::read(
        s,
        &ReadCtx {
            lang,
            asks_name: false,
            at_details: false,
            shown_name: "",
            shown_language: "",
            models: Vec::new(),
            designed: true,
        },
    )?;
    Some(
        v.get("voice")?
            .as_str()?
            .split(',')
            .map(String::from)
            .collect(),
    )
}

/// "la troisième", "écoute la deuxième voix": the n-th of `count`, or
/// `None` when the utterance is anything more (words around it:
/// `clone_voice.ordinal_fillers`).
fn ordinal_pick(lang: Lang, text: &str, count: usize) -> Option<usize> {
    let lex = cs_lang::lexicon(lang);
    let u = super::voice::normalise(text);
    let words: Vec<&str> = u.split(' ').filter(|w| !w.is_empty()).collect();
    if words.is_empty() || words.len() > 5 {
        return None;
    }
    let mut n = None;
    for w in words {
        let k = lex
            .ordinal(w)
            .map(|k| k as usize)
            .or_else(|| w.parse::<usize>().ok().filter(|k| (1..=99).contains(k)));
        if let Some(k) = k {
            if n.is_some() {
                return None;
            }
            n = Some(k);
        } else if lex.is_last(w) {
            if n.is_some() {
                return None;
            }
            n = Some(count);
        } else if !lex.word(cs_lang::lex::clone_voice::ORDINAL_FILLERS, w) {
            return None;
        }
    }
    n.filter(|k| (1..=count).contains(k)).map(|k| k - 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum S {
    /// "Depuis foobar": what is it? (a site, a file, a video)
    Source,
    /// A site: its address.
    SourceAddress,
    /// The page shown is loading or waits for the user to sign in: the
    /// host waits for it to be ready before acting on it.
    PageWait,
    /// A voice note on the page shown, the request naming nobody: whose
    /// discussion to open (asked by the app, opened by the host).
    Discussion,
    /// The discussion is open: its voice notes are searched (further up
    /// when none is shown) and downloaded by the host.
    Collecting,
    /// Several voice notes downloaded: which one ([`CloneVoice::candidates`]).
    Candidates,
    Mode,
    Details,
    Model,
    /// The name given already exists with a model ticked: overwrite it
    /// (a trusted click), keep both under another name, or cancel.
    Conflict,
    /// A model whose cloning needs a Hugging Face token: how to get one
    /// (the token is typed in the settings only).
    Token,
    /// The install of what a model needs to clone: confirmed on a card,
    /// then waited for; the model step goes on with it selected.
    ModelInstall,
    Mic,
    Record,
    Video,
    /// A link and no excerpt said: isolate its voices, or choose an excerpt?
    VideoWay,
    /// The voices are isolated: hands over to `isolate_voices`.
    ToIsolation,
    VideoKnown,
    File,
    Range,
    Gallery,
    Designing,
    Playing,
    Audition,
    Review,
    Cleaning,
    Version,
    Transcribing,
    Transcript,
    Consent,
    Cloning,
    /// Plays a test sentence in the newly cloned voice before showing the result.
    Testing,
    Result,
}

impl S {
    fn is_progress(self) -> bool {
        matches!(
            self,
            Self::Cleaning
                | Self::Transcribing
                | Self::Cloning
                | Self::Testing
                | Self::Designing
                | Self::Playing
                | Self::ModelInstall
                | Self::ToIsolation
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Early,
    Late,
    Closed,
}

struct File {
    path: PathBuf,
    info: ProbedFile,
    source: String,
}

pub struct CloneVoice {
    lang: Lang,
    at: S,
    history: Vec<S>,
    mode: Option<Mode>,
    /// The name shown (a default until the user gives one).
    name: String,
    /// Pre-filled confirmation state for confirming or correcting the voice name.
    name_field: ConfirmField,
    /// The user gave (or confirmed) the name, the language.
    name_known: bool,
    language: String,
    language_known: bool,
    /// True when the user asked to change the detected language on `details`.
    ask_language: bool,
    /// The model, once known: given by the user, or the default cloning model.
    model: Option<ModelId>,
    model_given: bool,
    /// True when the user explicitly opened the model chooser (`act-change-model`
    /// or `choose_model: true`).
    choose_model: bool,
    /// True once the automatic end-of-clone test sentence ran (`S::Testing`).
    tested: bool,
    /// The model whose cloning the token step or the install is about.
    cloning_for: Option<ModelId>,
    browser: FileBrowser,
    /// In the order shown: the current model first, then those that can
    /// make the voice, then the others.
    models: Vec<ModelInfo>,
    /// The current voice model (`WorkflowHost::current_voice_model`).
    current_model: Option<ModelId>,
    reference: Option<ReferenceFacts>,
    url: String,
    start: String,
    end: String,
    path: String,
    file: Option<File>,
    cleaning: CleaningOffer,
    cleaned_by: Option<String>,
    notice: Option<String>,
    transcript: String,
    consent: Option<Consent>,
    voice: Option<VoiceMeta>,
    /// More models ticked after `model`: one voice is made with each, from
    /// the same recording, after the first ([`Self::chosen_models`]).
    also: Vec<ModelId>,
    /// The model step's boxes as the user ticks them, before Continue.
    ticked: Option<Vec<ModelId>>,
    /// What each model ticked made, in order: the voice and its clone time,
    /// or why it failed. The first voice made is `voice`.
    made: Vec<(ModelId, Result<VoiceMeta, String>)>,
    /// The recording is kept with the voices made (the consent step's box,
    /// ticked by default; only a click unticks it).
    keep_original: bool,
    /// What to do with the link (`LINK_ISOLATE`, `LINK_RANGE`): said up
    /// front, chosen on the step, or implied by a range given.
    link_use: Option<&'static str>,
    /// The voices of a link can be isolated here (the host has the
    /// isolation): else the excerpt is the only way.
    can_isolate: bool,
    /// Ready-made voices: OmniVoice is installed.
    design_ok: bool,
    /// The cards that fit what the user described, `None`: all.
    look: Option<Vec<&'static str>>,
    card: Option<&'static str>,
    /// The card's sample, in `language`, once generated.
    preview: Option<DesignedPreview>,
    /// The user chose to add the card heard.
    accepted: bool,
    /// The microphones, as listed when the workflow started.
    mics: Vec<AudioDevice>,
    /// The microphone for the take is settled (chosen, kept, or the only
    /// one).
    mic_done: bool,
    mic_name: Option<String>,
    /// The description, as the user gave it, for "Compris :".
    look_words: Option<String>,
    /// Handed over by `isolate_voices`: (result id, voice number). Its
    /// reference is ready; the take steps and the cleaning are skipped
    /// (the separator already removed the music).
    isolated: Option<(String, u32)>,
    /// Handed over by `audio_workbench`: the edited clip is the reference,
    /// ready; the take steps and the cleaning are skipped as for an
    /// isolated voice (the editor has its own "reduce the noise").
    prepared: bool,
    /// Handed over by `audio_workbench` with a span of a file longer than a
    /// reference may be: the range step starts on it (at most 20 s of it).
    range_preset: Option<(f64, f64)>,
    /// The download memory's answer for the link and range given, and the
    /// range (`video-known`).
    video_recall: Option<cs_engine::downloads::VideoRecall>,
    video_range: (f64, f64),
    /// Shown once on the review step: the audio reused, or downloaded
    /// again and why.
    import_note: Option<String>,
    /// The source the user named that code cannot place ("depuis
    /// foobar"): asked first ([`S::Source`]).
    source_word: Option<String>,
    /// Voice notes downloaded to choose from (`downloads: "last:N"`), with
    /// what was measured on each, and the one recommended by
    /// `cs_engine::note_quality::recommend`.
    candidates: Vec<(File, Option<cs_engine::note_quality::NoteQuality>)>,
    recommended: Option<usize>,
    /// The reference comes from voice notes of the page shown: "un autre
    /// vocal" goes back to them (or collects more).
    page_source: bool,
    /// The notes already taken, to say so on the choice step.
    tried: Vec<usize>,
    /// Whose discussion to open is still to be asked ([`S::Discussion`]).
    who_needed: bool,
    /// The discussions offered on that step (the page's rows, or the
    /// matches of a name): the site's data, shown to the user only.
    who_rows: Vec<String>,
    /// Why the name given did not open a discussion.
    who_notice: Option<String>,
    /// A listed discussion near the name heard, asked about (first row,
    /// in the name field).
    who_guess: Option<String>,
    /// The last way the user asked to open one, for Try again.
    who_last: Option<WhoTry>,
    /// The page must be ready before the host acts on it ([`S::PageWait`]).
    page_wait: bool,
    /// The person the request named (read in code): opened once the page
    /// is ready.
    person: Option<String>,
    /// The user has chosen to open the discussion on the page themselves.
    who_self: bool,
    /// The discussion is open: its notes are to be searched
    /// ([`S::Collecting`]).
    notes_due: bool,
    /// That search goes on further up from where the last one stopped.
    notes_further: bool,
    /// How the last search ended without a note (the discussion step then
    /// offers to look further up or another discussion).
    notes_failed: Option<super::NotesOutcome>,
    /// When the discussion was opened (the search's log).
    opened_at: Option<std::time::Instant>,
    /// A name heard (not typed) found no discussion: said once; the next
    /// ones keep the step as it is.
    heard_missed: bool,
    /// A discussion is open on the messaging site shown and nobody was
    /// named: the sources offer it (`page`).
    page_chat: bool,
    /// The messaging site to open before waiting for it ([`S::PageWait`]),
    /// when it is not the one shown.
    open_first: Option<String>,
    /// The person this clone request named, kept for a site chosen at the
    /// mode step.
    person_named: Option<String>,
    /// The host can show a messaging site (the mode step offers them).
    opens_sites: bool,
    /// Made again from the recording kept with one of the user's voices
    /// (`from_voice`): its reference is ready, as for an isolated voice.
    from_voice: Option<FromVoice>,
    /// The user's voices when the workflow started: a name and a model
    /// already there are a conflict ([`S::Conflict`]).
    voices: Vec<VoiceMeta>,
    /// The voice the assistant speaks with, said before it is overwritten.
    assistant_voice: Option<String>,
    /// The user's click on the overwrite step: the name (its key) and the
    /// voices it replaces. Only valid while the name and the conflicts are
    /// still those ([`Self::replace_for`]).
    overwrite: Option<(String, Vec<String>)>,
    /// Resume consent after a late name confirmation or name conflict,
    /// without reviewing or cleaning the same reference again.
    conflict_resume: Option<S>,
}

/// Seconds as shown beside a voice made ("12.3", "12,3"); unknown: "?".
fn secs_text(lang: Lang, secs: Option<f64>) -> String {
    secs.map(|s| cs_lang::decimal(lang, s, 1))
        .unwrap_or_else(|| "?".into())
}

/// The voice models a value names (a list, or ids or names separated by
/// commas), among those known, in order.
fn model_ids(v: &Value, models: &[ModelInfo]) -> Vec<ModelId> {
    let items: Vec<String> = match v {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(String::from))
            .collect(),
        Value::String(s) => s.split(',').map(String::from).collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for i in items.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
        if let Some(m) = models.iter().find(|m| {
            m.id.as_str() == i || option_key(m.id.as_str()) == i || m.name.eq_ignore_ascii_case(i)
        }) && !out.contains(&m.id)
        {
            out.push(m.id);
        }
    }
    out
}

/// The voice whose kept recording is the reference (`from_voice`).
struct FromVoice {
    id: String,
    name: String,
    /// Its model: not offered again (the point is another model).
    model: ModelId,
    secs: f64,
}

/// A name said alone, without a pattern ("open the discussion with …"),
/// longer than this is a sentence, not a name: never searched on the page.
pub const MAX_HEARD_NAME_WORDS: usize = 5;

/// How the user named the discussion to open.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WhoTry {
    /// A row of the page they pressed (its title).
    Row(String),
    /// A name typed or said.
    Named(String),
}

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "clone_voice"
    }

    /// Its values (source, name, language, model) are not asked again
    /// after the app closed; the consent always is.
    fn resumable(&self) -> bool {
        true
    }

    fn description(&self) -> String {
        mt!(workflows::clone_voice::DESCRIPTION)
    }

    fn intents(&self) -> &'static [super::route::Intent] {
        &[super::route::Intent::Clone]
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Default, Param, Source as S, Ty};
        const P: &[Param] = &[
            Param::new("files", Ty::Files, "file").from(&[S::Context, S::Request]),
            Param::new("name", Ty::VoiceName, "details")
                .from(&[S::Args, S::Request])
                .said(),
            Param::new("model", Ty::VoiceModel, "model")
                .from(&[S::Args, S::Request])
                .said(),
            Param::new("language", Ty::Language, "details")
                .options(LANGUAGES)
                .from(&[S::Args, S::Request, S::Default])
                .said()
                .default(Default::Language { with: "name" }),
            Param::new("mode", Ty::Choice, "mode")
                .options(&["script", "free", "video", "file", "designed"]),
            // A video or audio link, and what to do with it: isolate its
            // voices (handed to `isolate_voices`) or choose an excerpt.
            // A range given (start and end) is an excerpt.
            Param::new("url", Ty::Url, "video").from(&[S::Args, S::Request]),
            Param::new("link_use", Ty::LinkUse, "video-way")
                .options(&[LINK_ISOLATE, LINK_RANGE])
                .from(&[S::Args, S::Request]),
            Param::new("start", Ty::Text, "video"),
            Param::new("end", Ty::Text, "video"),
            // The voice notes of the discussion open on the page shown.
            Param::new("from_page", Ty::Flag, "mode"),
            // Whose discussion to open on a messaging site (not the new
            // voice's name, which defaults to it).
            Param::new("person", Ty::Person, "discussion").from(&[S::Args]),
            // The messaging site the voice comes from (a descriptor): the
            // workflow opens it when it is not the one shown.
            Param::new("site", Ty::Site, "page-wait").from(&[S::Args, S::Request]),
            // One of the user's voices whose kept recording is the
            // reference: the voice made again with another model.
            Param::new("from_voice", Ty::Voice, "mode").from(&[S::Args]),
            // Several models ticked at once: one voice made with each.
            Param::new("models", Ty::VoiceModels, "model").from(&[S::Args, S::Request]),
            Param::new("consent", Ty::Choice, "consent")
                .required()
                .user_only(),
            // Keep the recording with the voice (ticked by default): a
            // choice about the person recorded, by click only, never
            // remembered between clones.
            Param::new("keep_original", Ty::Flag, "consent").user_only(),
        ];
        P
    }
    fn args_help(&self) -> String {
        mt!(workflows::clone_voice::ARGS)
    }

    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn super::Workflow>, String> {
        // The file in context (the parameters: the picker's selection, the
        // file chosen last, when referred to): its first range, as if given
        // (nothing about it comes from the model).
        let mut given = args.clone();
        let marked = given.remove("selection") == Some(Value::Bool(true));
        let file = args
            .get("files")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(std::path::PathBuf::from);
        given.remove("files");
        if marked && file.is_none() {
            return Err(mt!(workflows::clone_voice::NO_SELECTION));
        }
        if let Some(path) = file {
            let info = ctx
                .host
                .probe_file(&path)
                .await
                .map_err(|e| e.shown(ctx.lang))?;
            given.insert("path".into(), path.to_string_lossy().into_owned().into());
            given.insert("start".into(), 0.0.into());
            given.insert("end".into(), info.duration_secs.min(MAX_RANGE_SECS).into());
        }
        let args = &given;
        let s = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        let voices = ctx.host.voices().await;
        let default_name = default_name(&voices, ctx.lang);
        let mut language = ctx.host.default_language().await;
        if let Some(l) = s("language") {
            language = slots::language_id(l)
                .filter(|id| LANGUAGES.contains(id))
                .ok_or_else(|| {
                    mt!(
                        workflows::clone_voice::UNKNOWN_LANGUAGE,
                        given = format!("{l:?}"),
                        languages = LANGUAGES.join(", ")
                    )
                })?
                .into();
        }
        if !LANGUAGES.contains(&language.as_str()) {
            language = "en".into();
        }
        // A voice message on a web page: only once it is downloaded.
        let page_args = s("download").is_some()
            || s("downloads").is_some()
            || args.get("from_page").and_then(Value::as_bool) == Some(true);
        if matches!(s("mode"), Some("page" | "web" | "website")) && !page_args {
            return Err(site_first());
        }
        let mut source_word = None;
        let classify = |w: &str| classify_source(ctx.lang, w);
        let source_kind = s("source").map(classify);
        match source_kind {
            Some(SourceKind::Site) if !page_args => return Err(site_first()),
            Some(SourceKind::Unknown) => source_word = s("source").map(String::from),
            _ => {}
        }
        let mut mode = match s("mode") {
            Some("page" | "web" | "website") => Some(Mode::File),
            Some(m) => Some(Mode::from_id(m).ok_or_else(|| mt!(workflows::clone_voice::BAD_MODE))?),
            None => None,
        };
        if mode.is_none() {
            mode = match source_kind {
                // "Clone my voice" / microphone: default straight to reading
                // the short script (no mode menu friction; Back still reaches mode).
                Some(SourceKind::Mic) => Some(Mode::Script),
                Some(SourceKind::File) => Some(Mode::File),
                Some(SourceKind::Video) => Some(Mode::Video),
                Some(SourceKind::Designed) => Some(Mode::Designed),
                _ => None,
            };
        }
        if source_word.is_some() {
            // Asked first; nothing guessed from it.
            mode = None;
        }
        if s("card").is_some() || s("voice").is_some() {
            mode = Some(Mode::Designed);
        }
        // A link given as the source is the video's link.
        let source_link = s("source").and_then(|w| media_link(ctx.lang, w));
        if s("url").is_some() || source_link.is_some() {
            mode = Some(Mode::Video);
        }
        if s("path").is_some() || s("download").is_some() {
            mode = Some(Mode::File);
        }
        let models = ctx.host.voice_models().await;
        let current_model = ctx.host.current_voice_model().await;
        let model = match s("model") {
            Some(m) => Some(
                models
                    .iter()
                    .find(|x| x.id.as_str() == m)
                    .map(|x| x.id)
                    .ok_or_else(|| mt!(workflows::clone_voice::UNKNOWN_MODEL))?,
            ),
            None => None,
        };
        let suggested_name = if source_kind == Some(SourceKind::Mic) {
            my_voice_default_name(&voices, ctx.lang)
        } else if let Some(p) = s("person") {
            cs_engine::voices::normalize_voice_name(p).unwrap_or_else(|_| default_name.clone())
        } else {
            default_name
        };
        let name = match s("name") {
            Some(n) => cs_engine::voices::normalize_voice_name(n).map_err(|e| e.to_string())?,
            None => suggested_name,
        };
        let mics = match ctx.host.audio_devices() {
            Some(h) => h.list().await.map(|l| l.inputs).unwrap_or_default(),
            None => Vec::new(),
        };
        let mut name_field = ConfirmField::new(Some(name.clone()));
        if s("name").is_some() {
            name_field.confirmed = true;
        }
        let mut wf = CloneVoice {
            mic_done: mics.len() <= 1,
            mic_name: None,
            mics,
            lang: ctx.lang,
            at: S::Mode,
            history: Vec::new(),
            mode,
            name_field,
            name,
            name_known: s("name").is_some(),
            language,
            // Sensible default: use the active/detected language without
            // asking again; the user can change it anytime by voice or click.
            language_known: true,
            ask_language: false,
            model_given: model.is_some(),
            model,
            choose_model: args.get("choose_model").and_then(Value::as_bool) == Some(true),
            tested: false,
            browser: FileBrowser::default(),
            models: current_first(models, current_model),
            cloning_for: None,
            current_model,
            reference: None,
            url: s("url")
                .map(String::from)
                .or(source_link)
                .unwrap_or_default(),
            start: s("start").unwrap_or("").into(),
            end: s("end").unwrap_or("").into(),
            path: s("path").unwrap_or("").into(),
            file: None,
            cleaning: ctx.host.cleaning().await,
            cleaned_by: None,
            notice: None,
            transcript: String::new(),
            consent: None,
            voice: None,
            design_ok: false,
            look: None,
            card: None,
            preview: None,
            accepted: false,
            look_words: None,
            isolated: None,
            prepared: false,
            range_preset: None,
            video_recall: None,
            video_range: (0.0, 0.0),
            import_note: None,
            source_word: None,
            candidates: Vec::new(),
            recommended: None,
            page_source: false,
            tried: Vec::new(),
            who_needed: false,
            who_rows: Vec::new(),
            who_notice: None,
            who_guess: None,
            who_last: None,
            page_wait: false,
            person: None,
            who_self: false,
            notes_due: false,
            notes_further: false,
            notes_failed: None,
            opened_at: None,
            heard_missed: false,
            page_chat: args.get("page_chat").and_then(Value::as_bool) == Some(true),
            open_first: None,
            person_named: s("person").map(String::from),
            opens_sites: ctx.host.opens_sites(),
            from_voice: None,
            assistant_voice: ctx.host.assistant_voice().await,
            voices: voices.clone(),
            overwrite: None,
            conflict_resume: None,
            also: Vec::new(),
            ticked: None,
            made: Vec::new(),
            keep_original: true,
            link_use: match s("link_use") {
                Some(LINK_ISOLATE) => Some(LINK_ISOLATE),
                Some(LINK_RANGE) => Some(LINK_RANGE),
                _ => None,
            },
            can_isolate: ctx.host.isolation().is_some(),
        };
        // A range given is an excerpt; a link the importer refuses is
        // asked again, saying why.
        if !wf.start.is_empty() && !wf.end.is_empty() {
            wf.link_use = Some(LINK_RANGE);
        }
        if !wf.url.is_empty()
            && let Some(why) = crate::range_text::link_refusal(ctx.lang, &wf.url)
        {
            wf.notice = Some(why);
            wf.url.clear();
        }
        wf.design_ok = wf
            .models
            .iter()
            .any(|m| m.id.designs_voices() && m.installed);
        if wf.mode == Some(Mode::Designed) {
            if !wf.design_ok {
                return Err(wf.design_refused());
            }
            if wf.model.is_some_and(|m| !m.designs_voices()) {
                return Err(mt!(workflows::clone_voice::DESIGNED_OMNIVOICE));
            }
            let mut values = Map::new();
            for k in ["card", "voice"] {
                if let Some(v) = s(k) {
                    values.insert(k.into(), v.into());
                }
            }
            wf.apply_design_values(&values)?;
        }
        // From the recording kept with one of the user's voices: it is the
        // reference, as it was taken (same consent wording as its source);
        // the voice is made again with another model, the old one stays.
        if let Some(said) = s("from_voice") {
            wf.use_voice_original(ctx, &voices, said, s("name").is_some())
                .await?;
        }
        if let Some(list) = args.get("models") {
            wf.tick_models(&model_ids(list, &wf.models))?;
        }
        wf.resolve_model();
        if let Some(m) = wf.model
            && !wf.usable().contains(&m)
        {
            return Err(mt!(
                workflows::clone_voice::MODEL_CANNOT,
                model = m.display_name()
            ));
        }
        if let Some(m) = s("mic") {
            let i = wf.mic_index(m)?;
            wf.use_mic(ctx, i).await?;
        }
        // From `isolate_voices`: that voice's reference becomes the one
        // prepared, as a video excerpt (same consent wording).
        let isolated_voice = args.get("isolated_voice").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        });
        if let (Some(id), Some(n)) = (s("isolation"), isolated_voice) {
            let host = ctx
                .host
                .isolation()
                .ok_or_else(|| mt!(workflows::clone_voice::NO_ISOLATION))?;
            let n = u32::try_from(n).map_err(|_| "bad voice number")?;
            let r = host.use_voice(id, n).await.map_err(|e| e.shown(ctx.lang))?;
            wf.mode = Some(Mode::Video);
            wf.reference = Some(r);
            wf.isolated = Some((id.to_string(), n));
            if s("name").is_none() {
                wf.name = tr!(ctx.lang, clone_voice::ISOLATED_NAME, n = n);
                wf.name_field = ConfirmField::new(Some(wf.name.clone()));
            }
            wf.resolve_model();
        }
        // From `audio_workbench`: the edited clip is the reference, as a
        // file excerpt (same consent wording).
        if let Some(session) = s("edited") {
            let host = ctx
                .host
                .editing()
                .ok_or_else(|| mt!(workflows::clone_voice::NO_EDITOR))?;
            let r = host
                .use_as_reference(session)
                .await
                .map_err(|e| e.shown(ctx.lang))?;
            wf.mode = Some(Mode::File);
            wf.reference = Some(r);
            wf.prepared = true;
            wf.resolve_model();
        }
        // From `audio_workbench`, a span longer than a reference: the file
        // at its range step, the span preselected (20 s of it at most).
        let num = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(parse_time)))
        };
        // "Clone la voix de ce vocal": the file the page view saved last,
        // at its range step (consent asked there, as for any file).
        // The page's voice notes, chosen and downloaded by the host
        // (`from_page`), or more of them beside the one the model
        // downloaded (`download: "last"` while the page shows others).
        let from_page = args.get("from_page").and_then(Value::as_bool) == Some(true);
        let on_page = ctx.host.page_audio_count().await;
        wf.page_source = from_page || s("download").is_some() || s("downloads").is_some();
        if wf.page_source {
            wf.name_field.confirmed = false;
        }
        // Whose discussion: the person named in this clone request (read
        // in code, `person`), opened by the host; nobody named: the app
        // asks (`ask_person`). Never a name from an earlier request. A host
        // without a page to do it on keeps the model's sequence.
        if let Some(host) = s("open_site").filter(|_| from_page && !wf.prepared) {
            // A messaging site named and not shown: opened first, on the
            // page step, then waited for as below.
            wf.open_first = Some(host.to_string());
            wf.page_wait = true;
            wf.person = s("person").map(String::from);
        } else if from_page && !wf.prepared && ctx.host.page_shown().await {
            // On the page in the app: nothing is done on it before it is
            // ready (loaded, settled, signed in): the run of 2026-11-27 asked
            // "which discussion" two seconds after the navigation, offering
            // the login page's numbered steps.
            wf.page_wait = true;
            wf.person = s("person").map(String::from);
        } else if from_page && !wf.prepared {
            let person = s("person").map(String::from);
            let ask = args.get("ask_person").and_then(Value::as_bool) == Some(true);
            if let Some(p) = &person {
                match ctx.host.open_discussion(p).await {
                    Ok(super::Discussion::Opened) => {}
                    Ok(other) => {
                        wf.who_needed = true;
                        wf.who_last = Some(WhoTry::Named(p.clone()));
                        wf.who_rows = ctx.host.page_rows(WHO_ROWS).await;
                        wf.who_notice = Some(wf.why_not_opened(other, p));
                    }
                    Err(e) => log::info!(
                        "clone_voice: the host cannot open the discussion ({}): the page as it is",
                        e.message
                    ),
                }
            } else if ask && ctx.host.page_shown().await {
                wf.who_needed = true;
                wf.who_rows = ctx.host.page_rows(WHO_ROWS).await;
            }
        }
        if !wf.prepared
            && !wf.who_needed
            && !wf.page_wait
            && (from_page || (s("download").is_some() && on_page >= 2))
        {
            match ctx
                .host
                .collect_page_audio(super::NotesSearch::quiet(MAX_CANDIDATES))
                .await
            {
                Ok(f) if !f.paths.is_empty() => wf.add_candidates(ctx, f.paths).await?,
                Ok(f) if from_page => {
                    let line = f.outcome.line(ctx.lang);
                    return Err(if line.is_empty() {
                        tr!(ctx.lang, clone_voice::NO_LONG_NOTE)
                    } else {
                        line
                    });
                }
                Err(e) if from_page => return Err(e.shown(ctx.lang)),
                _ => {}
            }
        }
        if wf.mode == Some(Mode::File)
            && !wf.prepared
            && wf.candidates.is_empty()
            && wf.file.is_none()
            && s("download").is_some()
        {
            let path = ctx
                .host
                .recent_download()
                .await
                .ok_or_else(|| tr!(ctx.lang, clone_voice::NO_DOWNLOAD))?;
            wf.add_candidates(ctx, vec![path]).await?;
        }
        // Several notes downloaded ("downloads": "last:N", 3 at most): the
        // user chooses, facts measured on each.
        if let Some(n) = s("downloads")
            .and_then(|d| d.strip_prefix("last:"))
            .and_then(|n| n.parse::<usize>().ok())
            .map(|n| n.clamp(1, MAX_CANDIDATES))
        {
            let paths = ctx.host.recent_downloads(n).await;
            if paths.is_empty() {
                return Err(tr!(ctx.lang, clone_voice::NO_DOWNLOAD));
            }
            wf.add_candidates(ctx, paths).await?;
        }
        if wf.mode == Some(Mode::File)
            && !wf.prepared
            && let (Some(p), Some(a), Some(b)) = (s("path"), num("start"), num("end"))
        {
            let path = PathBuf::from(p);
            let info = ctx
                .host
                .probe_file(&path)
                .await
                .map_err(|e| e.shown(ctx.lang))?;
            let source = ctx.stage.register_source(path.clone());
            let a = a.clamp(0.0, info.duration_secs);
            let b = b.clamp(a, info.duration_secs).min(a + MAX_RANGE_SECS);
            wf.range_preset = Some((a, b));
            wf.file = Some(File { path, info, source });
        }
        wf.source_word = source_word;
        let first = wf.first_missing().unwrap_or_else(|| wf.take_step());
        if first != S::Mode && first != S::Source {
            // Back from the first step shown goes to the mode.
            wf.history.push(S::Mode);
        }
        wf.at = first;
        Ok(Box::new(wf))
    }
}

/// The mode step's option for the discussion open on the page.
const PAGE_MODE: &str = "page";
/// The mode step's options for a messaging site: this prefix and the
/// descriptor's id.
const SITE_MODE: &str = "site-";

/// Notes offered at once (`downloads: "last:N"`, `from_page`).
pub const MAX_CANDIDATES: usize = 3;
/// Discussions of the page offered on the step that asks whose voice.
pub const WHO_ROWS: usize = 6;
/// The longest wait for the page to be ready (loading, the user signing in).
pub const PAGE_WAIT_MAX: std::time::Duration = std::time::Duration::from_secs(600);

/// "Utilise un autre vocal", "un autre", "je ne veux pas de cet extrait",
/// "change de vocal", "another one" (`clone_voice.other_note…`).
pub fn is_other_note(lang: Lang, text: &str) -> bool {
    use cs_lang::lex::clone_voice as w;
    let lex = cs_lang::lexicon(lang);
    let u = voice::normalise(text);
    lex.is(w::OTHER_NOTE_ALONE, &u) || lex.has(w::OTHER_NOTE, &u) || lex.has(w::NOT_THIS_NOTE, &u)
}

/// A text listing several ways to say something, separated by "|" (each
/// with the same values), in `lang` and in English: aliases of an option.
fn said_forms(lang: Lang, t: cs_lang::Text, args: &[(&str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in [lang, Lang::English] {
        for f in cs_lang::text(l, t, args).split('|') {
            let f = f.trim().to_string();
            if !f.is_empty() && !out.contains(&f) {
                out.push(f);
            }
        }
    }
    out
}

/// A count of notes said in words ("deux"), else digits.
fn number_word(n: usize, lang: Lang) -> String {
    match n {
        2 | 3 => cs_lang::spell(lang, n as u64),
        n => n.to_string(),
    }
}

/// The facts measured on a note, each with its plain verdict.
pub fn quality_line(q: &cs_engine::note_quality::NoteQuality, lang: Lang) -> String {
    use cs_engine::note_quality::Verdict;
    let w = |v: Verdict| match v {
        Verdict::Good => tr!(lang, clone_voice::quality::GOOD),
        Verdict::Fair => tr!(lang, clone_voice::quality::FAIR),
        Verdict::Poor => tr!(lang, clone_voice::quality::POOR),
    };
    tr!(
        lang,
        clone_voice::quality::LINE,
        speech = format!("{:.0}", q.speech_secs),
        speech_verdict = w(q.speech_verdict()),
        noise_verdict = w(q.noise_verdict()),
        snr = format!("{:.0}", q.snr_db),
        clipping = w(q.clipping_verdict()),
        silence = w(q.silence_verdict())
    )
}

/// Why `clone_voice` does not start for a voice message on a web page
/// before it is downloaded (said to the model).
pub fn site_first() -> String {
    mt!(workflows::clone_voice::SITE_FIRST)
}

/// Where the user said the voice comes from ("depuis X"), as code can
/// place it without guessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// The microphone, the user's own voice: the mode step asks how.
    Mic,
    /// A file on this computer.
    File,
    /// A video or audio link (YouTube, or an https link to a page of
    /// another site that no messaging descriptor describes), or the word
    /// for a video.
    Video,
    /// A ready-made voice.
    Designed,
    /// A web address or a messaging service known by name.
    Site,
    /// Code cannot tell: the workflow asks whether it is a website.
    Unknown,
}

const MEDIA_EXT: &[&str] = &[
    "mp3", "wav", "m4a", "aac", "ogg", "opus", "oga", "flac", "aiff", "aif", "caf", "mp4", "mov",
    "m4v", "mkv", "webm", "amr", "3gp",
];

/// Places the source the user named ("WhatsApp", "mon micro", "foobar"),
/// with the words of `clone_voice.source` (messaging and social services by
/// the name users give them: a voice there is reached through their web
/// page, never as a file).
pub fn classify_source(lang: Lang, raw: &str) -> SourceKind {
    use cs_lang::lex::clone_voice::source as w;
    let lex = cs_lang::lexicon(lang);
    let raw = raw.trim();
    let lower = raw.to_lowercase();
    let n = voice::normalise(raw);
    if lower.contains("youtu") || lex.any_word(w::VIDEO, &n) || media_link(lang, raw).is_some() {
        return SourceKind::Video;
    }
    if raw.contains('/') && !lower.starts_with("http") || raw.contains('\\') {
        return SourceKind::File;
    }
    if let Some(ext) = lower.rsplit('.').next()
        && lower.contains('.')
        && MEDIA_EXT.contains(&ext)
    {
        return SourceKind::File;
    }
    if lex.any_word(w::FILE, &n) {
        return SourceKind::File;
    }
    if lex.any_word(w::MIC, &n) || lex.is(w::ME, &n) || lex.has(w::MY_VOICE, &n) {
        return SourceKind::Mic;
    }
    if lex.has(w::DESIGNED, &n) {
        return SourceKind::Designed;
    }
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lex.any_word(w::SITES, &n)
        || crate::messaging_sites::by_said(lang, raw).is_some()
        || lex.any_word(w::SITE, &n)
        || site_address(raw).is_some()
    {
        return SourceKind::Site;
    }
    SourceKind::Unknown
}

/// `raw` as a media link: an https link with a path (a page, not a bare
/// site) that the importer accepts and no messaging descriptor describes
/// (a messaging site's pages are opened, never downloaded with yt-dlp).
pub fn media_link(lang: Lang, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if !raw.to_ascii_lowercase().starts_with("https://")
        || crate::messaging_sites::by_said(lang, raw).is_some()
    {
        return None;
    }
    let u = url::Url::parse(raw).ok()?;
    if crate::messaging_sites::by_host(u.host_str()?).is_some()
        || (u.path() == "/" && u.query().is_none())
    {
        return None;
    }
    cs_engine::media::parse_media_link(raw).ok()?;
    Some(raw.to_string())
}

/// A site's address as the user gives it ("foobar.com", "https://…"): a
/// public-looking http(s) address, else `None`.
pub fn site_address(raw: &str) -> Option<url::Url> {
    let raw = raw.trim().trim_end_matches(['.', '!', '?']);
    if raw.is_empty() || raw.chars().any(char::is_whitespace) {
        return None;
    }
    let with = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let u = url::Url::parse(&with).ok()?;
    let host = u.host_str()?;
    let tld = host.rsplit('.').next().unwrap_or("");
    (matches!(u.scheme(), "http" | "https")
        && host.contains('.')
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic()))
    .then_some(u)
}

/// The answers to "is \"foobar\" a website?".
pub fn source_options(lang: Lang) -> Vec<Opt> {
    use cs_lang::lex::clone_voice::source as w;
    vec![
        Opt::new("site", tr!(lang, clone_voice::source::SITE))
            .icon("globe")
            .said(lang, w::SAID_SITE),
        Opt::new("file", tr!(lang, clone_voice::source::FILE))
            .icon("file")
            .said(lang, w::SAID_FILE),
        Opt::new("video", tr!(lang, clone_voice::source::VIDEO))
            .icon("video")
            .said(lang, w::SAID_VIDEO),
    ]
}

/// The models in the order the model step shows them: the current model
/// first (even when it cannot clone: shown, disabled, with why), then the
/// installed ones that clone, then the others, each group in the
/// registry's order. Spoken ordinals count the selectable ones only.
pub fn current_first(models: Vec<ModelInfo>, current: Option<ModelId>) -> Vec<ModelInfo> {
    use crate::current::{Role, ordered};
    // The selectable ones before the others (not a "current" rule: what
    // can be picked), then the one rule of every list: the current first.
    let mut models = models;
    models.sort_by_key(|m| !(m.installed && m.clones));
    ordered(
        models,
        &[(Role::InUse, &|m: &ModelInfo| Some(m.id) == current)],
    )
}

/// A size as the stage shows it ("219 MB", "1.2 GB").
pub fn size_text(lang: Lang, bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 {
        tr!(
            lang,
            model_install::GIGABYTES,
            n = cs_lang::decimal(lang, mb / 1000.0, 1)
        )
    } else {
        tr!(
            lang,
            model_install::MEGABYTES,
            n = cs_lang::decimal(lang, mb.max(1.0), 0)
        )
    }
}

use crate::stage::scene::{id_part, id_part_of, option_key, option_unkey};

/// Room left for a model's id in `act-install-…` (node ids: 40 at most).
const ACT_ID_ROOM: usize = 40 - "act-install-".len();

/// The button that completes a model for cloning, from its state: the
/// token's explanation, or the install with its size. `None`: ready, or
/// it does not clone.
fn completion_button(lang: Lang, m: &ModelInfo) -> Option<Node> {
    use cs_engine::{CloneState as C, Component};
    let (id, label, icon) = match m.cloning.as_ref()? {
        C::NeedsToken { .. } | C::NeedsTerms { .. } => (
            format!("act-token-{}", id_part(m.id.as_str(), ACT_ID_ROOM)),
            tr!(lang, clone_voice::model::ENTER_TOKEN, model = m.name),
            "settings",
        ),
        C::NeedsInstall { component, bytes } => (
            format!("act-install-{}", id_part(m.id.as_str(), ACT_ID_ROOM)),
            match component {
                Component::Cloning => tr!(
                    lang,
                    clone_voice::model::INSTALL_CLONING,
                    model = m.name,
                    size = size_text(lang, *bytes)
                ),
                Component::Model => tr!(
                    lang,
                    clone_voice::model::INSTALL_MODEL,
                    model = m.name,
                    size = size_text(lang, *bytes)
                ),
            },
            "download",
        ),
        C::Ready | C::NotSupported => return None,
    };
    Some(
        Node::trusted(id, "button")
            .prop("label", label)
            .prop("tone", "secondary")
            .prop("icon", icon),
    )
}

fn default_name(voices: &[VoiceMeta], lang: Lang) -> String {
    let mut n = voices.len() + 1;
    loop {
        let name = tr!(lang, clone_voice::DEFAULT_NAME, n = n);
        if !voices.iter().any(|v| v.name == name) {
            return name;
        }
        n += 1;
    }
}

/// Proposed name when cloning the user's own voice ("My voice" / "Ma voix"),
/// falling back to `"Voice N"` if already taken.
fn my_voice_default_name(voices: &[VoiceMeta], lang: Lang) -> String {
    let mine = tr!(lang, clone_voice::MY_VOICE_NAME);
    if !voices.iter().any(|v| {
        cs_engine::voices::voice_name_key(&v.name) == cs_engine::voices::voice_name_key(&mine)
    }) {
        return mine;
    }
    default_name(voices, lang)
}

/// Parameter descriptor passed to [`ConfirmField`] when confirming the voice name.
const P_NAME: Param =
    Param::new("name", Ty::VoiceName, "details").from(&[ParamSource::Args, ParamSource::Request]);

fn text(id: &str, s: impl Into<String>) -> Node {
    Node::trusted(id, "text").prop("text", s.into())
}

impl CloneVoice {
    fn go(&mut self, to: S) {
        // Never the consent while the name collides with a voice of a
        // model ticked: the overwrite question comes first.
        let to = if to == S::Consent && self.page_source && !self.name_field.confirmed {
            self.name_field.set_spoken(self.name.clone());
            self.name_known = false;
            self.conflict_resume = Some(S::Consent);
            S::Details
        } else if to == S::Consent && self.conflict_pending() {
            self.conflict_resume = Some(S::Consent);
            S::Conflict
        } else {
            to
        };
        if !self.at.is_progress() {
            self.history.push(self.at);
        }
        self.at = to;
    }

    /// The user's voices of the name given made with a model ticked: what
    /// a new voice would collide with (one name and one model is one
    /// voice).
    fn conflicts(&self) -> Vec<&VoiceMeta> {
        if !self.name_known {
            return Vec::new();
        }
        let models = self.chosen_models();
        let mut out = cs_engine::voices::name_conflicts(&self.voices, &self.name, &models, &[]);
        // In the order of the models ticked.
        out.sort_by_key(|v| models.iter().position(|m| *m == v.model));
        out
    }

    /// A conflict the user has not settled by the overwrite click.
    fn conflict_pending(&self) -> bool {
        let c = self.conflicts();
        !c.is_empty() && !self.overwrite_covers(&c)
    }

    fn overwrite_covers(&self, conflicts: &[&VoiceMeta]) -> bool {
        self.overwrite.as_ref().is_some_and(|(key, ids)| {
            *key == cs_engine::voices::voice_name_key(&self.name)
                && conflicts.iter().all(|c| ids.contains(&c.id))
        })
    }

    /// The voice the voice made with `model` takes the place of: only
    /// after the user's click on the overwrite step.
    fn replace_for(&self, model: ModelId) -> Option<String> {
        let c = self.conflicts();
        if !self.overwrite_covers(&c) {
            return None;
        }
        c.iter().find(|v| v.model == model).map(|v| v.id.clone())
    }

    /// The conflict settled (overwritten, or another name): on to where
    /// the flow was going.
    fn after_conflict(&mut self) {
        match self.conflict_resume.take() {
            Some(next) => self.go(next),
            None => self.advance(),
        }
    }

    fn mode(&self) -> Mode {
        self.mode.unwrap_or(Mode::Script)
    }

    fn cloning_model(&self) -> Option<&ModelInfo> {
        let id = self.cloning_for?;
        self.models.iter().find(|m| m.id == id)
    }

    fn cloning_model_name(&self) -> String {
        self.cloning_model()
            .map(|m| m.name.clone())
            .unwrap_or_default()
    }

    /// The gate page the model's entry declares (never an address from a
    /// model or a page).
    fn gate_page(&self) -> Option<String> {
        self.cloning_model()?
            .gate
            .as_ref()
            .map(|g| g.url.clone())
            .filter(|u| u.starts_with("https://"))
    }

    /// The models again, in the model step's order.
    async fn reload_models(&mut self, ctx: &Ctx<'_>) {
        let models = ctx.host.voice_models().await;
        self.models = current_first(models, self.current_model);
    }

    /// The microphone the words name, among those listed.
    fn mic_index(&self, said: &str) -> Result<usize, String> {
        let lang = self.lang;
        match match_device(lang, said, &self.mics) {
            Match::One(i) => Ok(i),
            Match::Default => self
                .mics
                .iter()
                .position(|m| m.is_default)
                .ok_or_else(|| tr!(lang, clone_voice::mic::NO_DEFAULT)),
            Match::Ambiguous(found) => {
                let names: Vec<&str> = found.iter().map(|&i| self.mics[i].name.as_str()).collect();
                Err(tr!(
                    lang,
                    clone_voice::mic::SEVERAL,
                    names = names.join(", ")
                ))
            }
            _ => {
                let names: Vec<&str> = self.mics.iter().map(|m| m.name.as_str()).collect();
                Err(tr!(
                    lang,
                    clone_voice::mic::UNKNOWN,
                    names = names.join(", ")
                ))
            }
        }
    }

    /// Records with microphone `i`: it becomes the app's input (the Audio
    /// settings path), so the take and the conversation after it use it.
    async fn use_mic(&mut self, ctx: &Ctx<'_>, i: usize) -> Result<(), String> {
        let d = self.mics.get(i).cloned().ok_or("unknown microphone")?;
        if !d.selected {
            let h = ctx
                .host
                .audio_devices()
                .ok_or_else(|| mt!(workflows::clone_voice::NO_MIC_SWITCH))?;
            h.switch(
                DeviceKind::Input,
                Target::Device(d.id.clone()),
                SwitchFor::Take,
            )
            .await
            .map_err(|e| e.shown(self.lang))?;
            for m in &mut self.mics {
                m.selected = m.id == d.id;
            }
        }
        self.mic_name = Some(d.name);
        self.mic_done = true;
        Ok(())
    }

    /// Installed models that speak the language.
    fn usable(&self) -> Vec<ModelId> {
        let old = self.from_voice.as_ref().map(|f| f.model);
        self.models
            .iter()
            .filter(|m| m.installed && m.clones && speaks_installed(m, &self.language))
            .filter(|m| Some(m.id) != old)
            .map(|m| m.id)
            .collect()
    }

    /// `from_voice`: the voice `said` names (its id, or its name as the
    /// user said it), its kept recording made the reference.
    async fn use_voice_original(
        &mut self,
        ctx: &Ctx<'_>,
        voices: &[VoiceMeta],
        said: &str,
        named: bool,
    ) -> Result<(), String> {
        let lang = self.lang;
        let quoted = said.to_string();
        let by_name: Vec<&VoiceMeta> = voices
            .iter()
            .filter(|v| {
                cs_engine::voices::voice_name_key(&v.name)
                    == cs_engine::voices::voice_name_key(said)
            })
            .collect();
        // One name may exist with several models: the voices that keep a
        // recording are the ones to make again from, and voices made from
        // one recording share it (one group): any of them will do.
        let kept: Vec<&VoiceMeta> = by_name
            .iter()
            .copied()
            .filter(|v| v.original.is_some())
            .collect();
        let one_recording = kept.first().is_some_and(|f| {
            kept.iter().all(|v| {
                v.original.as_ref().map(|o| &o.group) == f.original.as_ref().map(|o| &o.group)
                    && f.original.as_ref().is_some_and(|o| !o.group.is_empty())
            })
        });
        let voice = match voices.iter().find(|v| v.id == said) {
            Some(v) => v,
            None => match (by_name.as_slice(), kept.as_slice()) {
                ([one], _) => *one,
                ([], _) => return Err(tr!(lang, clone_voice::from_voice::UNKNOWN, name = quoted)),
                (_, [one]) => *one,
                (_, [first, ..]) if one_recording => *first,
                _ => return Err(tr!(lang, clone_voice::from_voice::SEVERAL, name = quoted)),
            },
        };
        let Some(kept) = voice.original.as_ref() else {
            return Err(tr!(
                lang,
                clone_voice::from_voice::NO_ORIGINAL,
                name = voice.name.clone()
            ));
        };
        if self.model == Some(voice.model) {
            return Err(tr!(
                lang,
                clone_voice::from_voice::SAME_MODEL,
                name = voice.name.clone(),
                model = voice.model.display_name()
            ));
        }
        self.from_voice = Some(FromVoice {
            id: voice.id.clone(),
            name: voice.name.clone(),
            model: voice.model,
            secs: kept.secs,
        });
        self.language = voice.language.clone();
        self.language_known = true;
        if self.usable().is_empty() {
            return Err(tr!(
                lang,
                clone_voice::from_voice::NO_OTHER_MODEL,
                language = lang_name(&voice.language, lang)
            ));
        }
        let o = ctx
            .host
            .use_voice_original(&voice.id)
            .await
            .map_err(|e| e.shown(lang))?;
        self.mode = Some(match o.reference.kind {
            ReferenceKind::Video => Mode::Video,
            ReferenceKind::File => Mode::File,
            ReferenceKind::Recording => Mode::Free,
        });
        self.reference = Some(o.reference);
        self.prepared = true;
        self.transcript = o.transcript;
        self.resolve_model();
        if !named {
            // The model's name is added when the voice is made
            // (`name_for`), so it follows the models ticked.
            self.name = voice.name.clone();
            self.name_field = ConfirmField::new(Some(self.name.clone()));
        }
        Ok(())
    }

    /// A model that cannot make this voice is forgotten; when no model was
    /// given explicitly, the current default voice model (or the first usable
    /// one) is chosen automatically unless the user is making a voice again
    /// with another model (`from_voice`) or explicitly opened the model picker.
    fn resolve_model(&mut self) {
        if self.mode == Some(Mode::Designed) {
            if self.design_ok {
                self.model = self
                    .models
                    .iter()
                    .find(|m| m.id.designs_voices() && m.installed)
                    .map(|m| m.id);
            }
            return;
        }
        let usable = self.usable();
        if self.model.is_some_and(|m| !usable.contains(&m)) {
            self.model = None;
            self.model_given = false;
        }
        if !self.model_given {
            if self.from_voice.is_some() || self.choose_model {
                self.model = match usable.as_slice() {
                    [only] => Some(*only),
                    _ => None,
                };
            } else {
                self.model = self
                    .current_model
                    .filter(|m| usable.contains(m))
                    .or_else(|| usable.first().copied());
            }
        }
    }

    /// The first gathering step whose values are not known yet.
    fn first_missing(&self) -> Option<S> {
        if self.source_word.is_some() {
            Some(S::Source)
        } else if self.page_wait {
            Some(S::PageWait)
        } else if self.notes_due {
            Some(S::Collecting)
        } else if self.who_needed {
            Some(S::Discussion)
        } else if self.candidates.len() >= 2 && self.file.is_none() {
            Some(S::Candidates)
        } else if self.mode.is_none() {
            Some(S::Mode)
        } else if self.mode == Some(Mode::Video)
            && self.reference.is_none()
            && self.isolated.is_none()
            && matches!(self.video_step(), S::VideoWay | S::ToIsolation)
        {
            // Right after the link: isolating hands the link over before
            // anything else is asked (the clone comes back at the details).
            Some(self.video_step())
        } else if self.mode == Some(Mode::Designed) {
            if self.card.is_none() {
                Some(S::Gallery)
            } else if self.preview.is_none() {
                Some(S::Designing)
            } else if !self.accepted {
                Some(S::Audition)
            } else if !self.name_known {
                Some(S::Details)
            } else if self.conflict_pending() {
                Some(S::Conflict)
            } else {
                None
            }
        } else if !(self.name_known && self.language_known) {
            Some(S::Details)
        } else if self.model.is_none() {
            Some(S::Model)
        } else if self.conflict_pending() {
            Some(S::Conflict)
        } else {
            None
        }
    }

    fn complete(&self, at: S) -> bool {
        match at {
            S::Source | S::SourceAddress => self.source_word.is_none(),
            S::Candidates => self.file.is_some(),
            S::Discussion => !self.who_needed,
            S::VideoWay => self.link_use.is_some(),
            S::PageWait => !self.page_wait,
            S::Collecting => !self.notes_due,
            S::Mode => self.mode.is_some(),
            S::Details if self.mode == Some(Mode::Designed) => self.name_known,
            S::Details => self.name_known && self.language_known,
            S::Gallery => self.card.is_some(),
            S::Audition => self.accepted,
            S::Model => self.model.is_some(),
            S::Conflict => !self.conflict_pending(),
            S::Mic => self.mic_done,
            _ => true,
        }
    }

    /// After a gathering answer: the first value still missing, else the
    /// take (or the review, when a take exists).
    fn advance(&mut self) {
        if self.first_missing().is_none()
            && let Some(next) = self.conflict_resume.take()
        {
            self.go(next);
            return;
        }
        let next = self
            .first_missing()
            .unwrap_or(if self.isolated.is_some() || self.prepared {
                self.after_cleaning()
            } else if self.reference.is_some() {
                S::Review
            } else {
                self.take_step()
            });
        if next != self.at {
            self.go(next);
        }
    }

    fn gathering(at: S) -> bool {
        matches!(
            at,
            S::Mode | S::Details | S::Model | S::Gallery | S::Audition
        )
    }

    /// Before any take: every value may change. With a take, only the
    /// name, until the consent; from the consent on, nothing.
    fn phase(&self) -> Phase {
        match self.at {
            S::Consent | S::Cloning | S::Testing | S::Result => Phase::Closed,
            _ if self.reference.is_some() => Phase::Late,
            S::Source
            | S::SourceAddress
            | S::Discussion
            | S::PageWait
            | S::Collecting
            | S::Candidates
            | S::Mode
            | S::Details
            | S::Model
            | S::Conflict
            | S::Token
            | S::ModelInstall
            | S::Mic
            | S::Record
            | S::Video
            | S::VideoWay
            | S::ToIsolation
            | S::VideoKnown
            | S::File
            | S::Range
            | S::Gallery
            | S::Designing
            | S::Playing
            | S::Audition => Phase::Early,
            _ => Phase::Late,
        }
    }

    /// Adds downloaded notes to choose from (probed, measured): with one in
    /// all it is the file, with two or more the choice step comes.
    async fn add_candidates(&mut self, ctx: &Ctx<'_>, paths: Vec<PathBuf>) -> Result<(), String> {
        self.mode = Some(Mode::File);
        let given = paths.len();
        let mut unreadable: Vec<Option<String>> = Vec::new();
        for path in paths {
            if self.candidates.len() >= MAX_CANDIDATES {
                break;
            }
            let info = match ctx.host.probe_file(&path).await {
                Ok(i) => i,
                Err(e) => {
                    // The file's kind and whether it is there; never its name.
                    let ext = path
                        .extension()
                        .map(|e| e.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    log::info!(
                        "clone_voice: a note is unreadable (.{ext}, exists: {}): {}",
                        path.is_file(),
                        e.message
                    );
                    unreadable.push(e.for_user_in(self.lang));
                    continue;
                }
            };
            let quality = ctx.host.note_quality(&path).await.ok();
            let source = ctx.stage.register_source(path.clone());
            self.candidates.push((File { path, info, source }, quality));
        }
        log::info!(
            "clone_voice: {given} note file(s) given, {} offered, {} unreadable",
            self.candidates.len(),
            unreadable.len()
        );
        match self.candidates.len() {
            0 if given == 0 => {
                return Err(tr!(self.lang, clone_voice::candidates::NONE_RECEIVED));
            }
            0 => {
                let line = tr!(self.lang, clone_voice::candidates::UNREADABLE);
                return Err(match unreadable.first().cloned().flatten() {
                    Some(why) => format!("{line} ({why})"),
                    None => line,
                });
            }
            1 => {
                let f = &self.candidates[0].0;
                self.path = f.path.to_string_lossy().into_owned();
                self.file = Some(File {
                    path: f.path.clone(),
                    info: f.info.clone(),
                    source: f.source.clone(),
                });
            }
            _ => {
                self.file = None;
                let q: Vec<_> = self.candidates.iter().filter_map(|c| c.1).collect();
                self.recommended = (q.len() == self.candidates.len())
                    .then(|| cs_engine::note_quality::recommend(&q))
                    .flatten();
            }
        }
        Ok(())
    }

    /// "De quelle discussion voulez-vous cloner une voix ?": a name typed
    /// or said (read in code, never by a model), or one of the page's
    /// discussions pressed.
    fn discussion_step(&self) -> Step {
        let lang = self.lang;
        let mut s = Step::new(
            "discussion",
            tr!(lang, clone_voice::discussion::TITLE),
            tr!(lang, clone_voice::discussion::SAY),
            Expect::Text {
                label: tr!(lang, clone_voice::discussion::LABEL),
                value: self.who_guess.clone().unwrap_or_default(),
            },
        );
        s.name_field = true;
        for (i, r) in self.who_rows.iter().enumerate() {
            let label: String = r.chars().take(80).collect();
            let mut b = Node::trusted(format!("act-row-{i}"), "button")
                .prop("label", label)
                .prop("icon", "voice");
            if i == 0 && self.who_guess.is_some() {
                b = b.prop("tone", "primary");
            }
            s.body.push(b);
        }
        // A way forward after a failure: again, or the user opens it on
        // the page. Before any: one discreet way to open it oneself.
        let failed = self.who_notice.is_some();
        // No note found in the discussion open: further up, or another one.
        if let Some(o) = &self.notes_failed {
            if o.may_look_further() {
                s.body.push(
                    Node::trusted("act-notes-up", "button")
                        .prop("label", tr!(lang, clone_voice::page_notes::MORE_UP))
                        .prop("tone", "secondary")
                        .prop("icon", "voice"),
                );
            }
            s.body.push(
                Node::trusted("act-who-other", "button")
                    .prop("label", tr!(lang, clone_voice::page_notes::OTHER_CHAT))
                    .prop("tone", "secondary")
                    .prop("icon", "voice"),
            );
            // What was found, said instead of the question.
            if let Some(n) = &self.who_notice {
                s.say = n.clone();
            }
        }
        if failed && self.notes_failed.is_none() {
            s.body.push(
                Node::trusted("act-who-retry", "button")
                    .prop("label", tr!(lang, clone_voice::discussion::RETRY))
                    .prop("tone", "secondary")
                    .prop("icon", "bolt"),
            );
        }
        if failed || self.who_self {
            s.body.push(
                Node::trusted("act-who-opened", "button")
                    .prop("label", tr!(lang, clone_voice::discussion::OPENED))
                    .prop("tone", "secondary")
                    .prop("icon", "check"),
            );
        }
        if !self.who_self {
            s.body.push(
                Node::trusted("act-who-page", "button")
                    .prop(
                        "label",
                        if failed {
                            tr!(lang, clone_voice::discussion::SHOW_PAGE)
                        } else {
                            tr!(lang, clone_voice::discussion::PREFER_SELF)
                        },
                    )
                    .prop("tone", "secondary")
                    .prop("icon", "globe"),
            );
        }
        s.notice = self.who_notice.clone();
        s.focus = 1;
        s.can_back = false;
        s.uses_page = true;
        s
    }

    /// Opens the messaging site `host` the voice comes from (the page of
    /// this clone task), 20 s at most; false when it did not open (the mode
    /// step then says why) or the step was cancelled.
    async fn open_site(&mut self, ctx: &Ctx<'_>, host: &str) -> bool {
        let lang = self.lang;
        let site = crate::messaging_sites::label(host);
        let opened = tokio::select! {
            r = tokio::time::timeout(super::voice_message::SITE_OPEN_MAX, ctx.host.open_site_for_task(host)) => r,
            _ = ctx.stop.cancelled() => {
                self.page_wait = false;
                self.page_source = false;
                return false;
            }
        };
        let why = match opened {
            Ok(Ok(())) => {
                log::info!("clone_voice: the messaging site opened");
                ctx.stage.host_update(
                    "answer",
                    json!({"label": tr!(lang, clone_voice::page_wait::LOADING)}),
                );
                return true;
            }
            Ok(Err(e)) => {
                log::info!("clone_voice: the site did not open: {}", e.message);
                e.shown(lang)
            }
            Err(_) => {
                log::info!("clone_voice: the site did not open in time");
                tr!(lang, clone_voice::page_wait::TOO_LONG, site = site.clone())
            }
        };
        self.page_wait = false;
        self.page_source = false;
        self.who_needed = false;
        self.notice = Some(tr!(
            lang,
            clone_voice::page_wait::NOT_OPENED,
            site = site,
            why = why
        ));
        false
    }

    /// Waits until the page is ready (a moment settled, signed in), then
    /// opens the person the request named, or asks whose discussion; a
    /// dialog that asks the user, or ten minutes without the page ready,
    /// end on the question with why.
    async fn wait_for_page(&mut self, ctx: &Ctx<'_>) {
        let lang = self.lang;
        let start = std::time::Instant::now();
        let mut said_sign_in = false;
        let mut last = None;
        let ready = loop {
            if ctx.stop.is_cancelled() {
                // Stopped: off this step (the cancel of the workflow
                // follows), never a wait again.
                self.page_wait = false;
                self.page_source = false;
                return;
            }
            let r = ctx.host.page_readiness().await;
            if last.as_ref() != Some(&r) {
                log::info!("clone_voice: the page is {r:?}");
            }
            match &r {
                super::PageReadiness::Ready => break Ok(()),
                super::PageReadiness::Blocked(b) => break Err(Some(b.clone())),
                super::PageReadiness::SignIn if !said_sign_in => {
                    said_sign_in = true;
                    let t = tr!(lang, clone_voice::page_wait::SIGN_IN);
                    ctx.stage.host_update("answer", json!({"label": t}));
                    ctx.host.say(&t).await;
                }
                super::PageReadiness::Loading if last == Some(super::PageReadiness::SignIn) => {
                    ctx.stage.host_update(
                        "answer",
                        json!({"label": tr!(lang, clone_voice::page_wait::LOADING)}),
                    );
                    said_sign_in = false;
                }
                _ => {}
            }
            last = Some(r);
            if start.elapsed() > PAGE_WAIT_MAX {
                break Err(None);
            }
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        };
        self.page_wait = false;
        self.who_needed = true;
        match ready {
            Err(Some(b)) => {
                self.who_notice =
                    Some(tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks()));
                return;
            }
            Err(None) => {
                self.who_notice = Some(tr!(lang, clone_voice::discussion::FAILED));
                return;
            }
            Ok(()) => {}
        }
        if let Some(p) = self.person.clone() {
            match ctx.host.open_discussion(&p).await {
                Ok(super::Discussion::Opened) => {
                    // Its notes are searched on a step of their own.
                    self.collect_next();
                    return;
                }
                Ok(other) => {
                    self.who_last = Some(WhoTry::Named(p.clone()));
                    self.who_notice = Some(self.why_not_opened(other, &p));
                }
                Err(e) => self.who_notice = Some(e.shown(lang)),
            }
        }
        if self.who_rows.is_empty() {
            self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
        }
    }

    /// The model a button's id part names ([`id_part`]), among those known
    /// (an older spelling: by its name).
    fn model_of_part(&self, part: &str) -> Option<ModelId> {
        id_part_of(part, ACT_ID_ROOM, self.models.iter().map(|m| m.id.as_str()))
            .and_then(|id| self.models.iter().find(|m| m.id.as_str() == id))
            .map(|m| m.id)
            .or_else(|| ModelId::named(part))
    }

    /// Why a discussion did not open, in one line for the step.
    fn why_not_opened(&mut self, d: super::Discussion, name: &str) -> String {
        let lang = self.lang;
        match d {
            super::Discussion::Opened => String::new(),
            super::Discussion::Several(labels) => {
                self.who_rows = labels;
                tr!(lang, clone_voice::discussion::SEVERAL)
            }
            super::Discussion::NotFound => {
                tr!(lang, clone_voice::discussion::NOT_FOUND, name = name)
            }
            super::Discussion::Near(t) => {
                let line = super::near::offer(lang, &t, &mut self.who_rows);
                self.who_guess = Some(t);
                line
            }
            super::Discussion::Blocked(b) => {
                tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks())
            }
            super::Discussion::Failed(why) => {
                log::info!("clone_voice: the discussion did not open ({why})");
                tr!(lang, clone_voice::discussion::FAILED)
            }
        }
    }

    /// Opens the discussion the user named (a row pressed, or a name typed
    /// or said: the host's own match), then collects its notes; on any
    /// failure the step stays, with why in one line and a way forward.
    async fn open_who(&mut self, ctx: &Ctx<'_>, how: WhoTry, heard: bool) -> Result<Next, String> {
        let lang = self.lang;
        self.who_guess = None;
        let (name, opened) = match &how {
            WhoTry::Row(t) => (t.clone(), ctx.host.open_row(t).await),
            WhoTry::Named(n) => {
                let n = cs_lang::trim_heard(n).to_string();
                if n.is_empty() {
                    return Err(tr!(lang, clone_voice::discussion::SAY));
                }
                let r = ctx.host.open_discussion(&n).await;
                (n, r)
            }
        };
        self.who_last = Some(how);
        match opened.map_err(|e| e.shown(lang))? {
            super::Discussion::Opened => self.heard_missed = false,
            super::Discussion::NotFound if heard => {
                // A name heard, not typed: it may have been a remark. Said
                // once, without repeating the words heard; the next ones
                // keep the step as it is.
                if self.who_rows.is_empty() {
                    self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
                }
                log::info!(
                    "clone_voice: no discussion fits the name heard ({} word(s); said before: {})",
                    name.split_whitespace().count(),
                    self.heard_missed
                );
                let line = tr!(lang, clone_voice::notes::HEARD_NOT_FOUND);
                self.who_notice = Some(line.clone());
                if std::mem::replace(&mut self.heard_missed, true) {
                    return Ok(Next::Show);
                }
                return Err(line);
            }
            other => {
                if self.who_rows.is_empty() {
                    self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
                }
                let why = self.why_not_opened(other, &name);
                self.who_notice = Some(why.clone());
                return Err(why);
            }
        }
        self.collect_next();
        self.advance();
        Ok(Next::Show)
    }

    /// The discussion is open (by the host, or by the user on the page):
    /// its notes are searched next, on their own step.
    fn collect_next(&mut self) {
        self.who_needed = false;
        self.who_notice = None;
        self.who_guess = None;
        self.notes_failed = None;
        self.notes_due = true;
        self.opened_at = Some(std::time::Instant::now());
    }

    /// [`S::Collecting`]: the host searches the discussion open (waits for
    /// it to draw its messages, looks further up when none is shown) and
    /// downloads up to [`MAX_CANDIDATES`] notes; none: back to the
    /// discussion step with a line saying exactly why.
    async fn collect_notes(&mut self, ctx: &Ctx<'_>) {
        let lang = self.lang;
        self.notes_due = false;
        let further_up = std::mem::take(&mut self.notes_further);
        let stage = ctx.stage.clone();
        let progress = move |p: super::NotesPhase| {
            let label = match p {
                super::NotesPhase::Looking => tr!(lang, clone_voice::page_notes::LOOKING),
                super::NotesPhase::Up { screen, of } => tr!(
                    lang,
                    clone_voice::page_notes::LOOKING_UP,
                    screen = screen,
                    of = of
                ),
            };
            stage.host_update("answer", json!({"label": label}));
        };
        let search = super::NotesSearch {
            max: MAX_CANDIDATES,
            further_up,
            opened: self.opened_at,
            stop: ctx.stop.clone(),
            progress: std::sync::Arc::new(progress),
        };
        let why = match ctx.host.collect_page_audio(search).await {
            Ok(f) if !f.paths.is_empty() => {
                self.candidates.clear();
                match self.add_candidates(ctx, f.paths).await {
                    Ok(()) => {
                        self.who_needed = false;
                        self.who_notice = None;
                        self.notes_failed = None;
                        return;
                    }
                    Err(why) => Some(why),
                }
            }
            Ok(f) if f.outcome == super::NotesOutcome::Cancelled => None,
            Ok(f) => {
                let line = f.outcome.line(lang);
                self.notes_failed = Some(f.outcome);
                Some(if line.is_empty() {
                    tr!(lang, clone_voice::NO_LONG_NOTE)
                } else {
                    line
                })
            }
            Err(e) => Some(e.shown(lang)),
        };
        self.who_needed = true;
        self.who_notice = why;
        if self.who_rows.is_empty() {
            self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
        }
    }

    /// "J'ai trouvé trois vocaux. Lequel utiliser ?": one row per note,
    /// its player, its length and time, the facts measured, the
    /// recommended one marked.
    fn candidates_step(&self) -> Step {
        let lang = self.lang;
        let count = self.candidates.len();
        let options: Vec<Opt> = self
            .candidates
            .iter()
            .enumerate()
            .map(|(i, (f, q))| {
                let secs = f.info.duration_secs.round() as u64;
                let mut label = tr!(lang, clone_voice::candidates::LABEL, n = i + 1, secs = secs);
                if self.recommended == Some(i) {
                    label.push_str(&tr!(lang, clone_voice::candidates::RECOMMENDED));
                }
                if self.tried.contains(&i) {
                    label.push_str(&tr!(lang, clone_voice::candidates::TRIED));
                }
                let mut o = Opt::new(&format!("cand-{i}"), label).icon("voice");
                if let Some(q) = q {
                    o = o.describe(quality_line(q, lang));
                }
                let secs_s = secs.to_string();
                let aliases = said_forms(
                    lang,
                    cs_lang::texts::clone_voice::candidates::BY_LENGTH,
                    &[("secs", &secs_s)],
                );
                // A length names a note only when no other has it.
                let unique = self
                    .candidates
                    .iter()
                    .filter(|(g, _)| g.info.duration_secs.round() as u64 == secs)
                    .count()
                    == 1;
                if unique {
                    o.aliases.extend(aliases);
                }
                if self.recommended == Some(i) {
                    o = o.said(lang, cs_lang::lex::clone_voice::RECOMMENDED);
                }
                o
            })
            .collect();
        let mut s = Step::new(
            "candidates",
            tr!(lang, clone_voice::candidates::TITLE),
            tr!(
                lang,
                clone_voice::candidates::SAY,
                count = number_word(count, lang)
            ),
            Expect::Choice { options },
        );
        for (i, (f, _)) in self.candidates.iter().enumerate() {
            s.body.push(
                // The clip is the file's source id: the stage plays it
                // whole (not the 20 s of a selection).
                Node::trusted(format!("cand-{i}-play"), "player")
                    .prop("clip", f.source.clone())
                    .prop(
                        "label",
                        tr!(lang, clone_voice::candidates::LISTEN, n = i + 1),
                    )
                    .prop(
                        "durationSecs",
                        f.info
                            .duration_secs
                            .min(cs_engine::media::MAX_WHOLE_LISTEN_SECS),
                    ),
            );
        }
        s.can_back = false;
        s
    }

    fn mode_label(&self, m: Mode) -> String {
        let lang = self.lang;
        match m {
            Mode::Script => tr!(lang, clone_voice::mode::SCRIPT),
            Mode::Free => tr!(lang, clone_voice::mode::FREE),
            Mode::Video => tr!(lang, clone_voice::mode::VIDEO),
            Mode::File => tr!(lang, clone_voice::mode::FILE),
            Mode::Designed => tr!(lang, clone_voice::mode::DESIGNED),
        }
    }

    /// What is understood so far, shown on the step (`details` shows the
    /// name and language in its own fields).
    fn known_line(&self, with_details: bool) -> Option<Node> {
        let mut parts = Vec::new();
        if let Some(m) = self.mode {
            parts.push(self.mode_label(m));
        }
        if with_details && self.name_known {
            parts.push(format!("«\u{a0}{}\u{a0}»", self.name));
        }
        if self.language_known && (with_details || !self.ask_language) {
            parts.push(lang_name(&self.language, self.lang));
        }
        if self.mode == Some(Mode::Designed) {
            if let Some(c) = self.card {
                parts.push(self.label_of(c));
            } else if let Some(l) = &self.look_words {
                parts.push(l.clone());
            }
            if !with_details || !self.language_known {
                parts.push(lang_name(&self.language, self.lang));
            }
        } else if let Some(m) = self.model_info() {
            parts.push(m.name.clone());
        }
        if parts.is_empty() {
            return None;
        }
        Some(
            Node::trusted("wf-known", "text")
                .prop(
                    "text",
                    tr!(self.lang, clone_voice::UNDERSTOOD, what = parts.join(" · ")),
                )
                .prop("tone", "muted"),
        )
    }

    fn voice_of(&self) -> String {
        if self.name_known {
            tr!(self.lang, clone_voice::VOICE_OF, name = self.name)
        } else {
            String::new()
        }
    }

    /// The voice's language named mid-sentence ("en français", "in French").
    fn lang_mid(&self) -> String {
        super::language_name_mid(self.lang, &self.language).unwrap_or_else(|| self.language.clone())
    }

    fn mode_opts(&self) -> Vec<Opt> {
        use cs_lang::lex::clone_voice::modes as w;
        let lang = self.lang;
        let page = self.page_chat.then(|| {
            Opt::new(PAGE_MODE, tr!(lang, clone_voice::mode::PAGE))
                .icon("globe")
                .describe(tr!(lang, clone_voice::mode::PAGE_HELP))
                .said(lang, w::PAGE)
        });
        page.into_iter()
            .chain([
                Opt::new("script", tr!(lang, clone_voice::mode::SCRIPT))
                    .icon("book")
                    .describe(tr!(lang, clone_voice::mode::SCRIPT_HELP))
                    .said(lang, w::SCRIPT),
                Opt::new("free", tr!(lang, clone_voice::mode::FREE))
                    .icon("mic")
                    .describe(tr!(lang, clone_voice::mode::FREE_HELP))
                    .said(lang, w::FREE),
                Opt::new("video", tr!(lang, clone_voice::mode::VIDEO))
                    .icon("video")
                    .describe(tr!(lang, clone_voice::mode::VIDEO_HELP))
                    .said(lang, w::VIDEO),
                Opt::new("file", tr!(lang, clone_voice::mode::FILE))
                    .icon("file")
                    .describe(tr!(lang, clone_voice::mode::FILE_HELP))
                    .said(lang, w::FILE),
                {
                    let o = Opt::new("designed", tr!(lang, clone_voice::mode::CHOOSE_DESIGNED))
                        .icon("sparkle")
                        .describe(tr!(lang, clone_voice::mode::DESIGNED_HELP))
                        .said(lang, w::DESIGNED);
                    if self.design_ok {
                        o
                    } else {
                        o.disabled(self.design_refused())
                    }
                },
            ])
            .chain(self.site_opts())
            .collect()
    }

    /// The messaging sites (their descriptors) a voice note may come from,
    /// last on the mode step: offered when the host can show them and no
    /// discussion of the page is offered already.
    fn site_opts(&self) -> Vec<Opt> {
        if !self.opens_sites || self.page_chat {
            return Vec::new();
        }
        let lang = self.lang;
        crate::messaging_sites::all()
            .into_iter()
            .map(|site| {
                Opt::new(
                    &format!("{SITE_MODE}{}", option_key(&site.id)),
                    tr!(lang, clone_voice::mode::SITE, site = site.name.clone()),
                )
                .icon("globe")
                .describe(tr!(lang, clone_voice::mode::SITE_HELP))
            })
            .collect()
    }

    /// What every ready-made voice step says: synthetic, the licence, and
    /// a warning where the trial did not check the language.
    fn design_notes(&self) -> Vec<Node> {
        let lang = self.lang;
        let mut out = vec![
            text("synthetic", tr!(lang, clone_voice::design::SYNTHETIC)),
            Node::trusted("licence", "text")
                .prop("text", tr!(lang, clone_voice::design::LICENCE))
                .prop("tone", "muted"),
        ];
        if !DESIGN_CHECKED.contains(&self.language.as_str()) {
            out.push(
                Node::trusted("unchecked", "notice")
                    .prop("tone", "warning")
                    .prop("text", tr!(lang, clone_voice::design::UNCHECKED)),
            );
        }
        out
    }

    fn design_refused(&self) -> String {
        tr!(self.lang, clone_voice::design::REFUSED)
    }

    /// The cards shown: all, or those that fit the description.
    fn shown_cards(&self) -> Vec<&'static GalleryCard> {
        GALLERY
            .iter()
            .filter(|c| self.look.as_ref().is_none_or(|l| l.contains(&c.id)))
            .collect()
    }

    fn label_of(&self, card: &str) -> String {
        cs_engine::gallery_card(card)
            .map(|c| spec_label(&c.spec, self.lang))
            .unwrap_or_else(|| card.to_string())
    }

    /// The name the details step shows: the card's label until the user
    /// names a ready-made voice.
    fn shown_name(&self) -> String {
        match (self.mode, self.card, self.name_known) {
            (Some(Mode::Designed), Some(c), false) => self.label_of(c),
            _ => self.name.clone(),
        }
    }

    fn set_card(&mut self, card: &'static str) {
        if self.card != Some(card) {
            self.card = Some(card);
            self.preview = None;
            self.accepted = false;
            if !self.name_known {
                self.name_field = ConfirmField::new(Some(self.label_of(card)));
            }
        }
    }

    /// `card` and `voice`, checked: the card (when one is named or only one
    /// fits) and the cards that fit the description.
    #[allow(clippy::type_complexity)]
    fn check_design_values(
        &self,
        values: &Map<String, Value>,
    ) -> Result<(Option<&'static str>, Option<(Vec<&'static str>, String)>), String> {
        let lang = self.lang;
        let mut card = None;
        let mut look = None;
        if let Some(v) = values.get("card") {
            let s = v.as_str().map(str::trim).unwrap_or("");
            let found = cs_engine::gallery_card(s).map(|c| c.id).or_else(|| {
                let opts: Vec<Opt> = GALLERY
                    .iter()
                    .map(|c| {
                        Opt::new(c.id, spec_label(&c.spec, lang)).aliases(&[spec_label(
                            &c.spec,
                            Lang::English,
                        )
                        .as_str()])
                    })
                    .collect();
                super::voice::named_option(lang, &opts, s)
                    .and_then(|id| cs_engine::gallery_card(&id).map(|c| c.id))
            });
            card = Some(found.ok_or_else(|| {
                mt!(
                    workflows::clone_voice::UNKNOWN_CARD,
                    given = format!("{s:?}"),
                    cards = GALLERY.iter().map(|c| c.id).collect::<Vec<_>>().join(", ")
                )
            })?);
        }
        if let Some(v) = values.get("voice") {
            let s = v.as_str().map(str::trim).unwrap_or("");
            let words = parse_look(lang, s)
                .ok_or_else(|| mt!(workflows::clone_voice::NOT_A_LOOK, given = format!("{s:?}")))?;
            let fits: Vec<&'static str> = GALLERY
                .iter()
                .filter(|c| card_fits(c, &words))
                .map(|c| c.id)
                .collect();
            match fits.as_slice() {
                [] => {
                    return Err(tr!(lang, clone_voice::design::NO_FIT));
                }
                [only] if card.is_none() => card = Some(*only),
                _ => {}
            }
            let said = words
                .iter()
                .map(|w| match w.as_str() {
                    "female" => tr!(lang, clone_voice::look_said::FEMALE),
                    "male" => tr!(lang, clone_voice::look_said::MALE),
                    "young-adult" => tr!(lang, clone_voice::look_said::YOUNG_ADULT),
                    "middle-aged" => tr!(lang, clone_voice::look_said::MIDDLE_AGED),
                    "elderly" => tr!(lang, clone_voice::look_said::ELDERLY),
                    "low" => tr!(lang, clone_voice::look_said::LOW),
                    _ => tr!(lang, clone_voice::look_said::HIGH),
                })
                .collect::<Vec<_>>()
                .join(" ");
            look = Some((fits, said));
        }
        Ok((card, look))
    }

    fn apply_design_values(&mut self, values: &Map<String, Value>) -> Result<Vec<String>, String> {
        let (card, look) = self.check_design_values(values)?;
        let mut applied = Vec::new();
        if let Some((fits, said)) = look {
            self.look = (fits.len() < GALLERY.len()).then_some(fits);
            self.look_words = Some(said);
            applied.push("voice".to_string());
        }
        if let Some(c) = card {
            self.set_card(c);
            applied.push("card".to_string());
        }
        Ok(applied)
    }

    /// The name and its first word ("chatterbox", "qwen3-tts"), the id,
    /// and the other ways the entry says its name is spoken.
    fn model_words(m: ModelId) -> Vec<String> {
        let name = m.display_name().to_lowercase();
        let id = m.as_str();
        let mut w = vec![name.clone(), id.to_string(), id.replace('-', " ")];
        if let Some(first) = name.split_whitespace().next() {
            w.push(first.to_string());
            w.push(first.replace('-', " "));
        }
        if let Some(e) = m.entry() {
            w.extend(e.spoken_names.iter().cloned());
        }
        w.dedup();
        w
    }

    fn model_info(&self) -> Option<&ModelInfo> {
        self.models.iter().find(|m| Some(m.id) == self.model)
    }

    /// Every model a voice is made with, in order: `model`, then `also`
    /// (only those that can make it now).
    fn chosen_models(&self) -> Vec<ModelId> {
        let usable = self.usable();
        let mut out: Vec<ModelId> = Vec::new();
        for m in self.model.into_iter().chain(self.also.iter().copied()) {
            if !out.contains(&m) && (usable.contains(&m) || Some(m) == self.model) {
                out.push(m);
            }
        }
        out
    }

    fn info_of(&self, id: ModelId) -> Option<&ModelInfo> {
        self.models.iter().find(|m| m.id == id)
    }

    /// Several models ticked (a list given, said or clicked): the first is
    /// `model`, the others `also`. Unusable ones are left out; none usable
    /// is refused.
    fn tick_models(&mut self, ids: &[ModelId]) -> Result<(), String> {
        let usable = self.usable();
        let ok: Vec<ModelId> = ids.iter().copied().filter(|m| usable.contains(m)).collect();
        let Some((&first, rest)) = ok.split_first() else {
            return Err(tr!(self.lang, clone_voice::models::NONE_TICKED));
        };
        self.model = Some(first);
        self.model_given = true;
        self.also = rest.to_vec();
        self.ticked = Some(ok);
        Ok(())
    }

    /// The model step's boxes: what the user ticked, else the model given
    /// or the first one that can make the voice (the one in use first).
    fn ticked_now(&self) -> Vec<ModelId> {
        if let Some(t) = &self.ticked {
            return t.clone();
        }
        let usable = self.usable();
        let first = self
            .model
            .filter(|m| usable.contains(m))
            .or_else(|| {
                self.models
                    .iter()
                    .map(|m| m.id)
                    .find(|m| Some(*m) == self.current_model && usable.contains(m))
            })
            .or_else(|| usable.first().copied());
        first.into_iter().collect()
    }

    /// The name of the voice made with `model`: the name given, whatever
    /// the model (the model is the sub-section of the name in every list).
    fn name_for(&self, _model: ModelId) -> String {
        self.name.clone()
    }

    fn take_step(&self) -> S {
        if self.isolated.is_some() || self.prepared {
            return self.after_cleaning();
        }
        match self.mode() {
            Mode::Designed => S::Cloning,
            Mode::Script | Mode::Free if !self.mic_done => S::Mic,
            Mode::Script | Mode::Free => S::Record,
            Mode::Video => self.video_step(),
            Mode::File if self.file.is_some() => S::Range,
            Mode::File => S::File,
        }
    }

    /// The link's step: the link (and an excerpt) asked, the choice
    /// between isolating and an excerpt, or the hand-over to isolation.
    fn video_step(&self) -> S {
        let range_given = !self.start.is_empty() && !self.end.is_empty();
        if self.url.is_empty() || range_given || !self.can_isolate {
            return S::Video;
        }
        match self.link_use {
            Some(LINK_ISOLATE) => S::ToIsolation,
            Some(_) => S::Video,
            None => S::VideoWay,
        }
    }

    /// The hand-over to `isolate_voices` with the link; what the user gave
    /// here (name, models) is carried to the clone it hands back, and its
    /// cancel comes back to the choice.
    fn to_isolation(&self) -> Next {
        let mut carry = Map::new();
        if self.name_known {
            carry.insert("name".into(), self.name.clone().into());
        }
        if self.language_known {
            carry.insert("language".into(), self.language.clone().into());
        }
        if self.model_given
            && let Some(m) = self.model
        {
            carry.insert("model".into(), m.as_str().into());
        }
        if !self.also.is_empty() {
            carry.insert(
                "models".into(),
                self.chosen_models()
                    .iter()
                    .map(|m| m.as_str())
                    .collect::<Vec<_>>()
                    .into(),
            );
        }
        let mut back = carry.clone();
        back.insert("url".into(), self.url.clone().into());
        back.insert("mode".into(), "video".into());
        log::info!("clone_voice: hand-over to isolate_voices");
        Next::Done(json!({
            "handover": "isolate_voices",
            "private": {"start": {
                "workflow": "isolate_voices",
                "args": {"url": self.url, "carry": carry},
                "back": {"workflow": "clone_voice", "args": back},
            }},
        }))
    }

    fn note_quality(&self) -> Option<cs_engine::note_quality::NoteQuality> {
        let file = self.file.as_ref()?;
        self.candidates
            .iter()
            .find(|(candidate, _)| candidate.path == file.path)
            .and_then(|(_, quality)| *quality)
    }

    fn after_review(&self) -> S {
        // Only run automatic cleaning when the user explicitly chose "clean"
        // (proposed automatically when the reference is measured noisy).
        self.after_cleaning()
    }

    fn after_cleaning(&self) -> S {
        // Any model ticked that needs the transcript: it is checked once,
        // for all of them.
        let needs = self
            .chosen_models()
            .iter()
            .any(|m| self.info_of(*m).is_some_and(|i| i.needs_transcript));
        if needs && self.from_voice.is_some() && !self.transcript.trim().is_empty() {
            // The transcript kept with the recording, shown to be checked.
            S::Transcript
        } else if needs && self.mode() != Mode::Script {
            S::Transcribing
        } else {
            S::Consent
        }
    }

    fn consent_text(&self) -> String {
        let lang = self.lang;
        match self.mode() {
            Mode::Script | Mode::Free | Mode::Designed => tr!(lang, clone_voice::consent::SPEAKER),
            Mode::Video => tr!(lang, clone_voice::consent::VIDEO),
            Mode::File => tr!(lang, clone_voice::consent::FILE),
        }
    }

    fn facts_lines(&self, r: &ReferenceFacts) -> Vec<Node> {
        let lang = self.lang;
        let mut out = vec![text(
            "facts",
            tr!(
                lang,
                clone_voice::facts::KEPT,
                secs = format!("{:.1}", r.duration_secs)
            ),
        )];
        if r.trimmed_secs > 0.05 {
            out.push(text("trimmed", tr!(lang, clone_voice::facts::TRIMMED)));
        }
        if r.cut_secs > 0.05 {
            out.push(text("cut", tr!(lang, clone_voice::facts::CUT)));
        }
        if r.capped {
            out.push(text("capped", tr!(lang, clone_voice::facts::CAPPED)));
        }
        if r.kind != ReferenceKind::Recording {
            out.push(text("warn", tr!(lang, clone_voice::facts::WARN)));
        }
        out
    }

    fn player(id: &str, clip: &str, label: String) -> Node {
        Node::trusted(id, "player")
            .prop("clip", clip)
            .prop("label", label)
    }

    fn import_check(&self, start: f64, end: f64, duration: Option<f64>) -> Result<(), String> {
        let lang = self.lang;
        if end <= start {
            return Err(tr!(lang, clone_voice::range::END_BEFORE_START));
        }
        let len = end - start;
        if len < MIN_RANGE_SECS - 1e-6 {
            return Err(tr!(lang, clone_voice::range::TOO_SHORT));
        }
        if len > MAX_RANGE_SECS + 1e-6 {
            return Err(tr!(lang, clone_voice::range::TOO_LONG));
        }
        if let Some(d) = duration
            && end > d + 1e-6
        {
            return Err(tr!(
                lang,
                clone_voice::range::PAST_END,
                secs = format!("{d:.1}")
            ));
        }
        Ok(())
    }

    fn reference_taken(&mut self, r: ReferenceFacts) -> Result<Next, String> {
        if r.too_short {
            return Err(match r.kind {
                ReferenceKind::Recording => tr!(self.lang, clone_voice::facts::TOO_SHORT_TAKE),
                _ => tr!(self.lang, clone_voice::facts::TOO_SHORT_RANGE),
            });
        }
        self.reference = Some(r);
        self.conflict_resume = None;
        self.cleaned_by = None;
        self.go(S::Review);
        Ok(Next::Show)
    }
}

#[async_trait]
impl Workflow for CloneVoice {
    fn step(&self) -> Step {
        use cs_lang::lex::clone_voice as w;
        let lang = self.lang;
        let title = tr!(lang, clone_voice::TITLE);
        let mut step = match self.at {
            S::Candidates => self.candidates_step(),
            S::Discussion => self.discussion_step(),
            S::Collecting => {
                let mut s = Step::new(
                    "page-notes",
                    tr!(lang, clone_voice::page_notes::TITLE),
                    tr!(lang, clone_voice::page_notes::SAY),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::page_notes::LOOKING),
                    },
                );
                s.uses_page = true;
                s.cancellable = true;
                s
            }
            S::PageWait => {
                let (say, label) = match &self.open_first {
                    Some(host) => {
                        let site = crate::messaging_sites::label(host);
                        (
                            tr!(
                                lang,
                                clone_voice::page_wait::OPENING_SAY,
                                site = site.clone()
                            ),
                            tr!(lang, clone_voice::page_wait::OPENING, site = site),
                        )
                    }
                    None => (
                        tr!(lang, clone_voice::page_wait::SAY),
                        tr!(lang, clone_voice::page_wait::LOADING),
                    ),
                };
                let mut s = Step::new(
                    "page-wait",
                    tr!(lang, clone_voice::page_wait::TITLE),
                    say,
                    Expect::Progress { label },
                );
                s.uses_page = true;
                s.cancellable = true;
                s
            }
            S::Source => {
                let word = self.source_word.clone().unwrap_or_default();
                let mut s = Step::new(
                    "source",
                    title,
                    tr!(lang, clone_voice::source::ASK, word = word),
                    Expect::Choice {
                        options: source_options(lang),
                    },
                );
                s.can_back = false;
                s
            }
            S::SourceAddress => {
                let word = self.source_word.clone().unwrap_or_default();
                let mut s = Step::new(
                    "source-address",
                    title,
                    tr!(lang, clone_voice::source::ADDRESS, word = word),
                    Expect::Text {
                        label: tr!(lang, clone_voice::source::ADDRESS_LABEL),
                        value: String::new(),
                    },
                );
                s.focus = 1;
                s.paste = vec!["text"];
                s
            }
            S::Mode => {
                let mut s = Step::new(
                    "mode",
                    title,
                    if self.design_ok {
                        tr!(
                            lang,
                            clone_voice::mode::ASK_WITH_DESIGNED,
                            voice = self.voice_of()
                        )
                    } else {
                        tr!(lang, clone_voice::mode::ASK, voice = self.voice_of())
                    },
                    Expect::Choice {
                        options: self.mode_opts(),
                    },
                );
                s.can_back = false;
                s.body.extend(self.known_line(true));
                s
            }
            S::Details if !self.ask_language => {
                let mut s = Step::new(
                    "details",
                    tr!(lang, clone_voice::details::TITLE_DESIGNED),
                    tr!(lang, params::ask::VOICE_NAME),
                    Expect::Form {
                        fields: vec![
                            Field::text("text", tr!(lang, params::field::VOICE_NAME))
                                .value(self.name_field.value.clone()),
                        ],
                        submit: tr!(lang, clone_voice::CONTINUE),
                    },
                );
                s.name_field = true;
                s.focus = self.name_field.focus;
                s.can_back = !self.history.is_empty();
                s.acts = true;
                if self.mode != Some(Mode::Designed) {
                    let names = self
                        .chosen_models()
                        .into_iter()
                        .filter_map(|id| self.info_of(id).map(|m| m.name.as_str()))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let mut row = Node::trusted("voice-options", "stack")
                        .prop("direction", "row")
                        .prop("gap", "sm");
                    if self.models.len() > 1 {
                        row = row.child(
                            Node::trusted("act-change-model", "button")
                                .prop(
                                    "label",
                                    if names.is_empty() {
                                        tr!(lang, clone_voice::model::TITLE)
                                    } else {
                                        names
                                    },
                                )
                                .prop("tone", "secondary")
                                .prop("icon", "model"),
                        );
                    } else if !names.is_empty() {
                        row = row.child(text("voice-model", names));
                    }
                    s.body.push(
                        row.child(
                            Node::trusted("act-change-language", "button")
                                .prop("label", lang_name(&self.language, lang))
                                .prop("tone", "secondary")
                                .prop("icon", "globe"),
                        ),
                    );
                }
                s
            }
            S::Details => {
                let langs: Vec<Opt> = LANGUAGES
                    .iter()
                    .map(|id| {
                        let native = Lang::from_code(id).native_name();
                        Opt::new(id, lang_name(id, lang)).aliases(&[native.as_str()])
                    })
                    .collect();
                let designed = self.mode == Some(Mode::Designed);
                let say = match (self.name_known, self.language_known) {
                    _ if designed => tr!(lang, clone_voice::details::ASK_NAME_DESIGNED),
                    (true, false) => {
                        tr!(
                            lang,
                            clone_voice::details::ASK_LANGUAGE,
                            voice = self.voice_of()
                        )
                    }
                    (false, true) => tr!(lang, clone_voice::details::ASK_NAME),
                    (false, false) => tr!(lang, clone_voice::details::ASK_BOTH),
                    // Both known (back on this step): nothing to ask again.
                    (true, true) => tr!(lang, clone_voice::details::CHECK),
                };
                let mut s = Step::new(
                    "details",
                    tr!(lang, clone_voice::details::TITLE),
                    say,
                    Expect::Form {
                        fields: vec![
                            Field::text("name", tr!(lang, params::field::VOICE_NAME))
                                .value(self.name_field.value.clone()),
                            Field::select(
                                "language",
                                tr!(lang, clone_voice::details::LANGUAGE),
                                langs,
                            )
                            .value(self.language.clone()),
                        ],
                        submit: tr!(lang, clone_voice::CONTINUE),
                    },
                );
                s.can_back = !self.history.is_empty();
                s.body.extend(self.known_line(false));
                if designed {
                    s.title = tr!(lang, clone_voice::details::TITLE_DESIGNED);
                    s.body.push(text(
                        "lang-note",
                        tr!(lang, clone_voice::details::LANGUAGE_NOTE),
                    ));
                }
                s
            }
            S::Gallery => {
                let lname = self.lang_mid();
                let mut options: Vec<Opt> = self
                    .shown_cards()
                    .iter()
                    .map(|c| {
                        Opt::new(c.id, spec_label(&c.spec, lang))
                            .icon("voice")
                            .describe(tr!(lang, clone_voice::gallery::SYNTHETIC))
                            .aliases(&[spec_label(&c.spec, Lang::English).as_str()])
                    })
                    .collect();
                if self.look.is_some() {
                    options.push(
                        Opt::new("all", tr!(lang, clone_voice::gallery::SHOW_ALL))
                            .icon("plus")
                            .said(lang, w::gallery::SHOW_ALL),
                    );
                }
                let mut s = Step::new(
                    "gallery",
                    tr!(lang, clone_voice::gallery::TITLE),
                    tr!(lang, clone_voice::gallery::SAY, language = lname),
                    Expect::Choice { options },
                );
                s.body.extend(self.known_line(true));
                s.body.extend(self.design_notes());
                s
            }
            S::Designing => {
                let label = self.card.map(|c| self.label_of(c)).unwrap_or_default();
                let mut s = Step::new(
                    "designing",
                    tr!(lang, clone_voice::mode::DESIGNED),
                    tr!(lang, clone_voice::gallery::PREPARING),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::gallery::PREPARING_LABEL, label = label),
                    },
                );
                s.can_back = false;
                s
            }
            S::Playing => {
                let label = self.card.map(|c| self.label_of(c)).unwrap_or_default();
                let mut s = Step::new(
                    "playing",
                    tr!(lang, clone_voice::QUOTED, name = label),
                    tr!(lang, clone_voice::gallery::LISTEN_SAY),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::gallery::PLAYING),
                    },
                );
                s.body.push(Self::player(
                    "hear",
                    "designed",
                    tr!(lang, clone_voice::LISTEN),
                ));
                s.can_back = false;
                s
            }
            S::Audition => {
                let label = self.card.map(|c| self.label_of(c)).unwrap_or_default();
                let mut s = Step::new(
                    "audition",
                    tr!(lang, clone_voice::QUOTED, name = label),
                    tr!(lang, clone_voice::audition::SAY, label = label),
                    Expect::Choice {
                        options: vec![
                            Opt::new("add", tr!(lang, clone_voice::audition::ADD))
                                .icon("plus")
                                .said(lang, w::audition::ADD),
                            Opt::new("replay", tr!(lang, clone_voice::audition::REPLAY))
                                .icon("play")
                                .said(lang, w::audition::REPLAY),
                            Opt::new("other", tr!(lang, clone_voice::audition::OTHER))
                                .icon("voice")
                                .said(lang, w::audition::OTHER),
                        ],
                    },
                );
                s.body.push(Self::player(
                    "hear",
                    "designed",
                    tr!(lang, clone_voice::LISTEN),
                ));
                s.body.extend(self.known_line(true));
                s.body.extend(self.design_notes());
                s
            }
            S::Model => {
                let lname = self.lang_mid();
                let options: Vec<Opt> = self
                    .models
                    .iter()
                    .map(|m| {
                        // The entry's own short text (the language files'
                        // `catalogue.clone_summary`, by its id); an entry the
                        // app does not ship: what its capability says.
                        let mut d = cs_lang::entry_text(lang, "clone_summary", m.id.as_str())
                            .unwrap_or_else(|| {
                                if m.needs_transcript {
                                    tr!(lang, clone_voice::model::NEEDS_TRANSCRIPT)
                                } else {
                                    tr!(lang, clone_voice::model::NO_TRANSCRIPT)
                                }
                            });
                        if !m.commercial_use {
                            d.push_str(&tr!(lang, clone_voice::model::NON_COMMERCIAL));
                        }
                        if Some(m.id) == self.current_model {
                            d = tr!(lang, clone_voice::model::CURRENT, description = d);
                        }
                        let mut o = Opt::new(&option_key(m.id.as_str()), m.name.clone())
                            .describe(d)
                            .icon("model");
                        let words = Self::model_words(m.id);
                        o = o.aliases(&words.iter().map(String::as_str).collect::<Vec<_>>());
                        // What the entry declares and what is installed
                        // (`ModelInfo::cloning`): a model that clones once
                        // completed is listed, with why not yet.
                        use cs_engine::{CloneState as C, Component};
                        match m.cloning.as_ref() {
                            _ if !m.id.clones() => {
                                o = o.disabled(tr!(lang, clone_voice::model::NO_CLONE))
                            }
                            Some(C::NeedsToken { .. }) => {
                                o = o.disabled(tr!(lang, clone_voice::model::NEEDS_TOKEN))
                            }
                            Some(C::NeedsTerms { .. }) => {
                                o = o.disabled(tr!(lang, clone_voice::model::NEEDS_TERMS))
                            }
                            Some(C::NeedsInstall {
                                component: Component::Cloning,
                                ..
                            }) => o = o.disabled(tr!(lang, clone_voice::model::CLONING_PARTS)),
                            _ if !m.installed || !m.clones => {
                                o = o.disabled(tr!(lang, clone_voice::model::NOT_INSTALLED))
                            }
                            _ => {}
                        }
                        if o.disabled.is_some() {
                        } else if let Some(f) = self.from_voice.as_ref().filter(|f| f.model == m.id)
                        {
                            o = o.disabled(tr!(
                                lang,
                                clone_voice::model::SAME_AS_VOICE,
                                name = f.name.clone()
                            ));
                        } else if !speaks_installed(m, &self.language) {
                            o = o.disabled(tr!(
                                lang,
                                clone_voice::model::NO_LANGUAGE,
                                language = lname
                            ));
                        }
                        o
                    })
                    .collect();
                let none = options.iter().all(|o| o.disabled.is_some());
                let ticked: Vec<String> = self
                    .ticked_now()
                    .iter()
                    .map(|m| option_key(m.as_str()))
                    .collect();
                let several = options.iter().filter(|o| o.disabled.is_none()).count() > 1;
                let mut s = Step::new(
                    "model",
                    tr!(lang, clone_voice::model::TITLE),
                    tr!(lang, clone_voice::model::SAY, voice = self.voice_of()),
                    Expect::Choice { options },
                );
                s.body.extend(self.known_line(true));
                // The models are ticked: one voice is made with each.
                if several {
                    s.body.push(
                        text("models-lead", tr!(lang, clone_voice::models::LEAD))
                            .prop("tone", "muted")
                            .prop("size", "sm"),
                    );
                    s.after.push(
                        Node::trusted("act-models-go", "button")
                            .prop("label", trn!(lang, clone_voice::MODELS_GO, ticked.len()))
                            .prop("tone", "primary")
                            .prop("disabled", ticked.is_empty())
                            .prop("icon", "check"),
                    );
                    s.multi = Some(ticked);
                }
                // The way forward for each model that clones once completed:
                // the token (typed in the settings), or the install.
                for m in &self.models {
                    if let Some(b) = completion_button(lang, m) {
                        s.body.push(b);
                        s.acts = true;
                    }
                }
                // No installed model clones at all (a fresh installation
                // speaks with Kokoro, which does not clone): say how to get
                // one, ZONOS3-Mini first. Asked by voice, the assistant files
                // `request_model_install`, confirmed on a trusted card.
                let none_clones = !self.models.iter().any(|m| m.installed && m.clones);
                if none_clones {
                    s.notice = Some(tr!(lang, clone_voice::model::NONE_CLONES));
                } else if none {
                    s.notice = Some(tr!(lang, clone_voice::model::NONE_SPEAKS));
                }
                s
            }
            S::Token => {
                let name = self.cloning_model_name();
                let mut s = Step::new(
                    "token",
                    tr!(lang, clone_voice::token::TITLE, model = name),
                    tr!(lang, clone_voice::token::SAY, model = name),
                    Expect::Choice {
                        options: vec![
                            Opt::new("done", tr!(lang, clone_voice::token::DONE)).icon("check"),
                        ],
                    },
                );
                for (id, t) in [
                    ("terms", tr!(lang, clone_voice::token::STEP_TERMS)),
                    ("create", tr!(lang, clone_voice::token::STEP_CREATE)),
                    ("paste", tr!(lang, clone_voice::token::STEP_PASTE)),
                    ("never", tr!(lang, clone_voice::token::NEVER_HERE)),
                ] {
                    s.body.push(text(id, t));
                }
                if self.gate_page().is_some() {
                    s.body.push(
                        Node::trusted("act-page", "button")
                            .prop("label", tr!(lang, clone_voice::token::OPEN_PAGE))
                            .prop("tone", "secondary")
                            .prop("icon", "globe"),
                    );
                }
                s.body.push(
                    Node::trusted("act-settings", "button")
                        .prop("label", tr!(lang, clone_voice::token::OPEN_SETTINGS))
                        .prop("tone", "secondary")
                        .prop("icon", "settings"),
                );
                s.acts = true;
                s
            }
            S::ModelInstall => {
                let mut s = Step::new(
                    "model-install",
                    tr!(
                        lang,
                        clone_voice::model_install::TITLE,
                        model = self.cloning_model_name()
                    ),
                    tr!(lang, clone_voice::model_install::SAY),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::model_install::LABEL),
                    },
                );
                // The block follows the shared install slot (phase, bytes,
                // file): the one display of this install, so the page's
                // compact strip and the window's banner step aside.
                s.install = self.cloning_for.map(|m| m.as_str().to_string());
                // The wait can be long (the card's answer, then the whole
                // download): a cancel said or pressed ends it at once,
                // without waiting for the shared slot to stop.
                s.cancellable = true;
                s
            }
            S::Mic => {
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
                        let mut o = Opt::new(&format!("in{i}"), m.name.clone()).icon("mic");
                        if m.selected {
                            o = o.describe(tr!(lang, clone_voice::mic::IN_USE));
                        }
                        o
                    })
                    .collect();
                options.push(
                    Opt::new("keep", tr!(lang, clone_voice::mic::KEEP, device = current))
                        .icon("check")
                        .said(lang, w::mic::KEEP),
                );
                let mut s = Step::new(
                    "mic",
                    tr!(lang, clone_voice::mic::TITLE),
                    tr!(lang, clone_voice::mic::SAY, device = current),
                    Expect::Choice { options },
                );
                s.body.extend(self.known_line(true));
                s.body.push(text("lead", tr!(lang, clone_voice::mic::LEAD)));
                s
            }
            S::Record => {
                let script_mode = self.mode() == Mode::Script;
                let mut s = Step::new(
                    "record",
                    tr!(lang, clone_voice::record::TITLE),
                    if script_mode {
                        tr!(lang, clone_voice::record::SAY_SCRIPT)
                    } else {
                        tr!(lang, clone_voice::record::SAY_FREE)
                    },
                    Expect::Take {
                        max_secs: MAX_TAKE_SECS,
                        auto_end: Some(if script_mode {
                            AutoEnd::Script
                        } else {
                            AutoEnd::Free
                        }),
                        expect_secs: None,
                    },
                );
                s.body.extend(self.known_line(true));
                if let Some(m) = &self.mic_name {
                    s.body
                        .push(text("mic", tr!(lang, clone_voice::record::MIC, device = m)));
                }
                if script_mode {
                    s.body
                        .push(text("lead", tr!(lang, clone_voice::record::LEAD_SCRIPT)));
                    s.body.push(
                        Node::trusted("script", "text")
                            .prop("text", script(&self.language).unwrap_or_default())
                            .prop("size", "lg"),
                    );
                } else {
                    s.body.push(text(
                        "lead",
                        tr!(
                            lang,
                            clone_voice::record::LEAD_FREE,
                            language = self.lang_mid()
                        ),
                    ));
                }
                s
            }
            S::Video => {
                let mut s = Step::new(
                    "video",
                    tr!(lang, clone_voice::video::TITLE),
                    tr!(lang, clone_voice::video::SAY),
                    Expect::Form {
                        fields: vec![
                            Field::text("url", tr!(lang, clone_voice::video::LINK))
                                .value(self.url.clone())
                                .placeholder("https://…"),
                            Field::text("start", tr!(lang, clone_voice::video::START))
                                .value(self.start.clone())
                                .placeholder("1:05"),
                            Field::text("end", tr!(lang, clone_voice::video::END))
                                .value(self.end.clone())
                                .placeholder("1:15"),
                        ],
                        submit: tr!(lang, clone_voice::USE_SELECTION),
                    },
                );
                s.acts = true;
                s.paste = vec!["url"];
                s.body.extend(self.known_line(true));
                s.body.push(text("why", tr!(lang, clone_voice::video::WHY)));
                s
            }
            S::VideoWay => {
                use cs_lang::lex::clone_voice::link_use as lu;
                let mut s = Step::new(
                    "video-way",
                    tr!(lang, clone_voice::video_way::TITLE),
                    tr!(lang, clone_voice::video_way::SAY),
                    Expect::Choice {
                        options: vec![
                            Opt::new(LINK_ISOLATE, tr!(lang, clone_voice::video_way::ISOLATE))
                                .icon("voice")
                                .describe(tr!(lang, clone_voice::video_way::ISOLATE_NOTE))
                                .said(lang, lu::ISOLATE),
                            Opt::new(LINK_RANGE, tr!(lang, clone_voice::video_way::RANGE))
                                .icon("scissors")
                                .describe(tr!(lang, clone_voice::video_way::RANGE_NOTE))
                                .said(lang, lu::RANGE),
                        ],
                    },
                );
                s.acts = true;
                s
            }
            S::ToIsolation => Step::new(
                "to-isolation",
                tr!(lang, clone_voice::video_way::TITLE),
                String::new(),
                Expect::Progress {
                    label: tr!(lang, clone_voice::video_way::TO_ISOLATION),
                },
            ),
            S::VideoKnown => {
                let r = self.video_recall.clone().unwrap_or_default();
                let (a, b) = self.video_range;
                let mut s = Step::new(
                    "video-known",
                    tr!(lang, clone_voice::video::KNOWN),
                    super::known::video_question(&r, lang),
                    Expect::Choice {
                        options: super::known::options(lang),
                    },
                );
                s.acts = true;
                s.body.extend(super::known::video_facts(&r, a, b, lang));
                s
            }
            S::File => {
                let mut s = Step::new(
                    "file",
                    tr!(lang, clone_voice::file::TITLE),
                    tr!(lang, clone_voice::file::SAY),
                    Expect::Form {
                        fields: vec![
                            Field::text("path", tr!(lang, clone_voice::file::PATH))
                                .value(self.path.clone())
                                .placeholder(crate::os_words::example_audio_path()),
                        ],
                        submit: tr!(lang, clone_voice::CONTINUE),
                    },
                );
                s.acts = true;
                s.body.extend(self.known_line(true));
                if self.browser.ready() {
                    s.body.push(self.browser.node());
                }
                s.body.push(
                    Node::trusted("act-finder", "button")
                        .prop("label", crate::os_words::browse_files(lang))
                        .prop("tone", "secondary")
                        .prop("icon", "file"),
                );
                s.body
                    .push(text("formats", tr!(lang, clone_voice::file::FORMATS)));
                s
            }
            S::Range => {
                let f = self.file.as_ref();
                let d = f.map(|f| f.info.duration_secs).unwrap_or(0.0);
                let (start, end) = self.range_preset.unwrap_or((0.0, d.min(10.0)));
                let mut s = Step::new(
                    "range",
                    tr!(lang, clone_voice::range::TITLE),
                    tr!(lang, clone_voice::range::SAY),
                    Expect::Range {
                        source_id: f.map(|f| f.source.clone()).unwrap_or_default(),
                        duration_secs: d,
                        start,
                        end,
                        min_secs: MIN_RANGE_SECS,
                        max_secs: MAX_RANGE_SECS,
                        use_label: tr!(lang, clone_voice::USE_SELECTION),
                    },
                );
                s.acts = true;
                s.body.extend(self.known_line(true));
                if let Some(f) = f {
                    s.body.push(text(
                        "file",
                        format!(
                            "{} · {:.1} s · {}",
                            f.info.file_name, f.info.duration_secs, f.info.codec
                        ),
                    ));
                }
                s
            }
            S::Review => {
                let recording = self.mode() == Mode::Script || self.mode() == Mode::Free;
                let noisy = self.reference.as_ref().is_some_and(|r| r.noisy)
                    || self.note_quality().is_some_and(|q| q.is_noisy());
                let snr = self
                    .reference
                    .as_ref()
                    .and_then(|r| r.snr_db)
                    .or_else(|| self.note_quality().map(|q| q.snr_db))
                    .map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "?".into());
                let again_opt = Opt::new(
                    "again",
                    if recording {
                        tr!(lang, clone_voice::review::AGAIN_RECORD)
                    } else if self.mode() == Mode::Video {
                        tr!(lang, clone_voice::review::AGAIN_VIDEO)
                    } else {
                        tr!(lang, clone_voice::review::AGAIN_FILE)
                    },
                )
                .icon(match self.mode() {
                    Mode::Video => "video",
                    Mode::File => "scissors",
                    _ => "mic",
                })
                .said(lang, w::review::AGAIN);
                let (say, options, noise_notice) = if noisy && self.cleaning.available {
                    (
                        tr!(lang, clone_voice::review::SAY_NOISY),
                        vec![
                            Opt::new("clean", tr!(lang, clone_voice::review::CLEAN_RECOMMENDED))
                                .icon("sparkle")
                                .said(lang, w::review::CLEAN),
                            Opt::new("continue", tr!(lang, clone_voice::review::CONTINUE_AS_IS))
                                .icon("check")
                                .said(lang, w::review::CONTINUE),
                            again_opt,
                        ],
                        Some(tr!(lang, clone_voice::review::NOISY_NOTICE, snr = snr)),
                    )
                } else {
                    let mut opts = vec![
                        Opt::new("continue", tr!(lang, clone_voice::CONTINUE))
                            .icon("check")
                            .said(lang, w::review::CONTINUE),
                    ];
                    if self.cleaning.available {
                        opts.push(
                            Opt::new("clean", tr!(lang, clone_voice::review::CLEAN_OPTIONAL))
                                .icon("sparkle")
                                .said(lang, w::review::CLEAN),
                        );
                    }
                    opts.push(again_opt);
                    let note =
                        noisy.then(|| tr!(lang, clone_voice::review::NOISY_NO_CLEANER, snr = snr));
                    (tr!(lang, clone_voice::review::SAY), opts, note)
                };
                let mut s = Step::new(
                    "review",
                    tr!(lang, clone_voice::review::TITLE),
                    say,
                    Expect::Choice { options },
                );
                s.body.push(Self::player(
                    "hear",
                    "reference",
                    tr!(lang, clone_voice::LISTEN),
                ));
                if let Some(r) = &self.reference {
                    s.body.extend(self.facts_lines(r));
                }
                if let Some(note) = noise_notice {
                    s.notice = Some(note);
                }
                s
            }
            S::Cleaning => Step::new(
                "cleaning",
                tr!(lang, clone_voice::cleaning::TITLE),
                tr!(lang, clone_voice::cleaning::SAY),
                Expect::Progress {
                    label: tr!(lang, clone_voice::cleaning::LABEL),
                },
            ),
            S::Version => {
                let mut s = Step::new(
                    "version",
                    tr!(lang, clone_voice::version::TITLE),
                    tr!(lang, clone_voice::version::SAY),
                    Expect::Choice {
                        options: vec![
                            Opt::new("cleaned", tr!(lang, clone_voice::version::CLEANED))
                                .icon("sparkle")
                                .describe(self.cleaned_by.clone().unwrap_or_default())
                                .said(lang, w::version::CLEANED),
                            Opt::new("original", tr!(lang, clone_voice::version::ORIGINAL))
                                .icon("wave")
                                .describe(tr!(lang, clone_voice::version::AS_IMPORTED))
                                .said(lang, w::version::ORIGINAL),
                        ],
                    },
                );
                s.body.push(Self::player(
                    "hear-cleaned",
                    "reference-cleaned",
                    tr!(lang, clone_voice::version::LISTEN_CLEANED),
                ));
                s.body.push(Self::player(
                    "hear-original",
                    "reference-original",
                    tr!(lang, clone_voice::version::LISTEN_ORIGINAL),
                ));
                s
            }
            S::Transcribing => Step::new(
                "transcribing",
                tr!(lang, clone_voice::transcript::RECOGNITION),
                tr!(lang, clone_voice::transcript::RECOGNISING_SAY),
                Expect::Progress {
                    label: tr!(lang, clone_voice::transcript::RECOGNISING_LABEL),
                },
            ),
            S::Transcript => {
                let video = matches!(self.mode(), Mode::Video | Mode::File);
                let mut s = Step::new(
                    "transcript",
                    if video {
                        tr!(lang, clone_voice::transcript::TITLE_EXCERPT)
                    } else {
                        tr!(lang, clone_voice::transcript::TITLE_TAKE)
                    },
                    tr!(lang, clone_voice::transcript::SAY),
                    Expect::Text {
                        label: if video {
                            tr!(lang, clone_voice::transcript::LABEL_EXCERPT)
                        } else {
                            tr!(lang, clone_voice::transcript::LABEL_TAKE)
                        },
                        value: self.transcript.clone(),
                    },
                );
                s.body.push(Self::player(
                    "hear",
                    "reference",
                    tr!(lang, clone_voice::LISTEN),
                ));
                s.body
                    .push(text("hint", tr!(lang, clone_voice::transcript::HINT)));
                if self.transcript.is_empty() {
                    s.notice = Some(tr!(lang, clone_voice::transcript::NOTHING));
                }
                s
            }
            S::Conflict => {
                let conflicts = self.conflicts();
                let model_name = |m: ModelId| {
                    self.info_of(m)
                        .map(|i| i.name.clone())
                        .unwrap_or_else(|| m.display_name().to_string())
                };
                let models = conflicts
                    .iter()
                    .map(|v| model_name(v.model))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut s = Step::new(
                    "name-conflict",
                    tr!(lang, clone_voice::conflict::TITLE, name = self.name.clone()),
                    tr!(
                        lang,
                        clone_voice::conflict::SAY,
                        name = self.name.clone(),
                        models = models.clone()
                    ),
                    Expect::Confirm {
                        title: tr!(
                            lang,
                            clone_voice::conflict::CONFIRM_TITLE,
                            name = self.name.clone(),
                            models = models
                        ),
                        check: tr!(lang, clone_voice::conflict::CHECK),
                        confirm: tr!(lang, clone_voice::conflict::OVERWRITE),
                        cancel: tr!(lang, voice::CANCEL),
                        decline: false,
                        alt: None,
                    },
                );
                for (i, v) in conflicts.iter().enumerate() {
                    s.body.push(text(
                        &format!("conflict-{i}"),
                        tr!(
                            lang,
                            clone_voice::conflict::EXISTING,
                            name = v.name.clone(),
                            model = model_name(v.model),
                            language = lang_name(&v.language, lang)
                        ),
                    ));
                }
                if conflicts
                    .iter()
                    .any(|v| self.assistant_voice.as_deref() == Some(v.id.as_str()))
                {
                    s.body.push(
                        Node::trusted("conflict-assistant", "notice")
                            .prop("tone", "warning")
                            .prop("text", tr!(lang, clone_voice::conflict::ASSISTANT)),
                    );
                }
                let joining: Vec<String> = self
                    .chosen_models()
                    .into_iter()
                    .filter(|m| !conflicts.iter().any(|v| v.model == *m))
                    .map(model_name)
                    .collect();
                if !joining.is_empty() {
                    s.body.push(
                        text(
                            "conflict-joins",
                            tr!(
                                lang,
                                clone_voice::conflict::JOINS,
                                models = joining.join(", "),
                                name = self.name.clone()
                            ),
                        )
                        .prop("tone", "muted"),
                    );
                }
                s.body.push(
                    Node::trusted("act-keep-both", "button")
                        .prop("label", tr!(lang, clone_voice::conflict::KEEP_BOTH))
                        .prop("tone", "secondary")
                        .prop("icon", "pencil"),
                );
                s
            }
            S::Consent => {
                let mut s = Step::new(
                    "consent",
                    tr!(lang, clone_voice::consent::TITLE),
                    tr!(lang, clone_voice::consent::SAY),
                    Expect::Confirm {
                        title: tr!(
                            lang,
                            clone_voice::consent::SUMMARY,
                            name = self.name,
                            language = lang_name(&self.language, lang),
                            model = self
                                .chosen_models()
                                .iter()
                                .filter_map(|m| self.info_of(*m).map(|i| i.name.clone()))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        check: self.consent_text(),
                        confirm: tr!(lang, clone_voice::consent::CONFIRM),
                        cancel: tr!(lang, voice::CANCEL),
                        decline: false,
                        alt: None,
                    },
                );
                s.body
                    .push(text("rule", tr!(lang, clone_voice::consent::RULE)));
                // Whether the recording stays with the voice: a click only
                // (the step is the user's alone: no model, no voice).
                s.body.push(
                    Node::trusted("act-keep-original", "input")
                        .prop("kind", "toggle")
                        .prop("label", tr!(lang, clone_voice::keep::LABEL))
                        .prop("value", self.keep_original)
                        .prop(
                            "help",
                            if self.keep_original {
                                tr!(lang, clone_voice::keep::HELP_ON)
                            } else {
                                tr!(lang, clone_voice::keep::HELP_OFF)
                            },
                        ),
                );
                s
            }
            S::Cloning => Step::new(
                "cloning",
                tr!(lang, clone_voice::cloning::TITLE),
                tr!(lang, clone_voice::cloning::SAY),
                Expect::Progress {
                    label: tr!(lang, clone_voice::cloning::LABEL),
                },
            ),
            S::Testing => {
                let name = self
                    .voice
                    .as_ref()
                    .map(|v| v.name.clone())
                    .unwrap_or_else(|| self.name.clone());
                let mut s = Step::new(
                    "testing",
                    tr!(lang, clone_voice::result::TESTING_TITLE, name = name),
                    String::new(),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::result::TESTING_LABEL),
                    },
                );
                s.can_back = false;
                s
            }
            S::Result => {
                let v = self.voice.as_ref();
                let name = v.map(|v| v.name.clone()).unwrap_or_default();
                let say = if self.tested {
                    tr!(lang, clone_voice::result::SAY_TESTED, name = name)
                } else {
                    tr!(lang, clone_voice::result::SAY, name = name)
                };
                let listen_label = if self.tested {
                    tr!(lang, clone_voice::result::LISTEN_AGAIN)
                } else {
                    tr!(lang, clone_voice::result::LISTEN)
                };
                let mut s = Step::new(
                    "result",
                    tr!(lang, clone_voice::result::TITLE, name = name),
                    say,
                    Expect::Choice {
                        options: vec![
                            Opt::new("listen", listen_label)
                                .icon("play")
                                .said(lang, w::result::LISTEN),
                            Opt::new("finish", tr!(lang, clone_voice::result::FINISH))
                                .icon("check")
                                .said(lang, w::result::FINISH),
                        ],
                    },
                );
                s.can_back = false;
                if self.made.len() > 1 || self.made.iter().any(|(_, r)| r.is_err()) {
                    for (i, (m, r)) in self.made.iter().enumerate() {
                        let model = self
                            .info_of(*m)
                            .map(|x| x.name.clone())
                            .unwrap_or_else(|| m.display_name().to_string());
                        let line = match r {
                            Ok(v) => tr!(
                                lang,
                                clone_voice::models::MADE,
                                name = v.name.clone(),
                                model = model,
                                secs = secs_text(lang, v.clone_secs)
                            ),
                            Err(e) => tr!(
                                lang,
                                clone_voice::models::FAILED,
                                model = model,
                                error = e.clone()
                            ),
                        };
                        s.body.push(if r.is_err() {
                            Node::trusted(format!("made-{i}"), "notice")
                                .prop("tone", "warning")
                                .prop("text", line)
                        } else {
                            text(&format!("made-{i}"), line)
                        });
                    }
                } else if let Some(secs) = v.and_then(|v| v.clone_secs) {
                    s.body.push(
                        text(
                            "made-0",
                            tr!(
                                lang,
                                clone_voice::models::TIME,
                                secs = secs_text(lang, Some(secs))
                            ),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                    );
                }
                let voices: Vec<Value> = self
                    .made
                    .iter()
                    .map(|(m, r)| match r {
                        Ok(v) => json!({"voice_id": v.id, "name": v.name, "model": m.as_str(), "clone_secs": v.clone_secs}),
                        Err(e) => json!({"model": m.as_str(), "error": e}),
                    })
                    .collect();
                s.result = v.map(|v| json!({"voice_id": v.id, "name": v.name, "language": v.language, "model": v.model.as_str(), "clone_secs": v.clone_secs, "voices": voices}));
                s
            }
        };
        if step.notice.is_none() {
            step.notice = self.notice.clone();
        }
        if self.at == S::Review
            && let Some(n) = &self.import_note
        {
            step.body.push(
                text("import-note", n.clone())
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        if let Some(f) = &self.from_voice
            && matches!(self.at, S::Details | S::Model | S::Transcript | S::Consent)
        {
            step.body.insert(
                0,
                text(
                    "from-voice",
                    tr!(
                        lang,
                        clone_voice::from_voice::LINE,
                        name = f.name.clone(),
                        secs = format!("{:.1}", f.secs)
                    ),
                )
                .prop("tone", "muted")
                .prop("size", "sm"),
            );
        }
        step
    }

    fn typed_draft(&mut self, key: &str, value: &str) {
        if self.at == S::Details && matches!(key, "text" | "name") {
            self.name_field.value = value.to_owned();
            self.name_field.confirmed = false;
        }
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (_, Input::Action(a)) if a == "other-note" => {
                if self.phase() == Phase::Closed {
                    return Err(tr!(lang, clone_voice::answer::STARTED));
                }
                if self.candidates.len() < 2 {
                    // Only one so far: more from the page.
                    let more = ctx
                        .host
                        .collect_page_audio(super::NotesSearch::quiet(MAX_CANDIDATES))
                        .await
                        .map(|f| f.paths)
                        .unwrap_or_default();
                    let mut all: Vec<PathBuf> =
                        self.candidates.iter().map(|c| c.0.path.clone()).collect();
                    if all.is_empty()
                        && let Some(f) = &self.file
                    {
                        all.push(f.path.clone());
                    }
                    for p in more {
                        if !all.contains(&p) {
                            all.push(p);
                        }
                    }
                    self.candidates.clear();
                    self.add_candidates(ctx, all).await?;
                    if self.candidates.len() < 2 {
                        return Err(tr!(lang, clone_voice::answer::NO_OTHER_NOTE));
                    }
                }
                if let Some(f) = self.file.take()
                    && let Some(i) = self.candidates.iter().position(|c| c.0.path == f.path)
                    && !self.tried.contains(&i)
                {
                    self.tried.push(i);
                }
                self.file = None;
                if self.reference.is_some() {
                    ctx.host.discard_reference().await;
                    self.reference = None;
                }
                self.conflict_resume = None;
                self.go(S::Candidates);
                Ok(Next::Show)
            }
            (S::Discussion, Input::Text(t)) => self.open_who(ctx, WhoTry::Named(t), false).await,
            // A name heard (`spoken_answer`): a miss is said once.
            (S::Discussion, Input::Form(m)) if m.get("heard").is_some_and(Value::is_string) => {
                let t = m["heard"].as_str().unwrap_or_default().to_string();
                self.open_who(ctx, WhoTry::Named(t), true).await
            }
            (S::Discussion, Input::Action(a)) if a == super::near::NO => {
                self.who_guess = None;
                self.who_notice = None;
                Ok(Next::Show)
            }
            (S::Discussion, Input::Action(a)) if a == "notes-up" => {
                self.collect_next();
                self.notes_further = true;
                self.advance();
                Ok(Next::Show)
            }
            (S::Discussion, Input::Action(a)) if a == "who-other" => {
                self.notes_failed = None;
                self.who_notice = None;
                self.who_last = None;
                self.who_rows = ctx.host.page_rows(WHO_ROWS).await;
                Ok(Next::Show)
            }
            (S::Discussion, Input::Action(a)) if a.starts_with("row-") => {
                let row = a["row-".len()..]
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.who_rows.get(i).cloned())
                    .ok_or_else(|| tr!(lang, clone_voice::discussion::SAY))?;
                self.open_who(ctx, WhoTry::Row(row), false).await
            }
            (S::Discussion, Input::Action(a)) if a == "who-retry" => match self.who_last.clone() {
                Some(last) => self.open_who(ctx, last, false).await,
                // Nothing tried yet (the page was not ready): wait for it again.
                None => {
                    self.who_needed = false;
                    self.who_notice = None;
                    self.page_wait = true;
                    self.advance();
                    Ok(Next::Show)
                }
            },
            (S::Discussion, Input::Action(a)) if a == "who-page" => {
                ctx.host.show_page().await;
                self.who_self = true;
                self.who_notice = Some(tr!(lang, clone_voice::discussion::SELF_HINT));
                Ok(Next::Show)
            }
            (S::Discussion, Input::Action(a)) if a == "who-opened" => {
                self.collect_next();
                self.advance();
                Ok(Next::Show)
            }
            (S::Candidates, Input::Action(a)) if a.starts_with("listen-") => {
                let n: usize = a["listen-".len()..].parse().map_err(|_| "bad number")?;
                if n == 0 || n > self.candidates.len() {
                    return Err(tr!(lang, clone_voice::answer::NO_SUCH_NOTE));
                }
                ctx.stage
                    .play_player(&format!("cand-{}-play", n - 1))
                    .await
                    .map_err(|e| e.shown(lang))?;
                Ok(Next::Show)
            }
            (S::Candidates, Input::Choice(id)) => {
                let i = id
                    .strip_prefix("cand-")
                    .and_then(|n| n.parse::<usize>().ok())
                    .filter(|i| *i < self.candidates.len())
                    .ok_or_else(|| tr!(lang, clone_voice::answer::CHOOSE_NOTE))?;
                let f = &self.candidates[i].0;
                self.path = f.path.to_string_lossy().into_owned();
                self.file = Some(File {
                    path: f.path.clone(),
                    info: f.info.clone(),
                    source: f.source.clone(),
                });
                self.advance();
                Ok(Next::Show)
            }
            (S::Source, Input::Choice(id)) => match id.as_str() {
                "site" => {
                    self.go(S::SourceAddress);
                    Ok(Next::Show)
                }
                "file" | "video" => {
                    self.source_word = None;
                    self.mode = Some(if id == "file" {
                        Mode::File
                    } else {
                        Mode::Video
                    });
                    self.resolve_model();
                    self.advance();
                    Ok(Next::Show)
                }
                _ => Err(tr!(lang, clone_voice::answer::CHOOSE_ANSWER)),
            },
            (S::SourceAddress, Input::Text(a)) => {
                let url =
                    site_address(&a).ok_or_else(|| tr!(lang, clone_voice::answer::GIVE_ADDRESS))?;
                let host = url.host_str().unwrap_or("").to_string();
                self.source_word = None;
                Ok(Next::Done(json!({
                    "source": "website",
                    "open": url.to_string(),
                    "next": mt!(workflows::clone_voice::SITE_NEXT),
                    "say": tr!(lang, clone_voice::answer::OPENING, host = host),
                })))
            }
            (S::Mode, Input::Choice(id)) if id.starts_with(SITE_MODE) && self.opens_sites => {
                // A messaging site: opened (when not the one shown) and
                // waited for, then the person's discussion and its notes.
                let key = id.trim_start_matches(SITE_MODE);
                let site = option_unkey(key)
                    .and_then(|k| {
                        crate::messaging_sites::all()
                            .into_iter()
                            .find(|s| s.id == k)
                    })
                    .ok_or_else(|| tr!(lang, clone_voice::answer::DOES_NOT_FIT))?;
                let shown = ctx.host.shown_site().await;
                if shown
                    .as_deref()
                    .is_none_or(|h| !site.hosts.iter().any(|x| x == h))
                {
                    self.open_first = Some(site.host().to_string());
                }
                self.page_source = true;
                self.page_wait = true;
                self.person = self.person_named.clone();
                log::info!("clone_voice: the voice from a messaging site, chosen on the mode step");
                self.advance();
                Ok(Next::Show)
            }
            (S::Mode, Input::Choice(id)) if id == PAGE_MODE && self.page_chat => {
                // The discussion open on the page: its notes, found by the
                // host once the page is ready (the person: that discussion).
                self.page_source = true;
                self.person = ctx.host.open_chat().await;
                if ctx.host.page_shown().await {
                    self.page_wait = true;
                } else {
                    self.notes_due = true;
                }
                log::info!("clone_voice: the voice from the discussion open on the page");
                self.advance();
                Ok(Next::Show)
            }
            (S::Mode, Input::Choice(id)) => {
                let m = Mode::from_id(&id).ok_or("unknown mode")?;
                if m == Mode::Designed && !self.design_ok {
                    return Err(self.design_refused());
                }
                if self.mode.is_some_and(|old| old != m) && self.reference.is_some() {
                    ctx.host.discard_reference().await;
                    self.reference = None;
                }
                if self.mode != Some(m) {
                    self.file = None;
                }
                self.mode = Some(m);
                self.resolve_model();
                self.advance();
                Ok(Next::Show)
            }
            (S::Details, Input::Action(a)) if a == "change-model" => {
                self.choose_model = true;
                self.go(S::Model);
                Ok(Next::Show)
            }
            (S::Details, Input::Action(a)) if a == "change-language" => {
                self.ask_language = true;
                self.language_known = false;
                Ok(Next::Show)
            }
            (S::Details, input @ (Input::Action(_) | Input::Text(_))) if !self.ask_language => {
                match self.name_field.answer(lang, &P_NAME, input)? {
                    ConfirmOutcome::Confirmed(raw) => {
                        let name = cs_engine::voices::normalize_voice_name(&raw)
                            .map_err(|e| e.to_string())?;
                        self.name = name;
                        self.name_known = true;
                        self.resolve_model();
                        self.advance();
                        Ok(Next::Show)
                    }
                    ConfirmOutcome::Stay => Ok(Next::Show),
                }
            }
            (S::Details, Input::Form(f)) => {
                let name_raw = f
                    .get("text")
                    .or_else(|| f.get("name"))
                    .and_then(Value::as_str)
                    .map(cs_lang::trim_heard)
                    .unwrap_or(&self.name_field.value)
                    .to_string();
                let name = cs_engine::voices::normalize_voice_name(&name_raw)
                    .map_err(|e| e.to_string())?;
                let language = f
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or(&self.language)
                    .to_string();
                if !LANGUAGES.contains(&language.as_str()) {
                    return Err(tr!(lang, clone_voice::answer::CHOOSE_LANGUAGE));
                }
                if language != self.language
                    && self.reference.is_some()
                    && self.mode() == Mode::Script
                {
                    // The take read the other language's script.
                    ctx.host.discard_reference().await;
                    self.reference = None;
                }
                if language != self.language {
                    // A ready-made voice is heard again in the new language.
                    self.preview = None;
                    self.accepted = false;
                }
                self.name = name.clone();
                self.name_field = ConfirmField::new(Some(name));
                self.name_field.confirmed = true;
                self.language = language;
                self.name_known = true;
                self.language_known = true;
                self.ask_language = false;
                self.resolve_model();
                self.advance();
                Ok(Next::Show)
            }
            (S::Model, Input::Action(a)) if a.starts_with("token-") => {
                let id = self
                    .model_of_part(&a["token-".len()..])
                    .ok_or("unknown model")?;
                self.cloning_for = Some(id);
                self.go(S::Token);
                Ok(Next::Show)
            }
            (S::Model, Input::Action(a)) if a.starts_with("install-") => {
                let id = self
                    .model_of_part(&a["install-".len()..])
                    .ok_or("unknown model")?;
                ctx.host
                    .request_clone_install(id)
                    .await
                    .map_err(|e| e.shown(lang))?;
                self.cloning_for = Some(id);
                self.go(S::ModelInstall);
                Ok(Next::Show)
            }
            (S::Token, Input::Action(a)) if a == "settings" => {
                ctx.host
                    .open_token_settings()
                    .await
                    .map_err(|e| e.shown(lang))?;
                Ok(Next::Show)
            }
            (S::Token, Input::Action(a)) if a == "page" => {
                let url = self.gate_page().ok_or("no page")?;
                ctx.host
                    .open_model_page(&url)
                    .await
                    .map_err(|e| e.shown(lang))?;
                Ok(Next::Show)
            }
            (S::Token, Input::Choice(c)) if c == "done" => {
                self.reload_models(ctx).await;
                if matches!(
                    self.cloning_model().and_then(|m| m.cloning.as_ref()),
                    Some(cs_engine::CloneState::NeedsToken { .. })
                ) {
                    return Err(tr!(lang, clone_voice::token::STILL_MISSING));
                }
                // Back to the models: the install is offered there now.
                if self.history.last() == Some(&S::Model) {
                    self.history.pop();
                }
                self.at = S::Model;
                Ok(Next::Show)
            }
            // Overwrite: the trusted click, its box ticked; never a word or
            // a model's answer (the step is the user's alone).
            (S::Conflict, Input::Confirm(Some(_consent))) => {
                let ids = self.conflicts().iter().map(|v| v.id.clone()).collect();
                log::info!(
                    "clone_voice: the user chose to overwrite {} voice(s) of the name",
                    self.conflicts().len()
                );
                self.overwrite = Some((cs_engine::voices::voice_name_key(&self.name), ids));
                self.notice = None;
                self.after_conflict();
                Ok(Next::Show)
            }
            (S::Conflict, Input::Confirm(None)) => Err(tr!(lang, clone_voice::conflict::TICK)),
            // Keep both: the name is asked again (the details step).
            (S::Conflict, Input::Action(a)) if a == "keep-both" => {
                self.name_known = false;
                self.name_field.correcting = true;
                self.name_field.confirmed = false;
                self.name_field.focus += 1;
                self.notice = Some(tr!(lang, clone_voice::conflict::ANOTHER_NAME));
                self.go(S::Details);
                Ok(Next::Show)
            }
            (S::Consent, Input::Action(a)) if a.starts_with("keep-original-") => {
                self.keep_original = a == "keep-original-on";
                Ok(Next::Show)
            }
            (S::Model, Input::Action(a)) if a.starts_with("multi-") => {
                let ids: Vec<ModelId> = a["multi-".len()..]
                    .split(',')
                    .filter_map(|k| self.model_of_part(k))
                    .collect();
                let usable = self.usable();
                self.ticked = Some(ids.into_iter().filter(|m| usable.contains(m)).collect());
                Ok(Next::Show)
            }
            (S::Model, Input::Action(a)) if a == "models-go" => {
                let ids = self.ticked_now();
                self.tick_models(&ids)?;
                self.choose_model = false;
                self.advance();
                Ok(Next::Show)
            }
            (S::Model, Input::Choice(id)) => {
                let m = self
                    .models
                    .iter()
                    .find(|m| m.id.as_str() == id || option_key(m.id.as_str()) == id)
                    .ok_or("unknown model")?;
                if !m.installed {
                    return Err(tr!(
                        lang,
                        clone_voice::answer::NOT_INSTALLED,
                        model = m.name
                    ));
                }
                if !m.id.speaks(&self.language) {
                    return Err(tr!(lang, clone_voice::answer::NOT_SPOKEN, model = m.name));
                }
                self.model = Some(m.id);
                self.model_given = true;
                self.choose_model = false;
                self.also.clear();
                self.ticked = None;
                self.advance();
                Ok(Next::Show)
            }
            (S::Gallery, Input::Choice(id)) => {
                if id == "all" {
                    self.look = None;
                    self.look_words = None;
                    return Ok(Next::Show);
                }
                let c = cs_engine::gallery_card(&id).ok_or("unknown card")?;
                self.set_card(c.id);
                // Chosen again after hearing it: heard again.
                self.preview = None;
                self.accepted = false;
                self.advance();
                Ok(Next::Show)
            }
            (S::Audition, Input::Choice(id)) => {
                match id.as_str() {
                    "add" => {
                        self.accepted = true;
                        // Heard in it: the language is the one wanted.
                        self.language_known = true;
                        self.advance();
                    }
                    "replay" => self.at = S::Playing,
                    _ => {
                        self.card = None;
                        self.preview = None;
                        self.accepted = false;
                        if self.history.last() == Some(&S::Gallery) {
                            self.history.pop();
                        }
                        self.at = S::Gallery;
                    }
                }
                Ok(Next::Show)
            }
            (S::Mic, Input::Choice(id)) => {
                if id == "keep" {
                    self.mic_name = self
                        .mics
                        .iter()
                        .find(|m| m.selected)
                        .map(|m| m.name.clone());
                    self.mic_done = true;
                } else {
                    let i = id
                        .strip_prefix("in")
                        .and_then(|n| n.parse::<usize>().ok())
                        .ok_or("unknown microphone")?;
                    self.use_mic(ctx, i).await?;
                }
                self.advance();
                Ok(Next::Show)
            }
            (S::Record, Input::Take(r)) => self.reference_taken(r?),
            (S::Video, Input::Form(f)) => {
                let g = |k: &str| {
                    f.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                self.url = g("url");
                self.start = g("start");
                self.end = g("end");
                if let Some(why) = crate::range_text::link_refusal(lang, &self.url) {
                    return Err(why);
                }
                // The link alone: isolating its voices or an excerpt?
                if self.start.is_empty() && self.end.is_empty() && self.link_use.is_none() {
                    let next = self.video_step();
                    if next != S::Video {
                        self.go(next);
                        return Ok(Next::Show);
                    }
                }
                self.link_use = Some(LINK_RANGE);
                let (Some(s), Some(e)) = (parse_time(&self.start), parse_time(&self.end)) else {
                    return Err(tr!(lang, clone_voice::answer::TIME));
                };
                self.import_check(s, e, None)?;
                // Looked up first: the same range again is a question; a
                // range of audio already here is cut from it, said once.
                let recall = ctx.host.recall_video(&self.url, s, e).await;
                self.video_range = (s, e);
                if recall.as_ref().is_some_and(|r| r.done.is_some()) {
                    self.video_recall = recall;
                    self.go(S::VideoKnown);
                    return Ok(Next::Show);
                }
                self.import_note = recall
                    .as_ref()
                    .and_then(|r| super::known::video_detail(r, lang, false));
                self.video_recall = None;
                let r = ctx
                    .host
                    .import_video(&self.url, s, e)
                    .await
                    .map_err(|e| e.shown(lang))?;
                self.reference_taken(r)
            }
            (S::VideoWay, Input::Choice(c)) => {
                match c.as_str() {
                    LINK_ISOLATE => self.link_use = Some(LINK_ISOLATE),
                    LINK_RANGE => self.link_use = Some(LINK_RANGE),
                    _ => return Err(tr!(lang, clone_voice::answer::DOES_NOT_FIT)),
                }
                self.advance();
                Ok(Next::Show)
            }
            // "From 1:05 to 1:15" said on the choice: an excerpt, its times
            // filled in the link's form (the user still confirms it).
            (S::VideoWay, Input::Form(f)) => {
                let g = |k: &str| {
                    f.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_string()
                };
                self.start = g("start");
                self.end = g("end");
                self.link_use = Some(LINK_RANGE);
                self.advance();
                Ok(Next::Show)
            }
            (S::VideoKnown, Input::Choice(c)) => {
                let (s, e) = self.video_range;
                let again = c == "again";
                let r = if again {
                    ctx.host.import_video_again(&self.url, s, e).await
                } else {
                    ctx.host.import_video(&self.url, s, e).await
                }
                .map_err(|e| {
                    if again {
                        format!(
                            "{} {}",
                            e.shown(lang),
                            tr!(lang, clone_voice::answer::OLD_AUDIO_KEPT)
                        )
                    } else {
                        e.shown(lang)
                    }
                })?;
                self.import_note = None;
                self.reference_taken(r)
            }
            (S::File, Input::Action(a)) if a == "finder" => {
                match ctx.host.pick_file().await.map_err(|e| e.shown(lang))? {
                    Some(p) => {
                        let mut f = Map::new();
                        f.insert("path".into(), p.to_string_lossy().into_owned().into());
                        self.answer(ctx, Input::Form(f)).await
                    }
                    None => Ok(Next::Show),
                }
            }
            (S::File, Input::Form(f)) => {
                self.path = f
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let path = PathBuf::from(&self.path);
                if !path.is_absolute() {
                    return Err(tr!(lang, clone_voice::answer::FULL_PATH));
                }
                let info = ctx
                    .host
                    .probe_file(&path)
                    .await
                    .map_err(|e| e.shown(lang))?;
                if info.duration_secs < MIN_RANGE_SECS {
                    return Err(tr!(lang, clone_voice::answer::FILE_TOO_SHORT));
                }
                let source = ctx.stage.register_source(path.clone());
                self.file = Some(File { path, info, source });
                self.go(S::Range);
                Ok(Next::Show)
            }
            (S::Range, Input::Range(s, e)) => {
                let (path, d) = match &self.file {
                    Some(f) => (f.path.clone(), f.info.duration_secs),
                    None => return Err("no file".into()),
                };
                if !(s.is_finite() && e.is_finite() && s >= 0.0) {
                    return Err("bad range".into());
                }
                self.import_check(s, e, Some(d))?;
                let r = ctx
                    .host
                    .import_file(&path, s, e)
                    .await
                    .map_err(|e| e.shown(lang))?;
                self.reference_taken(r)
            }
            (S::Review, Input::Choice(id)) => {
                if id == "again" {
                    let back = self.take_step();
                    self.go(back);
                } else if id == "clean" && self.cleaning.available {
                    self.go(S::Cleaning);
                } else {
                    let next = self.after_review();
                    self.go(next);
                }
                Ok(Next::Show)
            }
            (S::Version, Input::Choice(id)) => {
                let r = ctx
                    .host
                    .choose_version(id == "cleaned")
                    .await
                    .map_err(|e| e.shown(lang))?;
                self.reference = Some(r);
                let next = self.after_cleaning();
                self.go(next);
                Ok(Next::Show)
            }
            (S::Transcript, Input::Text(text)) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    return Err(tr!(lang, clone_voice::answer::TYPE_TRANSCRIPT));
                }
                if text.chars().count() > 1000 {
                    return Err(tr!(lang, clone_voice::answer::TRANSCRIPT_TOO_LONG));
                }
                self.transcript = text;
                self.go(S::Consent);
                Ok(Next::Show)
            }
            (S::Consent, Input::Confirm(consent)) => match consent {
                Some(c) => {
                    self.consent = Some(c);
                    self.go(S::Cloning);
                    Ok(Next::Show)
                }
                None => Err(tr!(lang, clone_voice::answer::TICK)),
            },
            (S::Result, Input::Choice(id)) => {
                let Some(v) = self.voice.clone() else {
                    return Err("no voice".into());
                };
                if id == "listen" {
                    if let Err(e) = ctx.host.speak_with(&v.id, &first_words(&v.language)).await {
                        return Err(e.shown(lang));
                    }
                    return Ok(Next::Show);
                }
                Ok(Next::Done(json!({
                    "created": true,
                    "voice_id": v.id,
                    "name": v.name,
                    "language": v.language,
                    "model": v.model.as_str(),
                    "say": tr!(lang, clone_voice::answer::IN_YOUR_VOICES, name = v.name),
                })))
            }
            (_, Input::Take(Err(e))) => Err(e),
            _ => Err(tr!(lang, clone_voice::answer::DOES_NOT_FIT)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        match self.at {
            S::ToIsolation => return self.to_isolation(),
            S::PageWait => {
                if let Some(host) = self.open_first.take()
                    && !self.open_site(ctx, &host).await
                {
                    self.advance();
                    return Next::Show;
                }
                self.wait_for_page(ctx).await;
                self.advance();
            }
            S::Collecting => {
                self.collect_notes(ctx).await;
                self.advance();
            }
            S::ModelInstall => {
                // Waits while the request is on screen or the install runs;
                // then the models again, the installed one selected.
                let id = self.cloning_for;
                while let Some(id) = id
                    && ctx.host.install_pending(id).await
                    && !ctx.stop.is_cancelled()
                {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                }
                self.reload_models(ctx).await;
                if self.history.last() == Some(&S::Model) {
                    self.history.pop();
                }
                self.at = S::Model;
                match self.cloning_model() {
                    Some(m) if m.cloning.as_ref().is_some_and(|c| c.ready()) => {
                        if m.id.speaks(&self.language) {
                            self.model = Some(m.id);
                            self.model_given = true;
                            self.advance();
                        }
                    }
                    Some(m) => {
                        self.notice = Some(tr!(
                            lang,
                            clone_voice::model_install::NOT_DONE,
                            model = m.name
                        ))
                    }
                    None => {}
                }
                self.cloning_for = None;
            }
            S::Designing => {
                let Some(card) = self.card else {
                    self.at = S::Gallery;
                    return Next::Show;
                };
                match ctx.host.design_preview(card, &self.language).await {
                    Ok(p) => {
                        self.preview = Some(p);
                        self.at = S::Playing;
                    }
                    Err(e) => {
                        log::warn!("clone_voice: the sample of {card} failed: {}", e.message);
                        self.notice = Some(tr!(
                            lang,
                            clone_voice::answer::NOT_PREPARED,
                            error = e.shown(lang)
                        ));
                        self.card = None;
                        if self.history.last() == Some(&S::Gallery) {
                            self.history.pop();
                        }
                        self.at = S::Gallery;
                    }
                }
            }
            S::Playing => {
                // Played whole before the next prompt is said: the
                // assistant's voice would cut the sample.
                let secs = self
                    .preview
                    .as_ref()
                    .map(|p| p.duration_secs)
                    .unwrap_or(0.0);
                match ctx.host.play_tracked(HostClip::Designed).await {
                    Ok(played) => {
                        // Until the sample really ends (its own end when
                        // the host reports it; a bound either way).
                        let secs = played.secs.unwrap_or(secs);
                        let wait = (secs + 0.3).clamp(0.0, 30.0);
                        let bound = std::time::Duration::from_secs_f64(wait);
                        match played.ended {
                            Some(rx) => {
                                let _ = tokio::time::timeout(bound + bound, rx).await;
                            }
                            None => tokio::time::sleep(bound).await,
                        }
                    }
                    Err(e) => {
                        self.notice = Some(e.shown(lang));
                    }
                }
                self.at = S::Audition;
            }
            S::Cloning if self.mode == Some(Mode::Designed) => {
                let Some(p) = self.preview.clone().filter(|p| p.language == self.language) else {
                    self.preview = None;
                    self.accepted = false;
                    self.at = S::Designing;
                    return Next::Show;
                };
                match ctx
                    .host
                    .adopt_designed(
                        &p.id,
                        &self.name,
                        self.model.and_then(|m| self.replace_for(m)).as_deref(),
                    )
                    .await
                {
                    Ok(v) => {
                        self.voice = Some(v);
                        self.at = S::Testing;
                    }
                    Err(e) => {
                        return Next::Done(json!({
                            "created": false,
                            "error": e.message,
                            "say": tr!(lang, clone_voice::answer::NOT_ADDED, error = e.shown(lang)),
                        }));
                    }
                }
            }
            S::Cleaning => match ctx.host.clean().await {
                Ok(c) => {
                    self.cleaned_by = Some(tr!(
                        lang,
                        clone_voice::answer::CLEANED_BY,
                        cleaners = c.cleaners.join(", "),
                        secs = format!("{:.1}", c.secs)
                    ));
                    self.reference = Some(c.reference);
                    self.at = S::Version;
                }
                Err(e) => {
                    log::warn!("clone_voice: cleaning failed: {e}");
                    self.notice = Some(tr!(lang, clone_voice::answer::NOT_CLEANED));
                    self.at = self.after_cleaning();
                }
            },
            S::Transcribing => match ctx.host.transcribe(&self.language).await {
                Ok(text) => {
                    self.transcript = text;
                    self.at = S::Transcript;
                }
                Err(e) => {
                    self.notice = Some(tr!(lang, clone_voice::answer::STT_FAILED, error = e));
                    self.transcript.clear();
                    self.at = S::Transcript;
                }
            },
            S::Cloning => {
                let Some(consent) = self.consent.take() else {
                    self.at = S::Consent;
                    return Next::Show;
                };
                let models = self.chosen_models();
                if models.is_empty() || self.model_info().is_none() {
                    self.at = S::Model;
                    return Next::Show;
                }
                // One voice per model ticked, one after the other (one
                // voice model in memory at a time). The first comes from
                // the take; the others from the recording the first one
                // kept, so they share its group. A model that fails does
                // not undo the others.
                self.made.clear();
                for m in models {
                    let Some(info) = self.info_of(m).cloned() else {
                        continue;
                    };
                    let text = match (info.needs_transcript, self.mode()) {
                        (false, _) => None,
                        (true, Mode::Script) => Some(VoiceText::Script(
                            script(&self.language).unwrap_or_default(),
                        )),
                        (true, _) => Some(VoiceText::Transcript(self.transcript.clone())),
                    };
                    let anchor = self
                        .made
                        .iter()
                        .find_map(|(_, r)| r.as_ref().ok().map(|v| v.id.clone()));
                    let order = VoiceOrder {
                        name: self.name_for(m),
                        language: self.language.clone(),
                        model: m,
                        text,
                        from_voice: self.from_voice.as_ref().map(|f| f.id.clone()).or(anchor),
                        replace: self.replace_for(m),
                    };
                    let r = ctx
                        .host
                        .create_voice(order, consent.for_each_listed())
                        .await
                        .map_err(|e| {
                            log::warn!("clone_voice: {} failed: {}", m.as_str(), e.message);
                            e.shown(lang)
                        });
                    self.made.push((m, r));
                }
                // Not kept by the user's choice: every model ticked made
                // its voice from it, now nothing of it remains.
                if !self.keep_original {
                    for (_, r) in &mut self.made {
                        if let Ok(v) = r {
                            match ctx.host.forget_original(&v.id).await {
                                Ok(meta) => *v = meta,
                                Err(e) => log::warn!(
                                    "clone_voice: the recording of {} could not be deleted: {}",
                                    v.id,
                                    e.message
                                ),
                            }
                        }
                    }
                }
                let first = self.made.iter().find_map(|(_, r)| r.as_ref().ok().cloned());
                match first {
                    Some(v) => {
                        self.voice = Some(v);
                        self.at = S::Testing;
                    }
                    None => {
                        ctx.host.discard_reference().await;
                        let error = self
                            .made
                            .iter()
                            .find_map(|(_, r)| r.as_ref().err().cloned())
                            .unwrap_or_default();
                        return Next::Done(json!({
                            "created": false,
                            "error": error,
                            "say": tr!(lang, clone_voice::answer::NOT_CREATED, error = error),
                        }));
                    }
                }
            }
            S::Testing => {
                // Play one test sentence automatically in the newly cloned voice
                // before showing the result; a playback failure is reported as a
                // notice without undoing the created voice.
                if let Some(v) = self.voice.clone() {
                    if let Err(e) = ctx.host.speak_with(&v.id, &first_words(&v.language)).await {
                        log::warn!("clone_voice: test playback failed: {}", e.message);
                        self.notice = Some(e.shown(lang));
                    } else {
                        self.tested = true;
                    }
                }
                self.at = S::Result;
            }
            _ => {}
        }
        Next::Show
    }

    fn back(&mut self) -> bool {
        match self.history.pop() {
            Some(s) => {
                self.at = s;
                self.notice = None;
                true
            }
            None => false,
        }
    }

    async fn cleanup(&mut self, ctx: &Ctx<'_>) {
        if self.voice.is_none() {
            ctx.host.discard_reference().await;
        }
    }

    async fn fill(
        &mut self,
        ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let lang = self.lang;
        let phase = self.phase();
        if phase == Phase::Closed {
            return Err(tr!(lang, clone_voice::answer::CLOSED));
        }
        // Checked whole first: all or nothing.
        let str_of = |k: &str, v: &Value| -> Result<String, String> {
            v.as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| mt!(workflows::clone_voice::EMPTY_VALUE, key = k))
        };
        let late_refused = || tr!(lang, clone_voice::answer::LATE);
        let mut mode = None;
        let mut name = None;
        let mut language = None;
        let mut model = None;
        let mut models_list: Option<Vec<ModelId>> = None;
        let mut mic = None;
        let mut fields: Vec<(&'static str, String)> = Vec::new();
        let mut link_use: Option<&'static str> = None;
        for (k, v) in values {
            match k.as_str() {
                "mode" => {
                    let s = str_of(k, v)?;
                    mode = Some(
                        Mode::from_id(&s)
                            .or_else(|| {
                                super::voice::named_option(lang, &self.mode_opts(), &s)
                                    .and_then(|id| Mode::from_id(&id))
                            })
                            .ok_or_else(|| mt!(workflows::clone_voice::BAD_MODE))?,
                    );
                }
                "card" | "voice" => {}
                "mic" => mic = Some(self.mic_index(&str_of(k, v)?)?),
                "name" => {
                    name = Some(
                        cs_engine::voices::normalize_voice_name(&str_of(k, v)?)
                            .map_err(|e| e.to_string())?,
                    );
                }
                "language" => {
                    let s = str_of(k, v)?;
                    language = Some(
                        slots::language_id(&s)
                            .filter(|id| LANGUAGES.contains(id))
                            .ok_or_else(|| {
                                mt!(
                                    workflows::clone_voice::UNKNOWN_LANGUAGE,
                                    given = format!("{s:?}"),
                                    languages = LANGUAGES.join(", ")
                                )
                            })?,
                    );
                }
                "model" => {
                    let s = str_of(k, v)?;
                    let m = self
                        .models
                        .iter()
                        .find(|m| {
                            m.id.as_str() == s
                                || Self::model_words(m.id).contains(&super::voice::normalise(&s))
                                || m.name.eq_ignore_ascii_case(&s)
                        })
                        .ok_or_else(|| mt!(workflows::clone_voice::UNKNOWN_MODEL))?;
                    if !m.installed {
                        return Err(tr!(
                            lang,
                            clone_voice::answer::NOT_INSTALLED,
                            model = m.name
                        ));
                    }
                    model = Some(m.id);
                }
                "models" => {
                    let l = model_ids(v, &self.models);
                    if l.is_empty() {
                        return Err(mt!(workflows::clone_voice::UNKNOWN_MODEL));
                    }
                    models_list = Some(l);
                }
                "link_use" => {
                    link_use = match str_of(k, v)?.as_str() {
                        LINK_ISOLATE => Some(LINK_ISOLATE),
                        LINK_RANGE => Some(LINK_RANGE),
                        other => {
                            return Err(mt!(
                                workflows::clone_voice::NO_SUCH_VALUE,
                                given = format!("{other:?}")
                            ));
                        }
                    };
                }
                "url" | "start" | "end" | "path" => {
                    let key = match k.as_str() {
                        "url" => "url",
                        "start" => "start",
                        "end" => "end",
                        _ => "path",
                    };
                    fields.push((key, str_of(k, v)?));
                }
                other => {
                    return Err(mt!(
                        workflows::clone_voice::NO_SUCH_VALUE,
                        given = format!("{other:?}")
                    ));
                }
            }
        }
        let design_values = values.contains_key("card") || values.contains_key("voice");
        if design_values && mode.is_none() && self.mode != Some(Mode::Designed) {
            mode = Some(Mode::Designed);
        }
        let designed = mode.unwrap_or(self.mode.unwrap_or(Mode::Script)) == Mode::Designed;
        if designed && mode.is_some() && !self.design_ok {
            return Err(self.design_refused());
        }
        if designed && model.is_some_and(|m| !m.designs_voices()) {
            return Err(tr!(lang, clone_voice::answer::DESIGNED_OMNIVOICE));
        }
        if designed && !fields.is_empty() {
            return Err(tr!(lang, clone_voice::answer::DESIGNED_NO_SOURCE));
        }
        let design = if design_values {
            Some(self.check_design_values(values)?)
        } else {
            None
        };
        if phase == Phase::Late
            && (mode.is_some()
                || language.is_some()
                || model.is_some()
                || models_list.is_some()
                || mic.is_some()
                || !fields.is_empty())
        {
            return Err(late_refused());
        }
        if let Some(m) = model
            && !m.speaks(language.unwrap_or(&self.language))
        {
            return Err(tr!(
                lang,
                clone_voice::answer::NOT_SPOKEN,
                model = m.display_name()
            ));
        }
        // Apply.
        let before = self.complete(self.at);
        let old_mode = self.mode;
        let mut applied = Vec::new();
        for (k, v) in &fields {
            match *k {
                "url" => self.url = v.clone(),
                "start" => self.start = v.clone(),
                "end" => self.end = v.clone(),
                _ => self.path = v.clone(),
            }
            applied.push(k.to_string());
        }
        if fields.iter().any(|(k, _)| *k == "url") && mode.is_none() {
            mode = Some(Mode::Video);
        }
        if fields.iter().any(|(k, _)| *k == "start") && fields.iter().any(|(k, _)| *k == "end") {
            link_use = Some(LINK_RANGE);
        }
        if let Some(u) = link_use {
            self.link_use = Some(u);
            if mode.is_none() {
                mode = Some(Mode::Video);
            }
            applied.push("link_use".into());
        }
        if fields.iter().any(|(k, _)| *k == "path") && mode.is_none() {
            mode = Some(Mode::File);
        }
        if let Some(m) = mode {
            self.mode = Some(m);
            applied.push("mode".into());
        }
        if let Some(n) = name {
            self.name = n.clone();
            if self.at == S::Details && !self.ask_language {
                // On the pre-filled ConfirmField step, a spoken new name updates
                // the field in place and stays for user confirmation.
                self.name_field.set_spoken(n);
            } else {
                self.name_field = ConfirmField::new(Some(n));
                self.name_field.confirmed = !self.page_source;
                self.name_known = true;
            }
            applied.push("name".into());
        }
        if let Some(l) = language {
            if l != self.language {
                self.preview = None;
                self.accepted = false;
            }
            self.language = l.into();
            self.language_known = true;
            applied.push("language".into());
        }
        if let Some((card, look)) = design {
            if let Some((fits, said)) = look {
                self.look = (fits.len() < GALLERY.len()).then_some(fits);
                self.look_words = Some(said);
                applied.push("voice".into());
            }
            if let Some(c) = card {
                self.set_card(c);
                applied.push("card".into());
            }
        }
        if let Some(m) = model {
            self.model = Some(m);
            self.model_given = true;
            self.also.clear();
            self.ticked = None;
            applied.push("model".into());
        }
        if let Some(l) = models_list {
            self.tick_models(&l)?;
            applied.push("models".into());
        }
        if let Some(i) = mic {
            self.use_mic(ctx, i).await?;
            applied.push("mic".into());
        }
        self.resolve_model();
        if self.mode != old_mode {
            self.file = None;
        }
        if self.mode.is_some() && applied.iter().any(|a| a == "mode") {
            // "C'est un fichier": the question about the source is answered.
            self.source_word = None;
        }
        if phase == Phase::Early {
            let own: &[&str] = match self.at {
                S::Mode => &["mode"],
                S::Details => &["name", "language"],
                S::Model => &["model", "models"],
                S::Gallery => &["card", "voice"],
                S::Audition => &["card", "language"],
                _ => &[],
            };
            if self.mode == Some(Mode::Designed) {
                // The first thing missing, always: a new card or language
                // is heard before it is added.
                let next = self.first_missing().unwrap_or_else(|| self.take_step());
                if next != self.at {
                    if self.at == S::Audition {
                        self.at = next;
                    } else {
                        self.go(next);
                    }
                }
            } else if Self::gathering(self.at) {
                let own_applied = applied.iter().any(|a| own.contains(&a.as_str()));
                if self.complete(self.at) && (own_applied || !before) {
                    self.advance();
                }
            } else {
                // At the take: a value that is now missing comes first; a
                // new mode takes its own take step.
                let next = self.first_missing().unwrap_or_else(|| self.take_step());
                if next != self.at {
                    self.go(next);
                }
            }
        } else if Self::gathering(self.at) && self.complete(self.at) {
            // A reference already made (a voice isolated from a video, the
            // hand-over): the name said on the details step completes it, and
            // the flow goes on; it is never asked again.
            self.advance();
        }
        // Another name said on the overwrite step settles it.
        if self.at == S::Conflict && !self.conflict_pending() {
            self.after_conflict();
        }
        let _ = ctx;
        Ok(applied)
    }

    /// On the overwrite step (a trusted confirm): "keep both" said, or
    /// another name, never the overwrite itself.
    fn spoken_on_confirm(&self, step: &Step, text: &str, lang: Lang) -> Option<super::ModelAnswer> {
        if self.at != S::Conflict {
            return None;
        }
        if let Some(voice::Spoken::Input(i @ Input::Action(_))) =
            voice::match_action(step, text, lang)
        {
            return Some(super::ModelAnswer::Input(i));
        }
        let short = cs_lang::fold(text).split_whitespace().count() <= 6;
        if short && cs_lang::lexicon(lang).has(cs_lang::lex::clone_voice::KEEP_BOTH, text) {
            return Some(super::ModelAnswer::Input(Input::Action("keep-both".into())));
        }
        let mut v = self.spoken_values(text)?;
        v.retain(|k, _| k == "name");
        (!v.is_empty()).then_some(super::ModelAnswer::Values(v))
    }

    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        // The person's name, not the voice's: the step reads it.
        if self.at == S::Discussion {
            return None;
        }
        // "Un autre vocal" is an action, never a name.
        if self.page_source && is_other_note(self.lang, text) {
            return None;
        }
        if self.phase() == Phase::Closed {
            return None;
        }
        if matches!(self.at, S::Gallery | S::Audition) {
            let cards = self.shown_cards();
            if let Some(i) = ordinal_pick(self.lang, text, cards.len()) {
                let mut m = Map::new();
                m.insert("card".into(), cards[i].id.into());
                return Some(m);
            }
        }
        let models: Vec<(&str, Vec<String>)> = self
            .models
            .iter()
            .filter(|m| m.installed)
            .map(|m| (m.id.as_str(), Self::model_words(m.id)))
            .collect();
        let at_details = self.at == S::Details;
        // A spoken confirmation or option must not become the new name
        // when the slot reader runs before the step's answer handler.
        if at_details
            && !self.ask_language
            && self.spoken_answer(&self.step(), text, self.lang).is_some()
        {
            return None;
        }
        let shown_name = self.shown_name();
        // Several models named together, or all of them: one voice each.
        let usable: Vec<ModelInfo> = self
            .models
            .iter()
            .filter(|m| self.usable().contains(&m.id))
            .cloned()
            .collect();
        let several = super::intent::read_models(self.lang, text, &usable);
        let read = slots::read(
            text,
            &ReadCtx {
                lang: self.lang,
                asks_name: at_details,
                at_details,
                shown_name: &shown_name,
                shown_language: &self.language,
                models,
                designed: self.mode == Some(Mode::Designed),
            },
        );
        // On ConfirmField (`S::Details` without language picker), spoken
        // corrections ("no, Alicia" / "Alicia") fill the field for confirmation
        // unless slots::read already extracted richer slots (language/model/mode).
        // When `slots::read` already cleaned the name (e.g. stripping articles),
        // keep that cleaner value unless the user said a "no, ..." correction.
        if at_details
            && !self.ask_language
            && several.len() < 2
            && read.as_ref().is_none_or(|m| m.keys().all(|k| k == "name"))
        {
            if let Some(m) = read
                && !matches!(
                    ConfirmField::parse_spoken(self.lang, text, self.name_field.has_value()),
                    Some(super::params::ConfirmReply::No(_))
                )
            {
                return Some(m);
            }
            return self.name_field.spoken_values("name", self.lang, text);
        }
        let mut v = match read {
            Some(v) => v,
            None if several.len() >= 2 => Map::new(),
            None => return None,
        };
        if several.len() >= 2 {
            v.remove("model");
            v.insert(
                "models".into(),
                several
                    .iter()
                    .map(|m| m.as_str())
                    .collect::<Vec<_>>()
                    .into(),
            );
        }
        // A description that fits one card names it; one that fits none is
        // the model's to answer.
        if let Some(look) = v.get("voice").and_then(Value::as_str) {
            let words: Vec<String> = look.split(',').map(String::from).collect();
            let fits: Vec<&GalleryCard> = GALLERY.iter().filter(|c| card_fits(c, &words)).collect();
            match fits.as_slice() {
                [] => return None,
                [only] => {
                    v.remove("voice");
                    v.insert("card".into(), only.id.into());
                }
                _ => {}
            }
        }
        Some(v)
    }

    /// The microphone step: a name said ("le micro du MacBook") is matched
    /// in code against the listed microphones.
    fn spoken_answer(
        &self,
        step: &Step,
        text: &str,
        lang: cs_lang::Lang,
    ) -> Option<super::voice::Spoken> {
        // Whose discussion: what the user said is the name (a discussion
        // pressed by its label was matched before, as a visible action).
        if self.at == S::Discussion {
            let t = cs_lang::trim_heard(text);
            if t.is_empty() {
                return None;
            }
            if let Some(g) = &self.who_guess
                && let Some(r) = super::near::reply(lang, t, g)
            {
                let input = match r {
                    super::near::Reply::Other(v) => {
                        let mut m = Map::new();
                        m.insert("heard".into(), v.into());
                        Input::Form(m)
                    }
                    r => super::near::input(r),
                };
                return Some(super::voice::Spoken::Input(input));
            }
            // "Open the discussion with Alice": the name in it.
            let named = super::open_discussion::read_request(lang, t).and_then(|r| r.person);
            let name = match named {
                Some(n) => n,
                // A sentence is not a name: never searched on the page; it
                // goes on as a request.
                None if t.split_whitespace().count() > MAX_HEARD_NAME_WORDS => {
                    log::info!(
                        "clone_voice: {} words heard on the discussion step: not a name",
                        t.split_whitespace().count()
                    );
                    return None;
                }
                None => t.to_string(),
            };
            let mut m = Map::new();
            m.insert("heard".into(), name.into());
            return Some(super::voice::Spoken::Input(Input::Form(m)));
        }
        // "Utilise un autre vocal", at any step before the consent: back to
        // the notes (or more of them from the page).
        if self.page_source && self.phase() != Phase::Closed && is_other_note(lang, text) {
            return Some(super::voice::Spoken::Input(Input::Action(
                "other-note".into(),
            )));
        }
        if self.at == S::VideoWay {
            if let Some((a, b)) = said_range(text) {
                let mut m = Map::new();
                m.insert("start".into(), a.into());
                m.insert("end".into(), b.into());
                return Some(super::voice::Spoken::Input(Input::Form(m)));
            }
            if let Some(u) = link_use_said(lang, text) {
                return Some(super::voice::Spoken::Input(Input::Choice(u.into())));
            }
        }
        // "Zones trois mini": the model step's models, matched loosely.
        if self.at == S::Model {
            let usable = self.usable();
            let shown: Vec<&ModelInfo> = self
                .models
                .iter()
                .filter(|m| usable.contains(&m.id))
                .collect();
            let options: Vec<(&str, &str)> = shown
                .iter()
                .map(|m| (m.id.as_str(), m.name.as_str()))
                .collect();
            if let Some(i) = super::intent::pick_model(lang, text, &options) {
                return Some(super::voice::Spoken::Input(Input::Choice(
                    shown[i].id.as_str().to_string(),
                )));
            }
        }
        if self.at == S::Candidates {
            // "écoute le premier", "le deuxième"; the lengths and "le
            // recommandé" are the options' aliases.
            use super::isolate_voices::{VoiceCommand, voice_command};
            match voice_command(self.lang, text, self.candidates.len() as u32) {
                Some(VoiceCommand::Listen(n)) => {
                    return Some(super::voice::Spoken::Input(Input::Action(format!(
                        "listen-{n}"
                    ))));
                }
                Some(VoiceCommand::Clone(n)) => {
                    return Some(super::voice::Spoken::Input(Input::Choice(format!(
                        "cand-{}",
                        n - 1
                    ))));
                }
                None => {}
            }
        }
        if self.at == S::Details && !self.ask_language {
            let said = super::voice::normalise(text);
            for (label, action) in [
                (tr!(lang, clone_voice::CHANGE_MODEL), "change-model"),
                (tr!(lang, clone_voice::CHANGE_LANGUAGE), "change-language"),
                (tr!(lang, params::confirm::NO_CHANGE), "correct"),
            ] {
                if said == super::voice::normalise(&label)
                    && (action == "correct"
                        || (self.mode != Some(Mode::Designed)
                            && (action != "change-model" || self.models.len() > 1)))
                {
                    return Some(super::voice::Spoken::Input(Input::Action(action.into())));
                }
            }
            if let Some(a) = super::voice::match_action(step, text, lang) {
                return Some(a);
            }
            if let Some(a) = self.name_field.spoken_answer(lang, text) {
                return Some(a);
            }
            return None;
        }
        if let Some(s) = super::voice::match_spoken(step, text, lang) {
            return Some(s);
        }
        if self.at != S::Mic {
            return None;
        }
        match match_device(lang, text, &self.mics) {
            Match::One(i) => Some(super::voice::Spoken::Input(Input::Choice(format!("in{i}")))),
            _ => None,
        }
    }

    /// The model relaying "un autre vocal", or a model's name as the user
    /// said it, is read like the spoken words.
    fn model_answer(&self, answer: &Value) -> Option<super::ModelAnswer> {
        if self.at == S::Details
            && !self.ask_language
            && !answer
                .as_str()
                .is_some_and(|text| is_other_note(self.lang, text))
            && answer.get("language").is_none()
            && let Some(m) = self.name_field.model_answer("name", self.lang, answer)
        {
            return Some(m);
        }
        let text = answer.as_str()?;
        if self.page_source && self.phase() != Phase::Closed && is_other_note(self.lang, text) {
            return Some(super::ModelAnswer::Input(Input::Action(
                "other-note".into(),
            )));
        }
        None
    }

    fn answer_as_values(&self, step_id: &str, answer: &Value) -> Option<Map<String, Value>> {
        let mut m = Map::new();
        match step_id {
            "mode" => {
                m.insert("mode".into(), answer.as_str()?.into());
            }
            "model" => {
                m.insert("model".into(), answer.as_str()?.into());
            }
            "gallery" => {
                m.insert("card".into(), answer.as_str()?.into());
            }
            "details" => {
                for k in ["name", "language"] {
                    if let Some(v) = answer.get(k) {
                        m.insert(k.into(), v.clone());
                    }
                }
            }
            _ => return None,
        }
        (!m.is_empty()).then_some(m)
    }

    fn slots(&self) -> Value {
        let mut missing = Vec::new();
        if self.mode.is_none() {
            missing.push("mode");
        }
        if !self.name_known {
            missing.push("name");
        }
        if !self.language_known {
            missing.push("language");
        }
        if self.mode == Some(Mode::Designed) {
            if self.card.is_none() {
                missing.push("card");
            }
        } else if self.model.is_none() {
            missing.push("model");
        }
        if self.mode == Some(Mode::Designed) {
            return json!({
                "mode": "designed",
                "name": self.name_known.then(|| self.name.clone()),
                "language": self.language.clone(),
                "card": self.card,
                "cards_shown": self.shown_cards().iter().map(|c| c.id).collect::<Vec<_>>(),
                "heard": self.preview.is_some(),
                "missing": missing,
            });
        }
        let mut v = json!({
            "mode": self.mode.map(Mode::id),
            "name": self.name_known.then(|| self.name.clone()),
            "language": self.language_known.then(|| self.language.clone()),
            "model": self.model.map(|m| m.as_str()),
            "missing": missing,
        });
        if let Some(m) = &self.mic_name {
            v["mic"] = m.clone().into();
        }
        v
    }

    fn browser(&mut self) -> Option<&mut FileBrowser> {
        (self.at == S::File).then_some(&mut self.browser)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shipped entry has its own short text on the model step, in
    /// English and French; the step says it, not a text by capability.
    #[test]
    fn each_shipped_entry_has_its_own_model_step_text() {
        for id in cs_engine::ModelId::all() {
            for lang in [Lang::English, Lang::French] {
                assert!(
                    cs_lang::entry_text(lang, "clone_summary", id.as_str()).is_some(),
                    "{id:?} {lang:?}"
                );
            }
        }
        assert!(cs_lang::entry_text(Lang::French, "clone_summary", "user-entry").is_none());
    }

    #[test]
    fn times() {
        assert_eq!(parse_time("65"), Some(65.0));
        assert_eq!(parse_time("1:05.5"), Some(65.5));
        assert_eq!(parse_time("1:02:03"), Some(3723.0));
        assert_eq!(parse_time("0,5"), Some(0.5));
        assert_eq!(parse_time("1:75"), None);
        assert_eq!(parse_time("-3"), None);
        assert_eq!(parse_time("abc"), None);
    }

    /// The scripts are the app's (`src/lib/scripts.ts`), word for word.
    #[test]
    fn scripts_match_the_app() {
        let ts = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../src/lib/scripts.ts"
        ))
        .unwrap();
        for id in LANGUAGES {
            let native = Lang::from_code(id).native_name();
            let script = super::script(id).unwrap();
            let at = ts.find(&format!("id: '{id}'")).unwrap();
            let block = &ts[at..];
            assert!(block.contains(&format!("nativeName: '{native}'")), "{id}");
            let s = &block[block.find("script:").unwrap()..];
            let s = &s[..s.find("},").unwrap()];
            let joined: String = s.split('\'').skip(1).step_by(2).collect();
            assert_eq!(joined, script, "{id}");
        }
    }
}

#[cfg(test)]
mod mic_tests {
    use super::super::fake::{FakeDevices, FakeHost};
    use super::super::{Ctx, Expect, Input, WorkflowDef, WorkflowHost};
    use super::*;
    use std::sync::Arc;

    fn host(mics: &[&str]) -> (Arc<dyn WorkflowHost>, Arc<FakeDevices>) {
        let devices = Arc::new(FakeDevices::new(mics));
        let fake = FakeHost::default();
        *fake.devices.lock().unwrap() = Some(devices.clone());
        (Arc::new(fake), devices)
    }

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    /// The model step: the current model first, marked; one that cannot
    /// clone (Kokoro) shown first but disabled with why; then the models
    /// that clone. "Le premier" is the first selectable one.
    #[tokio::test]
    async fn the_current_model_comes_first_and_ordinals_skip_the_disabled() {
        for (current, want_first, want_pick) in [
            (ModelId::Zonos3Mini, "zonos3-mini", "zonos3-mini"),
            (ModelId::from_static("kokoro"), "kokoro", "omnivoice"),
        ] {
            let fake = FakeHost::default();
            fake.models
                .lock()
                .unwrap()
                .push(ModelInfo::new(ModelId::from_static("kokoro"), true));
            *fake.current_model.lock().unwrap() = Some(current);
            let h: Arc<dyn WorkflowHost> = Arc::new(fake);
            let stage = crate::stage::Stage::new("fr");
            let ctx = Ctx {
                host: &h,
                stage: &stage,
                lang: cs_lang::Lang::French,
                stop: Default::default(),
                detach: Default::default(),
            };
            let wf = Def
                .start(
                    &ctx,
                    &args(json!({"mode": "script", "name": "Ana", "language": "fr", "choose_model": true})),
                )
                .await
                .unwrap();
            let step = wf.step();
            assert_eq!(step.id, "model");
            let Expect::Choice { options } = &step.expects else {
                panic!()
            };
            assert_eq!(options[0].id, want_first);
            assert!(
                options[0]
                    .description
                    .as_deref()
                    .unwrap()
                    .starts_with("Modèle actuel"),
                "{:?}",
                options[0]
            );
            if want_first == "kokoro" {
                assert!(
                    options[0]
                        .disabled
                        .as_deref()
                        .unwrap()
                        .contains("clone pas")
                );
            }
            let picked =
                match super::super::voice::match_spoken(&step, "le premier", cs_lang::Lang::French)
                {
                    Some(super::super::voice::Spoken::Input(Input::Choice(id))) => id,
                    _ => panic!(),
                };
            assert_eq!(picked, want_pick, "{current:?}");
        }
    }

    /// A model whose entry declares cloning is in the model step in each
    /// of its states, with why and the way forward: a token (explained,
    /// typed in the settings), the terms, its cloning parts to install;
    /// ready, it is selectable.
    #[tokio::test]
    async fn a_model_that_clones_once_completed_shows_its_state_and_way_forward() {
        use cs_engine::{CloneState as C, Component};
        let pocket = ModelId::named("pocket-tts").unwrap();
        let page = "https://huggingface.co/kyutai/pocket-tts".to_string();
        for (state, reason, button) in [
            (
                C::NeedsToken {
                    page: page.clone(),
                    bytes: 219_000_000,
                },
                Some("jeton Hugging Face"),
                Some(("act-token-pocket-tts", "Saisir le jeton pour Pocket TTS")),
            ),
            (
                C::NeedsTerms { page: page.clone() },
                Some("acceptez les conditions"),
                Some(("act-token-pocket-tts", "Saisir le jeton")),
            ),
            (
                C::NeedsInstall {
                    component: Component::Cloning,
                    bytes: 219_000_000,
                },
                Some("voix toutes prêtes seulement"),
                Some((
                    "act-install-pocket-tts",
                    "Installer le clonage de Pocket TTS (219 Mo)",
                )),
            ),
            (C::Ready, None, None),
        ] {
            let fake = FakeHost::default();
            let mut m = ModelInfo::new(pocket, true);
            m.clones = state.ready();
            m.cloning = Some(state.clone());
            fake.models.lock().unwrap().push(m);
            let h: Arc<dyn WorkflowHost> = Arc::new(fake);
            let stage = crate::stage::Stage::new("fr");
            let ctx = Ctx {
                host: &h,
                stage: &stage,
                lang: cs_lang::Lang::French,
                stop: Default::default(),
                detach: Default::default(),
            };
            let wf = Def
                .start(
                    &ctx,
                    &args(json!({"mode": "script", "name": "Ana", "language": "fr", "choose_model": true})),
                )
                .await
                .unwrap();
            let step = wf.step();
            assert_eq!(step.id, "model");
            let Expect::Choice { options } = &step.expects else {
                panic!()
            };
            let o = options.iter().find(|o| o.id == "pocket-tts").unwrap();
            match reason {
                Some(r) => assert!(o.disabled.as_deref().unwrap().contains(r), "{o:?}"),
                None => assert!(o.disabled.is_none(), "{o:?}"),
            }
            let body = serde_json::to_string(&step.body).unwrap();
            match button {
                Some((id, label)) => {
                    assert!(body.contains(id), "{body}");
                    assert!(body.contains(label), "{body}");
                }
                None => assert!(!body.contains("pocket-tts"), "{body}"),
            }
        }
    }

    /// The token step explains, opens the settings, never takes the token;
    /// the install goes through the host's request and the step goes on
    /// with the model selected.
    #[tokio::test]
    async fn the_token_step_and_the_install_go_back_to_the_model_selected() {
        use cs_engine::{CloneState as C, Component};
        let pocket = ModelId::named("pocket-tts").unwrap();
        let fake = Arc::new(FakeHost::default());
        let mut m = ModelInfo::new(pocket, true);
        m.clones = false;
        m.cloning = Some(C::NeedsToken {
            page: "https://huggingface.co/kyutai/pocket-tts".into(),
            bytes: 219_000_000,
        });
        fake.models.lock().unwrap().push(m);
        let h: Arc<dyn WorkflowHost> = fake.clone();
        let stage = crate::stage::Stage::new("fr");
        let ctx = Ctx {
            host: &h,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut wf = Def
            .start(
                &ctx,
                &args(json!({"mode": "script", "name": "Ana", "language": "fr", "choose_model": true})),
            )
            .await
            .unwrap();
        wf.answer(&ctx, Input::Action("token-pocket-tts".into()))
            .await
            .unwrap();
        let step = wf.step();
        assert_eq!(step.id, "token");
        let body = serde_json::to_string(&step.body).unwrap();
        assert!(
            body.contains("act-settings") && body.contains("act-page"),
            "{body}"
        );
        assert!(
            !matches!(step.expects, Expect::Form { .. }),
            "no field for the token"
        );
        wf.answer(&ctx, Input::Action("settings".into()))
            .await
            .unwrap();
        assert!(
            fake.calls
                .lock()
                .unwrap()
                .contains(&"token settings".to_string())
        );
        // Still no token: said so, the step stays.
        assert!(wf.answer(&ctx, Input::Choice("done".into())).await.is_err());
        // The token saved: the install is offered on the model step.
        for m in fake.models.lock().unwrap().iter_mut() {
            if m.id == pocket {
                m.cloning = Some(C::NeedsInstall {
                    component: Component::Cloning,
                    bytes: 219_000_000,
                });
            }
        }
        wf.answer(&ctx, Input::Choice("done".into())).await.unwrap();
        assert_eq!(wf.step().id, "model");
        wf.answer(&ctx, Input::Action("install-pocket-tts".into()))
            .await
            .unwrap();
        assert_eq!(wf.step().id, "model-install");
        wf.progress(&ctx).await;
        assert!(
            fake.calls
                .lock()
                .unwrap()
                .contains(&"install pocket-tts".to_string())
        );
        assert_ne!(
            wf.step().id,
            "model",
            "the model is chosen and the flow goes on"
        );
    }

    /// "Cloner une nouvelle voix avec ce modèle" (`choose_voice_for_model`):
    /// the first step, the model already chosen; never a mode on its own.
    #[tokio::test]
    async fn a_clone_with_a_model_chosen_opens_at_the_first_step() {
        let (h, _devices) = host(&["Microphone MacBook Pro"]);
        let stage = crate::stage::Stage::new("fr");
        let ctx = Ctx {
            host: &h,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let wf = Def
            .start(&ctx, &args(json!({"model": "zonos3-mini"})))
            .await
            .unwrap();
        assert_eq!(wf.step().id, "mode");
        assert_eq!(wf.slots()["model"], "zonos3-mini");
    }

    #[tokio::test]
    async fn the_microphone_is_chosen_before_the_take() {
        let (h, devices) = host(&["Microphone MacBook Pro", "Yeti Stereo Microphone"]);
        let stage = crate::stage::Stage::new("fr");
        let ctx = Ctx {
            host: &h,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let start =
            json!({"mode": "script", "name": "Ana", "language": "fr", "model": "zonos3-mini"});
        let mut wf = Def.start(&ctx, &args(start.clone())).await.unwrap();
        let step = wf.step();
        assert_eq!(step.id, "mic");
        let Expect::Choice { options } = &step.expects else {
            panic!()
        };
        let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["in0", "in1", "keep"]);
        assert!(step.say.contains("Microphone MacBook Pro"));
        // Said: matched in code against the names.
        assert!(matches!(
            wf.spoken_answer(&step, "le Yeti", cs_lang::Lang::French),
            Some(super::super::voice::Spoken::Input(Input::Choice(id))) if id == "in1"
        ));
        assert!(matches!(
            wf.spoken_answer(&step, "oui", cs_lang::Lang::French),
            Some(super::super::voice::Spoken::Input(Input::Choice(id))) if id == "keep"
        ));
        wf.answer(&ctx, Input::Choice("in1".into())).await.unwrap();
        let rec = wf.step();
        assert_eq!(rec.id, "record");
        assert!(matches!(
            rec.expects,
            Expect::Take {
                auto_end: Some(AutoEnd::Script),
                ..
            }
        ));
        assert_eq!(*devices.switches.lock().unwrap(), ["input mic1 Take"]);
        // Kept: no switch.
        let (h2, devices2) = host(&["A", "B"]);
        let ctx2 = Ctx {
            host: &h2,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut wf = Def.start(&ctx2, &args(start.clone())).await.unwrap();
        wf.answer(&ctx2, Input::Choice("keep".into()))
            .await
            .unwrap();
        assert_eq!(wf.step().id, "record");
        assert!(devices2.switches.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn one_input_skips_the_step_and_one_named_up_front_fills_it() {
        let stage = crate::stage::Stage::new("fr");
        let (h, _) = host(&["Only Mic"]);
        let ctx = Ctx {
            host: &h,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let base = json!({"mode": "free", "name": "Ana", "language": "fr", "model": "zonos3-mini"});
        let wf = Def.start(&ctx, &args(base.clone())).await.unwrap();
        assert_eq!(wf.step().id, "record");
        assert!(matches!(
            wf.step().expects,
            Expect::Take {
                auto_end: Some(AutoEnd::Free),
                ..
            }
        ));
        let (h, devices) = host(&["Microphone MacBook Pro", "AirPods de John"]);
        let ctx = Ctx {
            host: &h,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut a = args(base.clone());
        a.insert("mic".into(), "le micro du casque".into());
        let wf = Def.start(&ctx, &a).await.unwrap();
        assert_eq!(wf.step().id, "record");
        assert_eq!(*devices.switches.lock().unwrap(), ["input mic1 Take"]);
        assert_eq!(wf.slots()["mic"], "AirPods de John");
        // Unknown or ambiguous: refused, nothing switched.
        let (h, devices) = host(&["Yeti A", "Yeti B"]);
        let ctx = Ctx {
            host: &h,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut a = args(base);
        a.insert("mic".into(), "le Yeti".into());
        let e = Def.start(&ctx, &a).await.err().unwrap();
        assert!(e.contains("Yeti A") && e.contains("Yeti B"), "{e}");
        assert!(devices.switches.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn saying_oui_on_name_confirmation_is_expected_and_advances_instantly() {
        let stage = crate::stage::Stage::new("fr");
        let (h, _) = host(&["Only Mic"]);
        let wfs = super::super::Workflows::new(stage, h);
        let mut a = Map::new();
        a.insert("mode".into(), json!("script"));
        wfs.start("clone_voice", &a, super::super::Origin::Voice)
            .await
            .unwrap();
        // The name can still be accepted or corrected by voice.
        assert!(wfs.expects_spoken("oui").await);
        assert!(wfs.expects_spoken("Oui.").await);
        assert!(wfs.expects_spoken("non, le corriger").await);
        assert!(wfs.expects_spoken("changer de langue").await);
        assert!(wfs.expects_spoken("non").await);
        assert!(wfs.expects_spoken("oui, c'est ça").await);

        // Spoken acceptance submits the displayed name.
        let out = wfs.spoken_instant("oui").await.expect("oui answered");
        assert_eq!(out.view["step"]["id"], "record");

        // Fresh run: saying "non" enters correction mode instantly, then "oui, c'est ça" confirms.
        wfs.cancel(None).await.unwrap();
        wfs.start("clone_voice", &a, super::super::Origin::Voice)
            .await
            .unwrap();
        let stayed = wfs.spoken_instant("non").await.expect("non answered");
        assert_eq!(stayed.view["step"]["id"], "details");
        let confirmed = wfs
            .spoken_instant("oui, c'est ça")
            .await
            .expect("oui c est ca answered");
        assert_eq!(confirmed.view["step"]["id"], "record");
    }
}

/// `m` speaks `language` with what is installed: a model with one
/// component per language only in the languages installed.
fn speaks_installed(m: &cs_engine::ModelInfo, language: &str) -> bool {
    let code = language.split(['-', '_']).next().unwrap_or("");
    m.id.speaks(language)
        && (m.languages_installed.is_empty() || m.languages_installed.iter().any(|l| l == code))
}
