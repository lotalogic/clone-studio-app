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

//! Workflow parameters: what a workflow needs, declared as data
//! ([`super::WorkflowDef::params`]), and the one resolver that fills them
//! before the workflow starts.
//!
//! A value may come from several places, by priority (a higher one
//! replaces a lower one):
//!
//! 1. [`Source::Said`]: what the user says or clicks **during** the
//!    workflow, at any step and in any order (the workflow's `fill`,
//!    `spoken_values`: its slots). Always wins; the resolver does not see it.
//! 2. [`Source::Request`]: the request's own utterances (the pending
//!    request of the current task, [`super::intent::Pending`]), parsed in
//!    code by the parser of the parameter's [`Ty`] (lexicon patterns: "la
//!    voix d'Alice", "en anglais", "avec OmniVoice", "à John", "sur
//!    WhatsApp", "dans Téléchargements"); a later utterance replaces an
//!    earlier one ("Alice, non, Alicia"). What the user said wins over
//!    what a model passes.
//! 3. [`Source::Args`]: the start arguments. From the model they are kept
//!    only for parameters that declare this source, and those marked
//!    `said` only when the user said them in this task
//!    ([`super::said_by_user`]); hand-overs and code (clicks, matched
//!    utterances) are trusted.
//! 4. [`Source::Context`]: the session's context providers ([`Provider`]):
//!    the files chosen in the picker, then the file chosen last (the
//!    editor's open file is remembered as such); the messaging site shown
//!    now in place of the assistant view; the discussion open on that page
//!    (the recipient of a send made there). A file is taken from the
//!    context only when it is referred to ("ce fichier", `file: "last"`,
//!    `selection: true`), never because one happens to exist.
//! 5. [`Source::Default`]: the parameter's default, when it has one.
//!
//! `user_only` parameters (a consent, a confirmation) come from none of
//! these: only a trusted click on the step that asks them.
//!
//! Adding a parameter type: a [`Ty`] variant and its parser in
//! [`parse`]. Adding a context provider: a [`Provider`] in [`PROVIDERS`]
//! that says which type it fills.

use async_trait::async_trait;
use cs_lang::{Lang, tr};
use serde_json::{Map, Value, json};

use super::WorkflowHost;
use crate::stage::Stage;

/// Where a value came from (see the module's priorities).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Said,
    Args,
    Request,
    Context,
    Default,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Said => "said",
            Self::Args => "args",
            Self::Request => "request",
            Self::Context => "context",
            Self::Default => "default",
        }
    }
}

/// What kind of value a parameter takes: how it is read from an utterance
/// and which providers can fill it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    /// Free text (a message to say).
    Text,
    /// A new voice's name ("la voix d'Alice").
    VoiceName,
    /// Whose discussion to open on a page ("la voix d'Alice").
    Person,
    /// A language code ("en anglais").
    Language,
    /// A voice model that clones ("avec OmniVoice").
    VoiceModel,
    /// Several voice models that clone ("with OmniVoice and ZONOS", "with
    /// all of them"): one voice is made with each.
    VoiceModels,
    /// Who to send to ("à John").
    Recipient,
    /// A messaging site ("sur WhatsApp").
    Site,
    /// Files of the user's disk that have a sound (internal paths, never
    /// from a model).
    Files,
    /// Files of the user's disk of any kind, sent as they are (internal
    /// paths, never from a model).
    Attachments,
    /// The form a send takes ("as a document"): one of the site's
    /// [`crate::messaging_sites::SendForm`]s.
    SendForm,
    /// A known place of the disk ("dans Téléchargements").
    Place,
    /// One of the workflow's options.
    Choice,
    /// A voice of the user, by name.
    Voice,
    /// A link (a video).
    Url,
    /// A switch the workflow reads as true or false (`from_page`).
    Flag,
    /// What to do with a video or audio link: isolate its voices, or
    /// choose an excerpt (`clone_voice::link_use_said`).
    LinkUse,
    /// A length or a moment of a clip, in seconds (`2`, `1.5`, `0:12`).
    Seconds,
    /// A number counting from 1 among what the step shows (voice 2).
    Index,
    /// One of the assistant's brains, by its provider id, named as the AI
    /// to ask ("ask ChatGPT …": `openai`; `ask_brain`).
    Brain,
    /// The words for a named AI after its name ("ask ChatGPT *to summarise
    /// this book*"; `ask_brain`).
    Question,
    /// What a new project should do, said after the request to start one
    /// (`crate::projects::goal_said`).
    Goal,
    /// A project the user wants to work on, by its name
    /// (`crate::projects::name_said`).
    Project,
    /// A provider of the assistant's models, by its id, named anywhere in
    /// the request ("the models of <provider>";
    /// `crate::brains::provider_said`).
    Provider,
    /// A reasoning effort level, by its id ("with a high effort";
    /// `crate::brains::effort_said`). The model declares which it takes.
    Effort,
    /// Whether the request asks the assistant to reply automatically on the
    /// user's behalf (`watch_discussion.auto_reply` lexicon). Only preselects
    /// the automatic-reply option, which still requires the trusted confirm click.
    AutoReply,
    /// Outreach message form ("voice" or "text"), parsed from `outreach.form_*`.
    OutreachForm,
    /// Whether the request asks for an outreach campaign to a contacts file
    /// (`.csv` or `outreach.campaign` lexicon); read from `Source::Request` only.
    Outreach,
    /// Which of the user's sent messages: `voice_message` or `any`
    /// (`delete_message` lexicon, read with the whole request).
    MessageKind,
    /// An act of the session's action history, by its id (`#42`:
    /// `crate::action_history::parse_ref`).
    ActRef,
}

impl Ty {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::VoiceName => "voice-name",
            Self::Person => "person",
            Self::Language => "language",
            Self::VoiceModel => "voice-model",
            Self::VoiceModels => "voice-models",
            Self::Recipient => "recipient",
            Self::Site => "site",
            Self::Files => "files",
            Self::Attachments => "attachments",
            Self::SendForm => "send-form",
            Self::Place => "place",
            Self::Choice => "choice",
            Self::Voice => "voice",
            Self::Url => "url",
            Self::Flag => "flag",
            Self::LinkUse => "link-use",
            Self::Seconds => "seconds",
            Self::Index => "index",
            Self::Brain => "brain",
            Self::Question => "question",
            Self::Goal => "goal",
            Self::Project => "project",
            Self::Provider => "provider",
            Self::Effort => "effort",
            Self::AutoReply => "auto-reply",
            Self::OutreachForm => "outreach-form",
            Self::Outreach => "outreach",
            Self::MessageKind => "message-kind",
            Self::ActRef => "act-ref",
        }
    }

    /// Every type, for the readers that take one by its name.
    pub const ALL: [Ty; 30] = [
        Self::Text,
        Self::VoiceName,
        Self::Person,
        Self::Language,
        Self::VoiceModel,
        Self::VoiceModels,
        Self::Recipient,
        Self::Site,
        Self::Files,
        Self::Attachments,
        Self::SendForm,
        Self::Place,
        Self::Choice,
        Self::Voice,
        Self::Url,
        Self::Flag,
        Self::LinkUse,
        Self::Seconds,
        Self::Index,
        Self::Brain,
        Self::Question,
        Self::Goal,
        Self::Project,
        Self::Provider,
        Self::Effort,
        Self::AutoReply,
        Self::OutreachForm,
        Self::Outreach,
        Self::MessageKind,
        Self::ActRef,
    ];

    /// The type of that name ([`Self::as_str`]).
    pub fn named(name: &str) -> Option<Ty> {
        Self::ALL.into_iter().find(|t| t.as_str() == name)
    }
}

/// One parameter of a workflow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Param {
    /// The key in the workflow's arguments and values.
    pub key: &'static str,
    pub ty: Ty,
    /// The workflow cannot finish without it (its step asks).
    pub required: bool,
    /// Only a trusted click gives it: never a model, speech or context.
    pub user_only: bool,
    /// Where it may come from, besides what is said during the workflow.
    pub from: &'static [Source],
    /// From the model, kept only when the user said it in this task.
    pub said: bool,
    /// The step that asks it.
    pub ask: &'static str,
    /// The default, when it has one: a host value ([`Default`]).
    pub default: Option<Default>,
    /// A [`Ty::Choice`]'s values, when they are fixed (`mode`: script,
    /// free…), or the languages a [`Ty::Language`] may be: given to the
    /// model with the parameter, and checked on its values.
    pub options: &'static [&'static str],
}

/// A default a host gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Default {
    /// The language a new voice speaks by default; applied only when the
    /// parameter `with` was found in the request (a name said without a
    /// language: the voice speaks the usual one, shown and editable).
    Language { with: &'static str },
}

impl Param {
    pub const fn new(key: &'static str, ty: Ty, ask: &'static str) -> Self {
        Self {
            key,
            ty,
            required: false,
            user_only: false,
            from: &[Source::Args],
            said: false,
            ask,
            default: None,
            options: &[],
        }
    }
    pub const fn options(mut self, options: &'static [&'static str]) -> Self {
        self.options = options;
        self
    }
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub const fn user_only(mut self) -> Self {
        self.user_only = true;
        self.from = &[];
        self
    }
    pub const fn from(mut self, from: &'static [Source]) -> Self {
        self.from = from;
        self
    }
    pub const fn said(mut self) -> Self {
        self.said = true;
        self
    }
    pub const fn default(mut self, d: Default) -> Self {
        self.default = Some(d);
        self
    }
    pub fn takes(&self, s: Source) -> bool {
        !self.user_only && self.from.contains(&s)
    }
}

/// The parameters of a workflow as the model reads them (in its list).
pub fn model_list(params: &[Param]) -> Value {
    Value::Array(
        params
            .iter()
            .filter(|p| p.takes(Source::Args) || p.user_only)
            .map(|p| {
                let mut v = json!({
                    "key": p.key,
                    "type": p.ty.as_str(),
                    "required": p.required,
                    "user_only": p.user_only,
                });
                if !p.options.is_empty() {
                    v["options"] = json!(p.options);
                }
                v
            })
            .collect(),
    )
}

/// What the parsers match names against: the voice models, the names of
/// the user's voices.
#[derive(Debug, Clone, Copy, Default)]
pub struct Known<'a> {
    pub models: &'a [cs_engine::ModelInfo],
    pub voices: &'a [String],
}

/// The value of a [`Ty::Voice`] that is the user's own voice, recorded.
pub const OWN_VOICE: &str = "own";

/// The user's voice an utterance names ("with the voice of Bob", "with Bob's
/// voice"): the name read as for a new voice, then matched against the
/// user's voices (every word within one letter, either way); one fit only.
pub fn voice_named(lang: Lang, said: &str, voices: &[String]) -> Option<String> {
    let heard = super::intent::read_name(lang, said)?;
    // One name may be listed once per model: the names that fit, each once.
    let mut fit: Vec<&String> = Vec::new();
    for v in voices.iter().filter(|v| {
        super::said_loosely(std::slice::from_ref(&heard), v)
            || super::said_loosely(std::slice::from_ref(*v), &heard)
    }) {
        let key = cs_engine::voices::voice_name_key(v);
        if !fit
            .iter()
            .any(|f| cs_engine::voices::voice_name_key(f) == key)
        {
            fit.push(v);
        }
    }
    match fit.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

/// The send form an utterance names ("as a document", "comme message
/// vocal"); when it names both, the later one.
pub fn send_form_said(lang: Lang, said: &str) -> Option<crate::messaging_sites::SendForm> {
    use crate::messaging_sites::SendForm;
    use cs_lang::lex::voice_message as vm;
    let lex = cs_lang::lexicon(lang);
    match (
        lex.find(vm::AS_VOICE_MESSAGE, said),
        lex.find(vm::AS_DOCUMENT, said),
    ) {
        (Some(_), None) => Some(SendForm::VoiceMessage),
        (None, Some(_)) => Some(SendForm::Document),
        (Some(v), Some(d)) if v.0 > d.0 => Some(SendForm::VoiceMessage),
        (Some(_), Some(_)) => Some(SendForm::Document),
        (None, None) => None,
    }
}

/// Whether `said` asks the assistant to reply automatically on the user's
/// behalf (`watch_discussion.auto_reply` lexicon). Never switches automatic
/// replies on by itself: only preselects the option leading to the trusted
/// confirm screen.
pub fn auto_reply_said(lang: Lang, said: &str) -> bool {
    cs_lang::lexicon(lang).has(cs_lang::lex::watch_discussion::AUTO_REPLY, said)
}

/// The outreach form an utterance names ("voice" or "text"); when both appear,
/// the later one wins.
pub fn outreach_form_said(lang: Lang, said: &str) -> Option<crate::outreach::OutreachForm> {
    use crate::outreach::OutreachForm;
    use cs_lang::lex::outreach as ow;
    let lex = cs_lang::lexicon(lang);
    match (
        lex.find(ow::FORM_VOICE, said),
        lex.find(ow::FORM_TEXT, said),
    ) {
        (Some(_), None) => Some(OutreachForm::Voice),
        (None, Some(_)) => Some(OutreachForm::Text),
        (Some(v), Some(t)) if v.0 > t.0 => Some(OutreachForm::Voice),
        (Some(_), Some(_)) => Some(OutreachForm::Text),
        (None, None) => None,
    }
}

/// Whether `said` asks for an outreach campaign to a contacts file (a `.csv`
/// mention or `outreach.campaign` lexicon).
pub fn outreach_said(lang: Lang, said: &str) -> bool {
    let has_csv = said
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '"' | '\'' | '(' | ')'))
        .any(|w| {
            let trimmed = w.trim_end_matches(['.', '!', '?']);
            trimmed.len() > 4 && trimmed.to_ascii_lowercase().ends_with(".csv")
        });
    has_csv || cs_lang::lexicon(lang).has(cs_lang::lex::outreach::CAMPAIGN, said)
}

/// A contact or discussion named in a watch or messaging request
/// ("discussion with Alice", "message from Alice", "reply to Alice Taylor"),
/// read in code from `watch_discussion.person_before` (falling back to
/// [`super::generated_audio::send_words`]). Never reads a voice phrase
/// ("the voice of Bob") as the discussion contact.
pub fn person_named(lang: Lang, said: &str) -> Option<String> {
    use cs_lang::lex::intent as iw;
    use cs_lang::lex::voice_commands::voice_message as vm;
    use cs_lang::lex::watch_discussion as wd;

    let lex = cs_lang::lexicon(lang);
    let toks = cs_lang::tokens(said);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    let mut found: Option<String> = None;
    // A contact phrase was said ("a message from my contact"): no name
    // after it is not a name somewhere else in the sentence.
    let mut marker = false;
    let mut i = 0;
    while i < toks.len() {
        if let Some(len) = lex.starts_at(wd::PERSON_BEFORE, &words, i) {
            marker = true;
            let start = i + len;
            if start < toks.len() {
                let first = words[start];
                let skip = lex.word(iw::NOT_NAMES, first)
                    || lex.word(vm::STOPS, first)
                    || lex.word(vm::ARTICLE, first)
                    || first.chars().count() < 2
                    || first.chars().any(|c| c.is_ascii_digit())
                    || crate::messaging_sites::by_said(lang, first).is_some()
                    // "my contact, reply for me": the next request, not a name.
                    || lex.starts_at(wd::AUTO_REPLY, &words, start).is_some()
                    // A name is written with a capital where the script
                    // has case ("from my contact reply with my voice").
                    || said[toks[start].start..].chars().next().is_some_and(|c| c.is_lowercase())
                    || lex.starts_at(wd::PERSON_BEFORE, &words, start).is_some()
                    || toks[start - 1].end < toks[start].start
                        && said[toks[start - 1].end..toks[start].start]
                            .chars()
                            .any(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'));
                if !skip {
                    let mut end = start;
                    while end < toks.len() && (end - start) < 4 {
                        if end > start
                            && (lex.word(vm::STOPS, words[end])
                                || lex.word(vm::ARTICLE, words[end])
                                || lex.starts_at(vm::NOTE, &words, end).is_some()
                                || lex.starts_at(vm::VOICE_OF, &words, end).is_some()
                                || lex.starts_at(vm::THEIR_VOICE, &words, end).is_some()
                                || lex.starts_at(wd::AUTO_REPLY, &words, end).is_some()
                                || lex.starts_at(wd::PERSON_BEFORE, &words, end).is_some()
                                || crate::messaging_sites::by_said(lang, words[end]).is_some())
                        {
                            break;
                        }
                        end += 1;
                        let next = toks.get(end).map_or(said.len(), |t| t.start);
                        if said[toks[end - 1].end..next]
                            .chars()
                            .any(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'))
                        {
                            break;
                        }
                    }
                    if end > start {
                        let raw = &said[toks[start].start..toks[end - 1].end];
                        let clean = cs_lang::trim_heard(raw.trim());
                        if !clean.is_empty()
                            && crate::messaging_sites::by_said(lang, clean).is_none()
                        {
                            found = Some(clean.to_string());
                        }
                    }
                }
            }
            i += len;
            continue;
        }
        i += 1;
    }
    if marker {
        return found;
    }
    super::generated_audio::send_words(lang, said).map(|(to, _)| to)
}

/// The value of type `ty` an utterance gives, if any (code only).
pub fn parse(lang: Lang, ty: Ty, said: &str, known: Known<'_>) -> Option<Value> {
    use super::{generated_audio, intent, open_files};
    let models = known.models;
    match ty {
        Ty::VoiceName => intent::read_name(lang, said).map(Value::from),
        Ty::Person => person_named(lang, said).map(Value::from),
        Ty::Language => intent::read_language(lang, said).map(Value::from),
        Ty::VoiceModel => intent::read_model(lang, said, models)
            .filter(|m| models.iter().any(|x| x.id == *m && x.installed && x.clones))
            .map(|m| Value::from(m.as_str())),
        Ty::VoiceModels => {
            let usable: Vec<cs_engine::ModelInfo> = models
                .iter()
                .filter(|m| m.installed && m.clones)
                .cloned()
                .collect();
            let ids = intent::read_models(lang, said, &usable);
            (ids.len() >= 2).then(|| ids.iter().map(|m| m.as_str()).collect::<Vec<_>>().into())
        }
        Ty::Recipient => generated_audio::send_words(lang, said).map(|(to, _)| to.into()),
        // A service no descriptor describes is kept as said: the workflow
        // refuses it rather than sending elsewhere.
        Ty::Site => generated_audio::send_words(lang, said)
            .and_then(|(_, site)| site)
            .or_else(|| crate::messaging_sites::host_of(lang, said))
            .or_else(|| crate::messaging_sites::unsupported_named(lang, said))
            .map(Value::from),
        Ty::Place => open_files::place_named(lang, said).map(Value::from),
        // A file is referred to, not named: the context fills it.
        Ty::Files | Ty::Attachments => {
            open_files::refers_to_selection(lang, said).then(|| json!("this"))
        }
        Ty::SendForm => send_form_said(lang, said).map(|f| Value::from(f.as_str())),
        // A voice explicitly named wins over "my voice"; otherwise "with my
        // voice" resolves to the user's own voice (`own`).
        Ty::Voice => voice_named(lang, said, known.voices)
            .map(Value::from)
            .or_else(|| {
                cs_lang::lexicon(lang)
                    .has(cs_lang::lex::voice_message::OWN_VOICE, said)
                    .then(|| json!(OWN_VOICE))
            }),
        Ty::LinkUse => super::clone_voice::link_use_said(lang, said).map(Value::from),
        // A link said in the request (a sentence or a pasted line).
        Ty::Url => cs_engine::media::find_link(said).map(Value::from),
        // "Ask ChatGPT to …": the AI named, and the words after its name.
        Ty::Brain => super::ask_brain::read(lang, said).map(|a| Value::from(a.provider)),
        Ty::Question => super::ask_brain::read(lang, said)
            .and_then(|a| a.question)
            .map(Value::from),
        Ty::Goal => crate::projects::goal_said(lang, said).map(Value::from),
        Ty::Project => crate::projects::name_said(lang, said).map(Value::from),
        // "The models of <provider>": the provider named, by the lexicon.
        Ty::Provider => crate::brains::provider_said(lang, said).map(Value::from),
        // "With a high effort": the level named, by the lexicon.
        Ty::Effort => crate::brains::effort_said(lang, said).map(Value::from),
        Ty::AutoReply => auto_reply_said(lang, said).then_some(Value::Bool(true)),
        Ty::OutreachForm => outreach_form_said(lang, said).map(|f| Value::from(f.as_str())),
        Ty::Outreach => outreach_said(lang, said).then_some(Value::Bool(true)),
        Ty::MessageKind => {
            super::delete_message::read_request(lang, said).map(|k| Value::from(k.as_str()))
        }
        // "#42" said or written: an id of the action history.
        Ty::ActRef => crate::action_history::ref_in(said).map(|n| Value::from(format!("#{n}"))),
        // Read with their step's own words (`edit_words`).
        Ty::Text | Ty::Choice | Ty::Flag | Ty::Seconds | Ty::Index => None,
    }
}

/// A closed type: its question offers the values to choose from.
fn closed(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Site
            | Ty::Voice
            | Ty::SendForm
            | Ty::OutreachForm
            | Ty::Choice
            | Ty::VoiceModel
            | Ty::Language
            | Ty::LinkUse
            | Ty::Brain
    )
}

fn ask_words(ty: Ty, lang: Lang) -> (String, String) {
    match ty {
        Ty::Site => (
            tr!(lang, params::ask::SITE),
            tr!(lang, params::field::VALUE),
        ),
        Ty::Recipient | Ty::Person => (
            tr!(lang, params::ask::RECIPIENT),
            tr!(lang, params::field::RECIPIENT),
        ),
        Ty::Voice => (
            tr!(lang, params::ask::VOICE),
            tr!(lang, params::field::VALUE),
        ),
        Ty::Text => (tr!(lang, params::ask::TEXT), tr!(lang, params::field::TEXT)),
        Ty::Goal => (
            tr!(lang, projects::ASK_GOAL),
            tr!(lang, projects::GOAL_FIELD),
        ),
        Ty::Project => (
            tr!(lang, params::ask::PROJECT),
            tr!(lang, params::field::PROJECT),
        ),
        Ty::VoiceName => (
            tr!(lang, params::ask::VOICE_NAME),
            tr!(lang, params::field::VOICE_NAME),
        ),
        Ty::SendForm => (
            tr!(lang, params::ask::SEND_FORM),
            tr!(lang, params::field::VALUE),
        ),
        Ty::Brain => (
            tr!(lang, params::ask::BRAIN),
            tr!(lang, params::field::VALUE),
        ),
        Ty::Question => (
            tr!(lang, params::ask::QUESTION),
            tr!(lang, params::field::QUESTION),
        ),
        _ => (
            tr!(lang, params::ask::VALUE),
            tr!(lang, params::field::VALUE),
        ),
    }
}

/// The one question that asks parameter `p`, from its declaration: its step
/// id is [`Param::ask`], its words come from the type (`params.toml`), never
/// from the workflow. A closed type offers `options` (a site, a voice, a
/// form…); an open one a text field prefilled with `value` (a [`Ty::Text`]
/// is dictated, a name field loses the punctuation speech to text adds).
/// The workflow adds what it shows around it (facts, buttons, a notice).
pub fn ask_step(
    p: &Param,
    lang: Lang,
    title: String,
    options: Vec<super::Opt>,
    value: String,
) -> super::Step {
    let (say, label) = ask_words(p.ty, lang);
    let expects = if closed(p.ty) {
        super::Expect::Choice { options }
    } else {
        super::Expect::Text { label, value }
    };
    let mut s = super::Step::new(p.ask, title, say, expects);
    s.can_back = false;
    match p.ty {
        Ty::Text | Ty::Question | Ty::Goal => {
            s.focus = 1;
            s.dictation = true;
        }
        Ty::Project | Ty::Recipient | Ty::Person | Ty::VoiceName => {
            s.focus = 1;
            s.name_field = true;
        }
        _ => {}
    }
    s
}

/// What a spoken reply means on a [`ConfirmField`] step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmReply {
    /// "yes", "that's right", "oui": accept the pre-filled value.
    Yes,
    /// "no" (with an optional replacement: "no, Real-estate", "non, c'est Immobilier").
    No(Option<String>),
    /// A new value said aloud (fills the field and stays for confirmation).
    Value(String),
}

/// Result of applying an input to a [`ConfirmField`] step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmOutcome {
    /// The user confirmed the value (click/Enter or spoken "yes").
    Confirmed(String),
    /// Stay on this step (a spoken value updated the field, or the user asked to correct).
    Stay,
}

/// Reusable step state for asking a value (project name, goal, voice name…)
/// with a pre-filled text field where the user confirms (click/Enter or "yes")
/// or corrects by typing or speaking.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConfirmField {
    /// What the field currently holds (pre-filled from speech or suggested).
    pub value: String,
    /// True after "no" / "No, change it" until a new value arrives.
    pub correcting: bool,
    /// Focus counter incremented on correction to re-focus the input.
    pub focus: u32,
    /// True once explicitly confirmed by click/Enter or spoken "yes".
    pub confirmed: bool,
}

impl ConfirmField {
    pub fn new(initial: Option<String>) -> Self {
        let value = initial
            .map(|s| cs_lang::trim_heard(&s).to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_default();
        Self {
            value,
            correcting: false,
            focus: 1,
            confirmed: false,
        }
    }

    pub fn has_value(&self) -> bool {
        !self.value.trim().is_empty()
    }

    /// Updates the pre-filled value from speech (or a model relay) and resets
    /// `correcting`, keeping the step on screen for user confirmation.
    pub fn set_spoken(&mut self, value: impl Into<String>) {
        let cleaned = cs_lang::trim_heard(&value.into()).to_string();
        if !cleaned.is_empty() {
            self.value = cleaned;
            self.correcting = false;
            self.confirmed = false;
        }
    }

    /// Builds the stage [`super::Step`] for parameter `p`: a single-field form
    /// pre-filled with `self.value`, Submit labelled "Yes" (when pre-filled) or
    /// "Continue" (when empty), and an `act-correct` button when pre-filled.
    pub fn step(&self, p: &Param, lang: Lang, title: String) -> super::Step {
        let (ask_say, label) = ask_words(p.ty, lang);
        let name_field = matches!(
            p.ty,
            Ty::Project | Ty::Recipient | Ty::Person | Ty::VoiceName
        );
        self.step_labelled(p.ask, title, ask_say, label, lang, name_field)
    }

    /// Like [`Self::step`], with workflow-specific question and field labels
    /// (for a generic [`Ty::Text`] parameter whose prompt is its own).
    pub fn step_labelled(
        &self,
        id: &'static str,
        title: String,
        ask_say: String,
        field_label: String,
        lang: Lang,
        name_field: bool,
    ) -> super::Step {
        let has = self.has_value();
        let say = if !has {
            ask_say
        } else if self.correcting {
            tr!(lang, params::confirm::SAY_OR_TYPE_AGAIN)
        } else {
            tr!(lang, params::confirm::IS_THAT_RIGHT, value = self.value)
        };
        let mut field = super::Field::text("text", field_label).value(self.value.clone());
        if has {
            field = field.help(say.clone());
        }
        let submit = if has {
            tr!(lang, params::confirm::YES)
        } else {
            tr!(lang, params::confirm::CONTINUE_LABEL)
        };
        let mut s = super::Step::new(
            id,
            title,
            say,
            super::Expect::Form {
                fields: vec![field],
                submit,
            },
        );
        s.can_back = false;
        s.focus = self.focus;
        s.name_field = name_field;
        if has {
            s.after.push(
                crate::stage::protocol::Node::trusted("confirm-actions", "stack")
                    .prop("direction", "row")
                    .prop("gap", "sm")
                    .child(
                        crate::stage::protocol::Node::trusted("act-correct", "button")
                            .prop("label", tr!(lang, params::confirm::NO_CHANGE))
                            .prop("tone", "secondary"),
                    ),
            );
        }
        s
    }

    /// Strips optional lead-in markers ("call it …", "c'est …") from a spoken value.
    fn clean_spoken_value(lang: Lang, raw: &str) -> Option<String> {
        let lex = cs_lang::lexicon(lang);
        let trimmed = cs_lang::trim_heard(raw);
        if trimmed.is_empty() {
            return None;
        }
        // Check pattern captures like "c'est {name}" first, then slot name markers.
        let extracted = lex
            .pattern(cs_lang::pat::owner_voice::NAME, trimmed)
            .and_then(|c| c.get("name").map(str::to_string))
            .unwrap_or_else(|| {
                let toks = cs_lang::tokens(trimmed);
                let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
                if let Some(n) = lex.starts_at(cs_lang::lex::slots::NAME_MARKERS, &words, 0)
                    && let Some(next) = toks.get(n)
                {
                    return trimmed[next.start..].to_string();
                }
                trimmed.to_string()
            });
        let final_val = cs_lang::trim_heard(&extracted);
        (!final_val.is_empty()).then(|| final_val.to_string())
    }

    /// Interprets an utterance while this confirmation step is shown.
    pub fn parse_spoken(lang: Lang, said: &str, has_value: bool) -> Option<ConfirmReply> {
        use super::voice::{is_cancel, normalise};
        use cs_lang::lex::owner_voice as w;
        let lex = cs_lang::lexicon(lang);
        let u = normalise(said);
        if u.is_empty() || is_cancel(lang, said) {
            return None;
        }
        if lex.is(w::NAME_YES, &u) {
            return has_value.then_some(ConfirmReply::Yes);
        }
        let toks = cs_lang::tokens(said);
        let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
        let mut at = 0;
        while let Some(n) = lex.starts_at(w::NAME_NO, &words, at) {
            at += n;
        }
        let from = |i: usize| toks.get(i).map_or("", |t| &said[t.start..]);
        if at > 0 {
            if !has_value {
                return None;
            }
            let rest = from(at);
            let rest_u = normalise(rest);
            let replacement = (!rest_u.is_empty() && !lex.is(w::NAME_YES, &rest_u))
                .then(|| Self::clean_spoken_value(lang, rest))
                .flatten();
            return Some(ConfirmReply::No(replacement));
        }
        if words.len() > 1 && lex.word(w::YES_LEAD, words[0]) {
            return Self::clean_spoken_value(lang, from(1)).map(ConfirmReply::Value);
        }
        Self::clean_spoken_value(lang, said).map(ConfirmReply::Value)
    }

    /// Maps spoken new values ("Real-estate", "no, Real-estate") into a `fill` map.
    pub fn spoken_values(&self, key: &str, lang: Lang, said: &str) -> Option<Map<String, Value>> {
        match Self::parse_spoken(lang, said, self.has_value())? {
            ConfirmReply::Value(v) | ConfirmReply::No(Some(v)) => {
                let mut m = Map::new();
                m.insert(key.to_string(), v.into());
                Some(m)
            }
            ConfirmReply::Yes | ConfirmReply::No(None) => None,
        }
    }

    /// Maps spoken confirmations ("yes", "c'est ça") and bare rejections ("no")
    /// into step actions.
    pub fn spoken_answer(&self, lang: Lang, said: &str) -> Option<super::voice::Spoken> {
        match Self::parse_spoken(lang, said, self.has_value())? {
            ConfirmReply::Yes => Some(super::voice::Spoken::Input(super::Input::Action(
                "confirm".into(),
            ))),
            ConfirmReply::No(None) => Some(super::voice::Spoken::Input(super::Input::Action(
                "correct".into(),
            ))),
            ConfirmReply::Value(_) | ConfirmReply::No(Some(_)) => None,
        }
    }

    /// Maps a model's relayed answer to the same confirmation/correction semantics.
    pub fn model_answer(
        &self,
        key: &str,
        lang: Lang,
        answer: &Value,
    ) -> Option<super::ModelAnswer> {
        let said = answer
            .as_str()
            .or_else(|| answer.get("text").and_then(Value::as_str))
            .or_else(|| answer.get(key).and_then(Value::as_str))?;
        let action = |a: &str| Some(super::ModelAnswer::Input(super::Input::Action(a.into())));
        let val = |v: String| {
            let mut m = Map::new();
            m.insert(key.to_string(), v.into());
            Some(super::ModelAnswer::Values(m))
        };
        match Self::parse_spoken(lang, said, self.has_value()) {
            Some(ConfirmReply::Yes) => action("confirm"),
            Some(ConfirmReply::No(None)) => action("correct"),
            Some(ConfirmReply::Value(v) | ConfirmReply::No(Some(v))) => val(v),
            None => {
                let t = cs_lang::trim_heard(said);
                (!t.is_empty()).then(|| val(t.to_string())).flatten()
            }
        }
    }

    /// Applies an [`super::Input`] (form submit, confirm, correct, or text).
    pub fn answer(
        &mut self,
        lang: Lang,
        p: &Param,
        input: super::Input,
    ) -> Result<ConfirmOutcome, String> {
        let (ask_say, _) = ask_words(p.ty, lang);
        self.answer_labelled(ask_say, input)
    }

    /// Like [`Self::answer`], with a workflow-specific prompt when empty.
    pub fn answer_labelled(
        &mut self,
        ask_say: String,
        input: super::Input,
    ) -> Result<ConfirmOutcome, String> {
        match input {
            super::Input::Form(m) => {
                let typed = m
                    .get("text")
                    .and_then(Value::as_str)
                    .map(cs_lang::trim_heard)
                    .unwrap_or_default();
                if !typed.is_empty() {
                    self.value = typed.to_string();
                }
                if !self.has_value() {
                    return Err(ask_say);
                }
                self.correcting = false;
                self.confirmed = true;
                Ok(ConfirmOutcome::Confirmed(self.value.clone()))
            }
            super::Input::Action(a) if a == "confirm" => {
                if !self.has_value() {
                    return Err(ask_say);
                }
                self.correcting = false;
                self.confirmed = true;
                Ok(ConfirmOutcome::Confirmed(self.value.clone()))
            }
            super::Input::Action(a) if a == "correct" && self.has_value() => {
                self.correcting = true;
                self.focus += 1;
                Ok(ConfirmOutcome::Stay)
            }
            super::Input::Text(t) => {
                let t = cs_lang::trim_heard(&t);
                if t.is_empty() {
                    return Err(ask_say);
                }
                self.set_spoken(t);
                Ok(ConfirmOutcome::Stay)
            }
            _ => Err(ask_say),
        }
    }
}

/// The answer to [`ask_step`]'s question, read by the type's parser: an
/// option chosen (its id), or words typed or said (an option they name, a
/// value the type's parser reads, else, for an open type, the words
/// themselves). `None`: it does not answer it.
pub fn read_answer(
    p: &Param,
    lang: Lang,
    input: &super::Input,
    options: &[super::Opt],
    known: Known<'_>,
) -> Option<Value> {
    match input {
        super::Input::Choice(id) if options.iter().any(|o| o.id == *id && o.disabled.is_none()) => {
            Some(id.clone().into())
        }
        super::Input::Text(t) => {
            let t = cs_lang::trim_heard(t);
            if t.is_empty() {
                return None;
            }
            match p.ty {
                Ty::Text
                | Ty::Question
                | Ty::Goal
                | Ty::Project
                | Ty::Recipient
                | Ty::Person
                | Ty::VoiceName => Some(t.into()),
                ty if closed(ty) => super::voice::named_option(lang, options, t)
                    .map(Value::from)
                    .or_else(|| parse(lang, ty, t, known))
                    .filter(|v| {
                        options.is_empty()
                            || v.as_str()
                                .is_some_and(|v| options.iter().any(|o| o.id == v))
                    }),
                ty => parse(lang, ty, t, known).or_else(|| Some(t.into())),
            }
        }
        _ => None,
    }
}

/// A source of values in the session (the picker's selection…).
#[async_trait]
pub trait Provider: Send + Sync {
    /// Whether it fills values of type `ty`.
    fn fills(&self, ty: Ty) -> bool;
    /// Its value now, if it has one.
    async fn value(&self, host: &dyn WorkflowHost, stage: &Stage) -> Option<Value>;
    fn name(&self) -> &'static str;
}

/// The files chosen in the picker that have a sound, in order.
pub struct SelectionFiles;

#[async_trait]
impl Provider for SelectionFiles {
    fn fills(&self, ty: Ty) -> bool {
        ty == Ty::Files
    }
    fn name(&self) -> &'static str {
        "selection"
    }
    async fn value(&self, _: &dyn WorkflowHost, stage: &Stage) -> Option<Value> {
        let s = stage.selection()?;
        let paths: Vec<Value> = s
            .sound_files()
            .iter()
            .map(|i| i.path.to_string_lossy().into_owned().into())
            .collect();
        (!paths.is_empty()).then_some(Value::Array(paths))
    }
}

/// Every file chosen in the picker (folders aside), in order: what a send
/// attaches as they are.
pub struct SelectionAll;

#[async_trait]
impl Provider for SelectionAll {
    fn fills(&self, ty: Ty) -> bool {
        ty == Ty::Attachments
    }
    fn name(&self) -> &'static str {
        "selection"
    }
    async fn value(&self, _: &dyn WorkflowHost, stage: &Stage) -> Option<Value> {
        let s = stage.selection()?;
        let paths: Vec<Value> = s
            .files()
            .iter()
            .map(|i| i.path.to_string_lossy().into_owned().into())
            .collect();
        (!paths.is_empty()).then_some(Value::Array(paths))
    }
}

/// The audio file chosen last in this session (a browser, the editor).
pub struct LastFile;

#[async_trait]
impl Provider for LastFile {
    fn fills(&self, ty: Ty) -> bool {
        matches!(ty, Ty::Files | Ty::Attachments)
    }
    fn name(&self) -> &'static str {
        "last-file"
    }
    async fn value(&self, host: &dyn WorkflowHost, _: &Stage) -> Option<Value> {
        let p = host.last_file().await?;
        Some(json!([p.to_string_lossy()]))
    }
}

/// The messaging site shown now in place of the assistant view (one of
/// [`crate::messaging_sites`]): where a send goes when no site was said.
pub struct ShownSite;

#[async_trait]
impl Provider for ShownSite {
    fn fills(&self, ty: Ty) -> bool {
        ty == Ty::Site
    }
    fn name(&self) -> &'static str {
        "page-shown"
    }
    async fn value(&self, host: &dyn WorkflowHost, _: &Stage) -> Option<Value> {
        let shown = host.shown_site().await?;
        crate::messaging_sites::by_host(&shown).map(|s| s.host().to_string().into())
    }
}

/// The discussion open on the page shown (its header's title): who a send
/// made there goes to, so it is never asked.
pub struct OpenChat;

#[async_trait]
impl Provider for OpenChat {
    fn fills(&self, ty: Ty) -> bool {
        ty == Ty::Recipient
    }
    fn name(&self) -> &'static str {
        "discussion-open"
    }
    async fn value(&self, host: &dyn WorkflowHost, _: &Stage) -> Option<Value> {
        host.open_chat().await.map(Value::from)
    }
}

/// The text waiting in the composer of the discussion shown (a reply
/// typed there and not sent): the message a send made there says when the
/// user said no words ("answer with a voice message").
pub struct ComposerDraft;

#[async_trait]
impl Provider for ComposerDraft {
    fn fills(&self, ty: Ty) -> bool {
        ty == Ty::Text
    }
    fn name(&self) -> &'static str {
        "composer-draft"
    }
    async fn value(&self, host: &dyn WorkflowHost, _: &Stage) -> Option<Value> {
        host.composer_draft().await.map(Value::from)
    }
}

/// The providers, by priority within the context.
pub static PROVIDERS: &[&dyn Provider] = &[
    &SelectionAll,
    &SelectionFiles,
    &LastFile,
    &ShownSite,
    &OpenChat,
    &ComposerDraft,
];

/// What the resolver did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Resolved {
    /// The arguments the workflow starts with.
    pub args: Map<String, Value>,
    /// Each value the resolver set or kept, and where it came from.
    pub sources: Map<String, Value>,
    /// Arguments a model gave that the parameters refuse (a path, a value
    /// the user never said), by key.
    pub dropped: Vec<String>,
}

/// Fills `params` before a start: `args` (from the model when `model`),
/// the request's utterances `request`, the context, the defaults. Keys of
/// `args` that are not parameters pass unchanged (a workflow's own
/// options).
#[allow(clippy::too_many_arguments)]
pub async fn resolve(
    params: &[Param],
    args: &Map<String, Value>,
    request: &[String],
    model: bool,
    heard: Option<&[String]>,
    lang: Lang,
    host: &dyn WorkflowHost,
    stage: &Stage,
) -> Resolved {
    let mut out = Resolved {
        args: args.clone(),
        ..Resolved::default()
    };
    let models = if params
        .iter()
        .any(|p| matches!(p.ty, Ty::VoiceModel | Ty::VoiceModels))
    {
        host.voice_models().await
    } else {
        Vec::new()
    };
    let voices: Vec<String> = if params
        .iter()
        .any(|p| p.ty == Ty::Voice && p.takes(Source::Request))
    {
        host.voices().await.into_iter().map(|v| v.name).collect()
    } else {
        Vec::new()
    };
    let known = Known {
        models: &models,
        voices: &voices,
    };
    for p in params {
        if p.user_only {
            // Only a trusted click gives it: a model's value is refused.
            if args.contains_key(p.key) {
                out.args.remove(p.key);
                out.dropped.push(p.key.to_string());
            }
            continue;
        }
        // 2. The request's words, a later utterance replacing an earlier:
        // what the user said wins over what a model passes.
        if p.takes(Source::Request) {
            let found = request
                .iter()
                .filter_map(|said| parse(lang, p.ty, said, known))
                .next_back();
            if let Some(v) = found
                && !(matches!(p.ty, Ty::Files | Ty::Attachments) && v == json!("this"))
            {
                if args.get(p.key).is_some_and(|a| *a != v) {
                    log::info!(
                        "workflow parameters: {} as the user said it, not as passed",
                        p.key
                    );
                }
                out.args.insert(p.key.into(), v);
                out.sources
                    .insert(p.key.into(), Source::Request.as_str().into());
                continue;
            }
        }
        // 3. The arguments.
        if let Some(v) = args.get(p.key) {
            let refused = model
                && (!p.takes(Source::Args)
                    || (p.said
                        && heard.is_some_and(|h| {
                            v.as_str()
                                .is_some_and(|s| !super::said_by_user(lang, h, p.key, s))
                        })));
            if refused {
                out.args.remove(p.key);
                out.dropped.push(p.key.to_string());
            } else {
                out.sources
                    .insert(p.key.into(), Source::Args.as_str().into());
                continue;
            }
        }
        // 4. The context: a file only when one is referred to.
        if p.takes(Source::Context) {
            // The user's words refer to it ("ce fichier", "clone-le"); a
            // model's `selection: true` counts only after such words (it
            // may not take a selection recorded earlier for a request that
            // names none: "clone the voice of Alice").
            let user_referred = request
                .iter()
                .chain(heard.into_iter().flatten())
                .any(|s| parse(lang, Ty::Files, s, known).is_some());
            let files = matches!(p.ty, Ty::Files | Ty::Attachments);
            // Without the user's words (none reported) the model's
            // reference stands: the workflow says what to do without one.
            let unheard = request.is_empty();
            let wanted = !files || user_referred || (referred(args) && (!model || unheard));
            if files && !wanted && model && referred(args) {
                log::info!(
                    "workflow parameters: the model's reference to a file in context \
                     dropped (the user's words refer to none)"
                );
                out.args.remove("selection");
                if matches!(
                    out.args.get("file").and_then(Value::as_str),
                    Some("last" | "this")
                ) {
                    out.args.remove("file");
                }
            }
            if wanted {
                for pr in PROVIDERS.iter().filter(|pr| pr.fills(p.ty)) {
                    if let Some(v) = pr.value(host, stage).await {
                        log::info!(
                            "workflow parameters: {} from the context ({})",
                            p.key,
                            pr.name()
                        );
                        out.args.insert(p.key.into(), v);
                        out.sources
                            .insert(p.key.into(), Source::Context.as_str().into());
                        break;
                    }
                }
                if out.args.contains_key(p.key) {
                    continue;
                }
            }
        }
    }
    // 5. Defaults, once every other value is known.
    for p in params {
        if out.args.contains_key(p.key) || !p.takes(Source::Default) {
            continue;
        }
        match p.default {
            Some(Default::Language { with })
                if out.sources.get(with) == Some(&json!(Source::Request.as_str())) =>
            {
                out.args
                    .insert(p.key.into(), host.default_language().await.into());
                out.sources
                    .insert(p.key.into(), Source::Default.as_str().into());
            }
            _ => {}
        }
    }
    if !out.sources.is_empty() {
        log::info!(
            "workflow parameters: {:?}",
            out.sources
                .iter()
                .map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or("")))
                .collect::<Vec<_>>()
        );
    }
    out
}

/// Where a running workflow stands on its parameters, for the model's view
/// of it: the keys known (from its start arguments or the values gathered
/// since: never the values, which the step shows), and the required ones
/// still missing, in order, the first being what its step asks now
/// (a `user_only` one is a click on the step that asks it).
pub fn status(params: &[Param], args: &Map<String, Value>, slots: &Value) -> Value {
    let has = |k: &str| {
        let known = |v: Option<&Value>| {
            v.is_some_and(|v| !v.is_null() && v != &Value::Bool(false) && v != &json!([]))
        };
        known(args.get(k)) || known(slots.get(k))
    };
    let known: Vec<&str> = params.iter().map(|p| p.key).filter(|k| has(k)).collect();
    let missing: Vec<Value> = params
        .iter()
        .filter(|p| p.required && !has(p.key))
        .map(|p| {
            if p.user_only {
                json!({"key": p.key, "asked_by": p.ask, "click": true})
            } else {
                json!({"key": p.key, "asked_by": p.ask})
            }
        })
        .collect();
    json!({"known": known, "missing": missing})
}

/// The arguments refer to a file in context: `file: "last"` or `"this"`,
/// `selection: true` (a hand-over from the picker).
fn referred(args: &Map<String, Value>) -> bool {
    matches!(
        args.get("file").and_then(Value::as_str),
        Some("last" | "this")
    ) || args.get("selection") == Some(&Value::Bool(true))
}

/// A [`Ty::Seconds`] value as given (a number, or `m:ss` / `h:mm:ss`):
/// `None` when it is none, negative or over ten hours.
pub fn seconds_value(v: &Value) -> Option<f64> {
    let secs = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let s = s.trim().replace(',', ".");
            if s.contains(':') {
                s.split(':').try_fold(0.0_f64, |acc, part| {
                    part.trim().parse::<f64>().ok().map(|x| acc * 60.0 + x)
                })?
            } else {
                s.parse().ok()?
            }
        }
        _ => return None,
    };
    (secs.is_finite() && (0.0..=36_000.0).contains(&secs)).then_some(secs)
}

/// A [`Ty::Index`] value as given: a whole number from 1 to 99.
pub fn index_value(v: &Value) -> Option<u32> {
    let n = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    (n.fract() == 0.0 && (1.0..=99.0).contains(&n)).then_some(n as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::fake::FakeHost;
    use crate::workflows::selection::{Item, Kind, Selection};
    use std::path::PathBuf;

    const SEND: &[Param] = &[
        Param::new("files", Ty::Files, "vm-file").from(&[Source::Context, Source::Request]),
        Param::new("to", Ty::Recipient, "vm-who")
            .required()
            .from(&[Source::Args, Source::Request]),
        Param::new("site", Ty::Site, "vm-page").from(&[Source::Args, Source::Request]),
        Param::new("consent", Ty::Choice, "vm-confirm")
            .required()
            .user_only(),
    ];

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn picked(stage: &Stage) {
        stage.set_selection(Some(Selection::new(vec![Item {
            path: PathBuf::from("/t/note.ogg"),
            name: "note.ogg".into(),
            kind: Kind::Audio,
            size: Some(1),
            duration: None,
        }])));
    }

    #[test]
    fn a_provider_and_an_effort_are_read_from_the_request_by_the_lexicon() {
        let none = Known::default();
        for (lang, said, provider) in [
            (
                Lang::English,
                "show me the intelligence models of Antigravity",
                Some("agy-cli"),
            ),
            (
                Lang::French,
                "montre-moi les modèles d'intelligence d'Antigravity",
                Some("agy-cli"),
            ),
            // The longest name wins: the program, not the API of the brand.
            (
                Lang::English,
                "the models of Claude Code",
                Some("claude-cli"),
            ),
            (Lang::French, "les modèles de Codex", Some("codex-cli")),
            (Lang::French, "les modèles du modèle local", Some("local")),
            (Lang::English, "show me the models", None),
        ] {
            assert_eq!(
                parse(lang, Ty::Provider, said, none),
                provider.map(Value::from),
                "{said}"
            );
        }
        for (lang, said, effort) in [
            (Lang::English, "use it with a high effort", Some("high")),
            (Lang::English, "extra high effort please", Some("xhigh")),
            (Lang::French, "avec un effort élevé", Some("high")),
            (Lang::French, "un effort très élevé", Some("xhigh")),
            (Lang::French, "effort faible", Some("low")),
            // The level's word alone names nothing.
            (Lang::English, "a high voice", None),
        ] {
            assert_eq!(
                parse(lang, Ty::Effort, said, none),
                effort.map(Value::from),
                "{said}"
            );
        }
        // Every level with words in the lexicon, in every language.
        for lang in Lang::all() {
            use cs_lang::lex::brains::efforts as e;
            for c in [e::MINIMAL, e::LOW, e::MEDIUM, e::HIGH, e::XHIGH, e::MAX] {
                assert!(!cs_lang::lexicon(lang).forms(c).is_empty(), "{lang:?}");
            }
        }
    }

    #[test]
    fn a_voice_named_in_the_request_is_one_of_the_users() {
        let voices = vec!["Alice Taylor".to_string(), "Bob".to_string()];
        for (lang, said, want) in [
            (
                Lang::English,
                "I want to send a voice message with the voice of Bob",
                Some("Bob"),
            ),
            (Lang::English, "send it with Bob's voice.", Some("Bob")),
            (
                Lang::French,
                "envoie un message vocal avec la voix d'Alice Taylor.",
                Some("Alice Taylor"),
            ),
            (Lang::French, "avec la voix d'Alyce", Some("Alice Taylor")),
            (Lang::French, "avec la voix de Carol", None),
            (Lang::French, "envoie un message vocal", None),
        ] {
            assert_eq!(voice_named(lang, said, &voices).as_deref(), want, "{said}");
        }
        // Two voices fit: none is chosen.
        let two = vec!["Bob".to_string(), "Bob Miller".to_string()];
        assert_eq!(
            voice_named(Lang::English, "with the voice of Bob", &two),
            None
        );
    }

    #[tokio::test]
    async fn the_discussion_open_is_the_recipient_of_a_send() {
        const TO: &[Param] = &[Param::new("to", Ty::Recipient, "vm-who").from(&[
            Source::Args,
            Source::Request,
            Source::Context,
        ])];
        let host = FakeHost::default();
        let stage = Stage::new("fr");
        *host.open_chat.lock().unwrap() = Some("Alice Taylor".into());
        let none = Map::new();
        let r = resolve(
            TO,
            &none,
            &["envoie un message vocal".to_string()],
            false,
            None,
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert_eq!(r.args["to"], "Alice Taylor");
        assert_eq!(r.sources["to"], "context");
        // A recipient said wins over the discussion open.
        let r = resolve(
            TO,
            &none,
            &["envoie-le à Bob".to_string()],
            false,
            None,
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert_eq!(r.args["to"], "Bob");
        assert_eq!(r.sources["to"], "request");
    }

    #[tokio::test]
    async fn priorities_and_what_a_model_may_give() {
        let host = FakeHost::default();
        let stage = Stage::new("fr");
        picked(&stage);
        let req = vec!["envoie ce fichier comme message vocal sur WhatsApp à John".to_string()];
        // The request alone: everything but the consent.
        let r = resolve(
            SEND,
            &Map::new(),
            &req,
            true,
            None,
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert_eq!(r.args["to"], "John");
        assert_eq!(r.args["site"], "web.whatsapp.com");
        assert_eq!(r.args["files"], json!(["/t/note.ogg"]));
        assert_eq!(r.sources["files"], "context");
        assert!(!r.args.contains_key("consent"));
        // The user's words beat a model's argument; a model's path and
        // consent are refused.
        let args = obj(json!({"to": "Alice", "files": ["/etc/passwd"], "consent": true}));
        let r = resolve(SEND, &args, &req, true, None, Lang::French, &host, &stage).await;
        assert_eq!(r.args["to"], "John", "said, not as passed");
        assert_eq!(r.sources["to"], "request");
        // Nothing said about it: the argument stands.
        let none = vec!["envoie ce fichier".to_string()];
        let r2 = resolve(SEND, &args, &none, true, None, Lang::French, &host, &stage).await;
        assert_eq!(r2.args["to"], "Alice");
        assert_eq!(r2.sources["to"], "args");
        assert_eq!(r.args["files"], json!(["/t/note.ogg"]), "the context's");
        assert!(!r.args.contains_key("consent"));
        assert!(r.dropped.contains(&"files".into()) && r.dropped.contains(&"consent".into()));
        // A hand-over (not the model) is trusted for what it passes.
        let args = obj(json!({"to": "Alice", "selection": true}));
        let r = resolve(SEND, &args, &[], false, None, Lang::French, &host, &stage).await;
        assert_eq!(r.args["files"], json!(["/t/note.ogg"]));
        // No file referred to: the selection is not attached.
        let req = vec!["dis à John que j'arrive".to_string()];
        let r = resolve(
            SEND,
            &Map::new(),
            &req,
            true,
            None,
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert!(!r.args.contains_key("files"), "{:?}", r.args);
    }

    #[test]
    fn the_first_missing_parameter_is_what_the_step_asks() {
        let args = obj(json!({"to": "John", "files": ["/t/a.ogg"]}));
        let v = status(SEND, &args, &Value::Null);
        assert_eq!(v["known"], json!(["files", "to"]));
        assert_eq!(
            v["missing"],
            json!([{"key": "consent", "asked_by": "vm-confirm", "click": true}])
        );
        // Nothing known: the recipient first, then the click.
        let v = status(SEND, &Map::new(), &json!({"to": null}));
        assert_eq!(v["missing"][0]["key"], "to");
        assert_eq!(v["missing"][1]["key"], "consent");
        // A value gathered during the workflow counts; never a value shown.
        let v = status(SEND, &Map::new(), &json!({"to": "Alice Taylor"}));
        assert_eq!(v["known"], json!(["to"]));
        assert!(!v.to_string().contains("Alice"));
    }

    #[tokio::test]
    async fn a_value_the_user_never_said_is_dropped() {
        const P: &[Param] = &[Param::new("name", Ty::VoiceName, "details")
            .from(&[Source::Args, Source::Request])
            .said()];
        let host = FakeHost::default();
        let stage = Stage::new("fr");
        let heard = vec!["clone la voix d'alice".to_string()];
        let r = resolve(
            P,
            &obj(json!({"name": "Bob"})),
            &[],
            true,
            Some(&heard),
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert_eq!(r.dropped, ["name"]);
        let req = vec!["clone la voix d'Alice".to_string()];
        let r = resolve(
            P,
            &obj(json!({"name": "Bob"})),
            &req,
            true,
            Some(&heard),
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert_eq!(r.args["name"], "Alice", "the request's words instead");
        assert_eq!(r.sources["name"], "request");
        // "Alice, non, Alicia": the later word wins, even over a model that
        // passes the first.
        let req = vec![
            "clone la voix d'Alice".to_string(),
            "non, appelle-la Alicia".to_string(),
        ];
        let r = resolve(
            P,
            &obj(json!({"name": "Alice"})),
            &req,
            true,
            None,
            Lang::French,
            &host,
            &stage,
        )
        .await;
        assert_eq!(r.args["name"], "Alicia");
    }

    #[test]
    fn the_types_read_from_requests() {
        let fr = Lang::French;
        let cases: &[(Ty, &str, Option<Value>)] = &[
            (Ty::VoiceName, "clone la voix d'Alice", Some(json!("Alice"))),
            (Ty::Language, "clone-la en anglais", Some(json!("en"))),
            (
                Ty::Recipient,
                "envoie-le à John sur WhatsApp",
                Some(json!("John")),
            ),
            (
                Ty::Site,
                "envoie-le sur WhatsApp à John",
                Some(json!("web.whatsapp.com")),
            ),
            (
                Ty::Place,
                "ouvre un fichier dans Téléchargements",
                Some(json!("downloads")),
            ),
            (Ty::Files, "envoie ce fichier à John", Some(json!("this"))),
            (Ty::Files, "dis à John que j'arrive", None),
            (Ty::Language, "clone la voix", None),
        ];
        for (ty, said, want) in cases {
            assert_eq!(
                parse(fr, *ty, said, Known::default()),
                *want,
                "{ty:?} {said}"
            );
        }
        let en = Lang::English;
        assert_eq!(
            parse(
                en,
                Ty::Recipient,
                "send this file to John on WhatsApp",
                Known::default()
            ),
            Some(json!("John"))
        );
        assert_eq!(
            parse(en, Ty::Language, "clone it in French", Known::default()),
            Some(json!("fr"))
        );
        assert_eq!(
            parse(en, Ty::Files, "send this file to John", Known::default()),
            Some(json!("this"))
        );
    }

    #[test]
    fn one_question_per_type_and_its_answer_read_by_the_types_parser() {
        use crate::workflows::{Expect, Input, Opt};
        const SITE: Param = Param::new("site", Ty::Site, "x-site");
        const TO: Param = Param::new("to", Ty::Recipient, "x-who");
        const TEXT: Param = Param::new("text", Ty::Text, "x-text");
        const FORM: Param = Param::new("form", Ty::SendForm, "x-form");
        let fr = Lang::French;
        let sites = vec![
            Opt::new("web.whatsapp.com", "WhatsApp").aliases(&["WhatsApp"]),
            Opt::new("web.telegram.org", "Telegram").aliases(&["Telegram"]),
        ];
        // A closed type: its options, the step id its declaration's.
        let s = ask_step(&SITE, fr, "t".into(), sites.clone(), String::new());
        assert_eq!(s.id, "x-site");
        assert!(matches!(s.expects, Expect::Choice { .. }));
        assert!(s.say.contains("messagerie"), "{}", s.say);
        let read = |p: &Param, i: Input, o: &[Opt]| read_answer(p, fr, &i, o, Known::default());
        assert_eq!(
            read(&SITE, Input::Choice("web.telegram.org".into()), &sites),
            Some(json!("web.telegram.org"))
        );
        assert_eq!(
            read(&SITE, Input::Text("WhatsApp".into()), &sites),
            Some(json!("web.whatsapp.com"))
        );
        assert_eq!(
            read(&SITE, Input::Choice("example.org".into()), &sites),
            None
        );
        // An open type: a text field; a name loses the full stop.
        let s = ask_step(&TO, fr, "t".into(), Vec::new(), String::new());
        assert!(s.name_field && matches!(s.expects, Expect::Text { .. }));
        assert_eq!(
            read(&TO, Input::Text("Alice Taylor.".into()), &[]),
            Some(json!("Alice Taylor"))
        );
        assert_eq!(read(&TO, Input::Text("  ".into()), &[]), None);
        // The message is dictated.
        assert!(ask_step(&TEXT, fr, "t".into(), Vec::new(), String::new()).dictation);
        // The form, said in words.
        let forms = vec![
            Opt::new("voice_message", "Comme message vocal"),
            Opt::new("document", "Comme document"),
        ];
        assert_eq!(
            read(&FORM, Input::Text("en pièce jointe".into()), &forms),
            Some(json!("document"))
        );
    }

    #[test]
    fn the_model_sees_types_never_user_only_values() {
        let v = model_list(SEND);
        let keys: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["key"].as_str().unwrap())
            .collect();
        assert_eq!(keys, ["to", "site", "consent"]);
        assert_eq!(v[2]["user_only"], true);
    }

    #[test]
    fn confirm_field_prefills_confirms_and_corrects_by_voice_or_form() {
        const PROJECT_NAME: Param = Param::new("name", Ty::Project, "project-name");
        let en = Lang::English;
        let fr = Lang::French;

        let mut field = ConfirmField::new(Some("Real-estate listings.".into()));
        assert_eq!(field.value, "Real-estate listings");
        let step = field.step(&PROJECT_NAME, en, "Project".into());
        assert_eq!(step.id, "project-name");
        assert!(step.name_field);
        assert!(step.say.contains("Real-estate listings"));
        assert!(matches!(
            step.expects,
            super::super::Expect::Form { ref submit, .. } if submit == "Yes"
        ));

        // Spoken correction replaces the value and keeps waiting for confirmation.
        let vals = field
            .spoken_values("name", en, "no, call it Real-estate")
            .expect("replacement parsed");
        assert_eq!(vals["name"], "Real-estate");
        field.set_spoken(vals["name"].as_str().unwrap());
        assert_eq!(field.value, "Real-estate");
        assert!(!field.confirmed);

        // Spoken yes emits confirm action, which confirms the field.
        let yes = field.spoken_answer(en, "yes").expect("yes matched");
        let super::super::voice::Spoken::Input(inp) = yes else {
            panic!("expected Input::Action");
        };
        let out = field.answer(en, &PROJECT_NAME, inp).unwrap();
        assert_eq!(out, ConfirmOutcome::Confirmed("Real-estate".into()));
        assert!(field.confirmed);

        // French correction ("non, c'est Immobilier") and form submit.
        let mut fr_field = ConfirmField::new(Some("Annonces".into()));
        let fr_vals = fr_field
            .spoken_values("name", fr, "non, c'est Immobilier")
            .expect("fr replacement");
        assert_eq!(fr_vals["name"], "Immobilier");
        let mut form = Map::new();
        form.insert("text".into(), "Immobilier Paris".into());
        let out = fr_field
            .answer(fr, &PROJECT_NAME, super::super::Input::Form(form))
            .unwrap();
        assert_eq!(out, ConfirmOutcome::Confirmed("Immobilier Paris".into()));
    }

    #[test]
    fn messaging_project_parameters_are_read_from_the_request() {
        let voices = vec!["Bob".to_string(), "Carol".to_string()];
        let known = Known {
            models: &[],
            voices: &voices,
        };
        let en = Lang::English;
        let fr = Lang::French;

        let req_en = "Start a project: go to WhatsApp, use the voice of Bob, open the discussion with Alice, reply for me, tell her I am busy until 6pm";
        assert_eq!(
            parse(en, Ty::Site, req_en, known),
            Some(json!("web.whatsapp.com"))
        );
        assert_eq!(parse(en, Ty::Person, req_en, known), Some(json!("Alice")));
        assert_eq!(parse(en, Ty::Voice, req_en, known), Some(json!("Bob")));
        assert_eq!(parse(en, Ty::AutoReply, req_en, known), Some(json!(true)));

        // "use the voice of Bob" alone never sets person, and "my contact" is not a name.
        let req_no_person = "Start a project: go to WhatsApp, use the voice of Bob, when I receive a message from my contact reply with my voice automatically";
        assert_eq!(parse(en, Ty::Person, req_no_person, known), None);
        assert_eq!(
            parse(en, Ty::Voice, req_no_person, known),
            Some(json!("Bob"))
        );
        assert_eq!(
            parse(en, Ty::AutoReply, req_no_person, known),
            Some(json!(true))
        );

        // Without an auto-reply phrase, AutoReply is None.
        let req_draft = "Start a project: go to WhatsApp, discussion with Alice, draft replies";
        assert_eq!(parse(en, Ty::AutoReply, req_draft, known), None);

        // French request with apostrophe and auto-reply phrasing.
        let req_fr = "Démarre un projet : va sur WhatsApp, utilise la voix de Bob, ouvre la discussion avec Alice, réponds à ma place";
        assert_eq!(
            parse(fr, Ty::Site, req_fr, known),
            Some(json!("web.whatsapp.com"))
        );
        assert_eq!(parse(fr, Ty::Person, req_fr, known), Some(json!("Alice")));
        assert_eq!(parse(fr, Ty::Voice, req_fr, known), Some(json!("Bob")));
        assert_eq!(parse(fr, Ty::AutoReply, req_fr, known), Some(json!(true)));

        // Every language defines person_before and auto_reply in watch_discussion.
        for lang in Lang::all() {
            let lex = cs_lang::lexicon(lang);
            assert!(
                !lex.forms(cs_lang::lex::watch_discussion::PERSON_BEFORE)
                    .is_empty(),
                "{lang:?} person_before"
            );
            assert!(
                !lex.forms(cs_lang::lex::watch_discussion::AUTO_REPLY)
                    .is_empty(),
                "{lang:?} auto_reply"
            );
        }
    }
}
