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

//! The interpreter's answer, read and checked against the context: the
//! decision is data, never trusted (`docs/interpreter.md`, "Validation").
//!
//! - One JSON object, or nothing: two objects, no object, a field that is
//!   not part of the shape, an unknown kind are rejected. Prose or a code
//!   fence around one object is tolerated ([`Validated::wrapped`]).
//! - An unknown capability, command, action, parameter key or question:
//!   rejected (the host then runs today's path).
//! - `user_only` keys and files are stripped; a press on a `user_only` step
//!   is rejected.
//! - Values are typed by the parameter's type; entities are matched to the
//!   context and written back as their canonical id or name; a person's or
//!   a new voice's name must be loosely in the user's words (the
//!   said-by-user guard); an entity must be named by some word near one of
//!   its distinctive words.

use cs_server::page_sense::sound_key;
use cs_server::workflows::browser::edit_distance;
use cs_server::workflows::params::Ty;
use cs_server::workflows::said_loosely;
use serde_json::{Map, Value};

use super::{Context, ParamDecl};

/// Below it the decision is not acted on (the host runs today's path).
pub const MIN_CONFIDENCE: f64 = 0.5;

/// The questions an `unclear` decision may name. `which_kind` comes with
/// its candidates (the capabilities the request may mean): the host asks
/// the user to choose among them on a step of its own.
pub const QUESTIONS: [&str; 4] = ["which_one", "what_to_do", "repeat", "which_kind"];

/// Candidates an `unclear` decision may offer.
pub const MAX_CANDIDATES: usize = 4;

/// One capability an unclear request may mean, checked like a start.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub workflow: String,
    pub args: Map<String, Value>,
}

/// The languages a value may be (`assistant.language`'s codes).
pub const LANGUAGES: [&str; 12] = [
    "fr", "en", "de", "es", "it", "pt", "nl", "zh", "ja", "ko", "ar", "he",
];

/// The places a folder may be (`open_files`' `folder`).
pub const PLACES: [&str; 5] = cs_server::workflows::open_files::PLACES;

/// A checked decision, ready for the host's executor.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Start {
        workflow: String,
        args: Map<String, Value>,
    },
    Press {
        action: String,
    },
    Answer {
        values: Map<String, Value>,
    },
    Command {
        name: String,
        args: Map<String, Value>,
    },
    Chat,
    Unclear {
        question: String,
        /// `which_kind`: the capabilities to choose among (two or more,
        /// each checked like a start); empty otherwise.
        candidates: Vec<Candidate>,
    },
}

impl Decision {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Start { .. } => "start",
            Self::Press { .. } => "press",
            Self::Answer { .. } => "answer",
            Self::Command { .. } => "command",
            Self::Chat => "chat",
            Self::Unclear { .. } => "unclear",
        }
    }
    /// The workflow, action or command it names, for the log.
    pub fn target(&self) -> &str {
        match self {
            Self::Start { workflow, .. } => workflow,
            Self::Press { action } => action,
            Self::Command { name, .. } => name,
            Self::Unclear { question, .. } => question,
            _ => "",
        }
    }
    /// The host acts on it (`chat` and `unclear` go on to today's path,
    /// except an unclear request with candidates, which the host asks).
    pub fn acts(&self) -> bool {
        match self {
            Self::Chat => false,
            Self::Unclear { candidates, .. } => candidates.len() >= 2,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Validated {
    pub decision: Decision,
    pub confidence: f64,
    /// The keys dropped on the way (stripped or not said), for the log.
    pub dropped: Vec<String>,
    /// Text or a fence was around the object.
    pub wrapped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Rejected {
    NoJson,
    TwoObjects,
    /// A field that is not part of the shape, or a value of the wrong type.
    Shape(String),
    UnknownKind(String),
    UnknownWorkflow(String),
    UnknownParam(String),
    UnknownAction(String),
    UnknownCommand(String),
    UnknownQuestion(String),
    /// A command whose subject the utterance does not name (its key).
    NotSaid(String),
    /// `press` or `answer` with no step shown.
    NoStep,
    /// A press on a step only a click answers.
    UserOnlyStep,
    /// The action acts on an item the utterance does not name.
    ItemNotNamed(String),
    /// `answer` with no value left once checked.
    NothingLeft,
    /// A name still holding the language given with it (its key).
    NameHoldsLanguage(String),
    LowConfidence,
}

impl Rejected {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoJson => "no-json",
            Self::TwoObjects => "two-objects",
            Self::Shape(_) => "shape",
            Self::UnknownKind(_) => "unknown-kind",
            Self::UnknownWorkflow(_) => "unknown-workflow",
            Self::UnknownParam(_) => "unknown-param",
            Self::UnknownAction(_) => "unknown-action",
            Self::UnknownCommand(_) => "unknown-command",
            Self::UnknownQuestion(_) => "unknown-question",
            Self::NotSaid(_) => "not-said",
            Self::NoStep => "no-step",
            Self::UserOnlyStep => "user-only-step",
            Self::ItemNotNamed(_) => "item-not-named",
            Self::NothingLeft => "nothing-left",
            Self::NameHoldsLanguage(_) => "name-holds-language",
            Self::LowConfidence => "low-confidence",
        }
    }
    /// The answer was not even one well-formed decision (the harness's
    /// invalid-JSON rate).
    pub fn malformed(&self) -> bool {
        matches!(
            self,
            Self::NoJson | Self::TwoObjects | Self::Shape(_) | Self::UnknownKind(_)
        )
    }
}

/// The one JSON object of a model's text, and whether text was around it.
pub fn parse_raw(raw: &str) -> Result<(Map<String, Value>, bool), Rejected> {
    let start = raw.find('{').ok_or(Rejected::NoJson)?;
    let mut it = serde_json::Deserializer::from_str(&raw[start..]).into_iter::<Value>();
    let first = match it.next() {
        Some(Ok(Value::Object(m))) => m,
        _ => return Err(Rejected::NoJson),
    };
    let used = start + it.byte_offset();
    let rest = &raw[used..];
    if rest.contains('{') {
        return Err(Rejected::TwoObjects);
    }
    let wrapped = !raw[..start].trim().is_empty() || !rest.trim().is_empty();
    Ok((first, wrapped))
}

/// Reads the model's text as one decision and checks it against `ctx` and
/// what the user said.
pub fn validate(raw: &str, ctx: &Context, utterance: &str) -> Result<Validated, Rejected> {
    let (obj, wrapped) = parse_raw(raw)?;
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| Rejected::Shape("kind".into()))?
        .to_string();
    let allowed: &[&str] = match kind.as_str() {
        "start" => &["kind", "workflow", "args", "confidence"],
        "press" => &["kind", "action", "confidence"],
        "answer" => &["kind", "values", "confidence"],
        "command" => &["kind", "name", "args", "confidence"],
        "chat" => &["kind", "confidence"],
        "unclear" => &["kind", "question", "candidates", "confidence"],
        other => return Err(Rejected::UnknownKind(other.into())),
    };
    if let Some(k) = obj.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(Rejected::Shape(k.clone()));
    }
    let confidence = match obj.get("confidence") {
        None => 1.0,
        Some(v) => v
            .as_f64()
            .filter(|c| (0.0..=1.0).contains(c))
            .ok_or_else(|| Rejected::Shape("confidence".into()))?,
    };
    let said = Said::new(ctx, utterance);
    let mut dropped = Vec::new();
    let string = |k: &str| -> Result<String, Rejected> {
        obj.get(k)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| Rejected::Shape(k.into()))
    };
    let object = |k: &str| -> Result<Map<String, Value>, Rejected> {
        match obj.get(k) {
            None => Ok(Map::new()),
            Some(Value::Object(m)) => Ok(m.clone()),
            Some(_) => Err(Rejected::Shape(k.into())),
        }
    };
    let decision = match kind.as_str() {
        "start" => {
            let workflow = string("workflow")?;
            let cap = ctx
                .capability(&workflow)
                .ok_or_else(|| Rejected::UnknownWorkflow(workflow.clone()))?;
            let args = values(
                &object("args")?,
                &cap.params,
                ctx,
                &said,
                &mut dropped,
                true,
            )?;
            no_language_in_names(&args, &cap.params)?;
            Decision::Start { workflow, args }
        }
        "press" => {
            let action = string("action")?;
            let step = ctx.step.as_ref().ok_or(Rejected::NoStep)?;
            if step.user_only {
                return Err(Rejected::UserOnlyStep);
            }
            if step.options.iter().any(|o| o.id == action) {
                Decision::Press { action }
            } else {
                let a = step
                    .actions
                    .iter()
                    .find(|a| a.id == action)
                    .ok_or_else(|| Rejected::UnknownAction(action.clone()))?;
                // A row's action: the utterance must name that row.
                if let Some(item) = &a.item
                    && !said.names(item, step.actions.iter().filter_map(|a| a.item.as_deref()))
                {
                    return Err(Rejected::ItemNotNamed(action));
                }
                Decision::Press { action }
            }
        }
        "answer" => {
            let step = ctx.step.as_ref().ok_or(Rejected::NoStep)?;
            let cap = ctx
                .capability(&step.workflow)
                .ok_or_else(|| Rejected::UnknownWorkflow(step.workflow.clone()))?;
            // The step's own declaration of a value first (its options:
            // the languages its form lists), else the capability's.
            let params: Vec<ParamDecl> = cap
                .params
                .iter()
                .map(|p| {
                    step.takes
                        .iter()
                        .find(|t| t.key == p.key)
                        .map(|t| ParamDecl {
                            required: p.required,
                            user_only: p.user_only,
                            ..t.clone()
                        })
                        .unwrap_or_else(|| p.clone())
                })
                .chain(
                    // Values only this step takes (an edit of the voice
                    // shown), declared by the step and not the capability.
                    step.takes
                        .iter()
                        .filter(|t| !cap.params.iter().any(|p| p.key == t.key))
                        .cloned(),
                )
                .collect();
            let values = values(&object("values")?, &params, ctx, &said, &mut dropped, false)?;
            no_language_in_names(&values, &params)?;
            if values.is_empty() {
                return Err(Rejected::NothingLeft);
            }
            Decision::Answer { values }
        }
        "command" => {
            let name = string("name")?;
            let decl = ctx
                .command(&name)
                .ok_or_else(|| Rejected::UnknownCommand(name.clone()))?;
            let args = values(&object("args")?, &decl.args, ctx, &said, &mut dropped, true)?;
            if let Some(p) = decl
                .args
                .iter()
                .find(|p| p.required && !args.contains_key(&p.key))
            {
                return Err(Rejected::Shape(p.key.clone()));
            }
            if !super::commands::said(&name, utterance, &ctx.language) {
                return Err(Rejected::NotSaid(name));
            }
            Decision::Command { name, args }
        }
        "chat" => Decision::Chat,
        _ => {
            let question = obj
                .get("question")
                .and_then(Value::as_str)
                .unwrap_or("what_to_do")
                .to_string();
            if !QUESTIONS.contains(&question.as_str()) {
                return Err(Rejected::UnknownQuestion(question));
            }
            let mut candidates = Vec::new();
            match obj.get("candidates") {
                None => {}
                Some(Value::Array(list)) => {
                    for c in list.iter().take(MAX_CANDIDATES) {
                        // Each like a start: an unknown capability or key,
                        // or a value not said, drops that candidate only.
                        let Some(workflow) = c.get("workflow").and_then(Value::as_str) else {
                            dropped.push("candidate".into());
                            continue;
                        };
                        let Some(cap) = ctx.capability(workflow) else {
                            dropped.push(format!("candidate:{workflow}"));
                            continue;
                        };
                        let given = match c.get("args") {
                            None => Map::new(),
                            Some(Value::Object(m)) => m.clone(),
                            Some(_) => {
                                dropped.push(format!("candidate:{workflow}"));
                                continue;
                            }
                        };
                        let Ok(args) = values(&given, &cap.params, ctx, &said, &mut dropped, true)
                        else {
                            dropped.push(format!("candidate:{workflow}"));
                            continue;
                        };
                        let c = Candidate {
                            workflow: workflow.to_string(),
                            args,
                        };
                        if !candidates.contains(&c) {
                            candidates.push(c);
                        }
                    }
                }
                Some(_) => return Err(Rejected::Shape("candidates".into())),
            }
            // Candidates come with the kind question only; fewer than two
            // is no choice: today's path, as any unclear request.
            if question != "which_kind" || candidates.len() < 2 {
                candidates.clear();
            }
            Decision::Unclear {
                question,
                candidates,
            }
        }
    };
    // Asking which kind is harmless (the user chooses): no confidence bar.
    let asks = matches!(&decision, Decision::Unclear { .. });
    if decision.acts() && !asks && confidence < MIN_CONFIDENCE {
        return Err(Rejected::LowConfidence);
    }
    Ok(Validated {
        decision,
        confidence,
        dropped,
        wrapped,
    })
}

/// A name (a new voice's, a person's) that still holds the language given
/// with it as a value ("Test en français" and `fr`): the model did not
/// split the utterance; also a name holding any language the parameter
/// takes when no language was given. The decision is refused (the key logged), never
/// trimmed silently: today's path reads the utterance (the workflow's own
/// slot reader), or says it did not understand.
fn no_language_in_names(values: &Map<String, Value>, params: &[ParamDecl]) -> Result<(), Rejected> {
    let lang_params: Vec<&ParamDecl> = params
        .iter()
        .filter(|p| p.ty == Ty::Language.as_str())
        .collect();
    if lang_params.is_empty() {
        return Ok(());
    }
    // The language given; none given, any it could have been (the name
    // swallowed it whole: "Test en français" as the name alone).
    let mut langs: Vec<String> = lang_params
        .iter()
        .filter_map(|p| values.get(&p.key)?.as_str().map(str::to_string))
        .collect();
    if langs.is_empty() {
        langs = lang_params
            .iter()
            .flat_map(|p| {
                if p.options.is_empty() {
                    LANGUAGES.iter().map(|l| l.to_string()).collect()
                } else {
                    p.options.clone()
                }
            })
            .collect();
    }
    let names: Vec<String> = params
        .iter()
        .filter(|p| {
            matches!(
                Ty::named(&p.ty),
                Some(Ty::VoiceName | Ty::Person | Ty::Recipient)
            )
        })
        .map(|p| p.key.clone())
        .collect();
    for k in names {
        let holds = values.get(&k).and_then(Value::as_str).is_some_and(|n| {
            langs
                .iter()
                .any(|l| cs_server::workflows::name_holds_language(n, l))
        });
        if holds {
            log::info!("interpreter: the value {k} holds the language given with it: refused");
            return Err(Rejected::NameHoldsLanguage(k));
        }
    }
    Ok(())
}

/// The values given, checked against the declared parameters: unknown key
/// rejected, `user_only` and files stripped, each value typed and matched.
/// `start`: a start or a command, where a site must be named (the site
/// shown is the workflow's own context, not the model's to give).
fn values(
    given: &Map<String, Value>,
    params: &[ParamDecl],
    ctx: &Context,
    said: &Said,
    dropped: &mut Vec<String>,
    start: bool,
) -> Result<Map<String, Value>, Rejected> {
    let mut out = Map::new();
    for (k, v) in given {
        let p = params
            .iter()
            .find(|p| p.key == *k)
            .ok_or_else(|| Rejected::UnknownParam(k.clone()))?;
        if p.user_only {
            dropped.push(k.clone());
            continue;
        }
        match typed(p, v, ctx, said, start) {
            Some(v) => {
                out.insert(k.clone(), v);
            }
            None => dropped.push(k.clone()),
        }
    }
    Ok(out)
}

/// One value of parameter `p`, typed, matched and guarded; `None`: dropped.
fn typed(p: &ParamDecl, v: &Value, ctx: &Context, said: &Said, start: bool) -> Option<Value> {
    if p.ty == "setting-value" {
        return (v.is_null()
            || v.is_boolean()
            || v.is_number()
            || v.is_string()
            || v.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
        .then(|| v.clone());
    }
    if p.ty == "number" {
        return v
            .as_f64()
            .or_else(|| v.as_str()?.trim().trim_end_matches('%').parse().ok())
            .map(Value::from);
    }
    // A command's speech-to-text model (no workflow takes one).
    if p.ty == "stt-model" {
        return entity_model(&ctx.stt_models, v.as_str()?.trim(), said);
    }
    let ty = Ty::named(&p.ty)?;
    // Numbers typed and bounded in code (an edit of a clip).
    if ty == Ty::Seconds {
        return cs_server::workflows::params::seconds_value(v).map(Value::from);
    }
    if ty == Ty::Index {
        return cs_server::workflows::params::index_value(v).map(Value::from);
    }
    // An id of the action history: checked against it when the workflow
    // starts; here only its form.
    if ty == Ty::ActRef {
        let n = v
            .as_u64()
            .or_else(|| v.as_str().and_then(cs_server::action_history::parse_ref))?;
        return Some(Value::from(format!("#{n}")));
    }
    if ty == Ty::Flag {
        return v
            .as_bool()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            .map(Value::from);
    }
    // A list of voice models (or one, or several in one string): each one
    // checked as a single model; any unknown one refuses the whole.
    if ty == Ty::VoiceModels {
        let items: Vec<String> = match v {
            Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect(),
            Value::String(s) => s.split(',').map(|x| x.trim().to_string()).collect(),
            _ => return None,
        };
        // Each one said, compared only with the models not in the list
        // (the others named together are not rivals).
        let listed: Vec<&super::ModelEntity> = items
            .iter()
            .filter(|i| !i.is_empty())
            .map(|i| {
                ctx.voice_models.iter().find(|m| {
                    m.id.eq_ignore_ascii_case(i) || cs_lang::fold(&m.name) == cs_lang::fold(i)
                })
            })
            .collect::<Option<_>>()?;
        let mut ids: Vec<Value> = Vec::new();
        for m in &listed {
            let others = ctx
                .voice_models
                .iter()
                .filter(|o| !listed.iter().any(|l| l.id == o.id))
                .map(|o| o.name.as_str());
            if !said.names(&m.name, others) {
                return None;
            }
            let id = Value::from(m.id.clone());
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        return (!ids.is_empty()).then_some(Value::Array(ids));
    }
    let s = v.as_str()?.trim();
    if s.is_empty() {
        return None;
    }
    match ty {
        // Files never come from a model.
        // Read from the user's words only, never from a model.
        Ty::Files | Ty::Attachments | Ty::AutoReply | Ty::Outreach => None,
        Ty::VoiceName | Ty::Person | Ty::Recipient => said.loosely(s).then(|| s.into()),
        // Its code, or its name in any interface language ("français",
        // "German"); one of the parameter's options when it lists them
        // (the languages a voice may be cloned in).
        Ty::Language => {
            let code = s.to_ascii_lowercase();
            let code = if LANGUAGES.contains(&code.as_str()) {
                code
            } else {
                cs_server::workflows::language_code_of(s)?.to_string()
            };
            (LANGUAGES.contains(&code.as_str())
                && (p.options.is_empty() || p.options.contains(&code)))
            .then(|| code.into())
        }
        // The place's code, or its name in the user's language ("the
        // Downloads folder" written as the user said it).
        Ty::Place => {
            let code = s.to_ascii_lowercase();
            if PLACES.contains(&code.as_str()) {
                return Some(code.into());
            }
            let lang = cs_lang::Lang::from_code(&ctx.language);
            cs_server::workflows::open_files::place_named(lang, s)
                .or_else(|| {
                    cs_server::workflows::open_files::place_named(cs_lang::Lang::English, s)
                })
                .map(Value::from)
        }
        Ty::SendForm => matches!(s, "voice_message" | "document").then(|| s.into()),
        Ty::OutreachForm => matches!(s, "voice" | "text").then(|| s.into()),
        Ty::MessageKind => matches!(s, "voice_message" | "any").then(|| s.into()),
        Ty::Url => said.contains_exact(s).then(|| s.into()),
        Ty::Voice => {
            if s == cs_server::workflows::params::OWN_VOICE {
                return Some(s.into());
            }
            let names: Vec<&str> = ctx.voices.iter().map(|v| v.name.as_str()).collect();
            if let Some(v) = ctx
                .voices
                .iter()
                .find(|v| cs_lang::fold(&v.name) == cs_lang::fold(s))
            {
                return said
                    .names(&v.name, names.iter().copied())
                    .then(|| v.name.clone().into());
            }
            // A name made with several models, its model after it ("Alice
            // OmniVoice"): kept as given when the rest names one of that
            // name's models; the workflow resolves it the same way.
            let folded = cs_lang::fold(s);
            let mine: Vec<&super::VoiceEntity> = ctx
                .voices
                .iter()
                .filter(|v| {
                    folded
                        .strip_prefix(&cs_lang::fold(&v.name))
                        .is_some_and(|rest| rest.starts_with(' '))
                })
                .collect();
            let first = mine.first()?;
            let rest = &folded[cs_lang::fold(&first.name).len()..];
            let models: Vec<(&str, &str)> = mine
                .iter()
                .map(|v| {
                    let name = ctx
                        .voice_models
                        .iter()
                        .find(|m| m.id == v.model)
                        .map_or(v.model.as_str(), |m| m.name.as_str());
                    (v.model.as_str(), name)
                })
                .collect();
            cs_server::workflows::intent::pick_model(cs_lang::Lang::English, rest, &models)?;
            said.names(&first.name, names.iter().copied())
                .then(|| s.into())
        }
        Ty::VoiceModel => entity_model(&ctx.voice_models, s, said),
        Ty::VoiceModels => None,
        Ty::Site => {
            let site = ctx.sites.iter().find(|x| {
                x.id.eq_ignore_ascii_case(s) || cs_lang::fold(&x.name) == cs_lang::fold(s)
            })?;
            let names: Vec<&str> = ctx.sites.iter().map(|x| x.name.as_str()).collect();
            (said.names(&site.name, names.iter().copied())
                || (!start && ctx.flags.page_site.as_deref() == Some(site.id.as_str())))
            .then(|| site.id.clone().into())
        }
        // The workflow checks its own options; the message is the user's
        // words, mostly.
        Ty::Choice | Ty::LinkUse => {
            (p.options.is_empty() || p.options.iter().any(|o| o == s)).then(|| s.into())
        }
        // The user's own words: a question, a goal, a project's name.
        Ty::Text | Ty::Question | Ty::Goal | Ty::Project => said.mostly(s).then(|| s.into()),
        // The AI to ask (`ask_brain`): a provider id or its name, one of
        // whose names the user said.
        Ty::Brain => {
            let lang = cs_lang::Lang::from_code(&ctx.language);
            let id = cs_server::workflows::ask_brain::provider_of(lang, s)?;
            cs_server::brains::provider_names(lang, id)
                .iter()
                .any(|n| said.loosely(n))
                .then(|| id.into())
        }
        // The provider whose models to show: its id or its name, one of
        // whose names the user said.
        Ty::Provider => {
            let lang = cs_lang::Lang::from_code(&ctx.language);
            let id = cs_server::brains::provider_of(lang, s)?;
            cs_server::brains::provider_names(lang, id)
                .iter()
                .any(|n| said.loosely(n))
                .then(|| id.into())
        }
        // A reasoning effort: a level's id, which the user's words name
        // (the lexicon's, read in code: the same parser as the workflow's).
        Ty::Effort => {
            let lang = cs_lang::Lang::from_code(&ctx.language);
            let level = cs_server::brains::effort_of(s)?;
            said.texts
                .iter()
                .any(|t| cs_server::brains::effort_said(lang, t) == Some(level))
                .then(|| level.into())
        }
        Ty::Flag | Ty::Seconds | Ty::Index | Ty::ActRef => None,
    }
}

/// A model of `list` by its id or name, named in the utterance.
fn entity_model(list: &[super::ModelEntity], s: &str, said: &Said) -> Option<Value> {
    let m = list
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(s) || cs_lang::fold(&m.name) == cs_lang::fold(s))?;
    let others = list.iter().map(|m| m.name.as_str());
    said.names(&m.name, others).then(|| m.id.clone().into())
}

/// The user's words: the utterance and their recent requests.
pub(crate) struct Said {
    lang: cs_lang::Lang,
    texts: Vec<String>,
    num_texts: Vec<String>,
    words: Vec<String>,
}

/// Words of a name or an utterance: folded, split at anything not a letter
/// or a digit, and where letters meet digits ("qwen3" → qwen, 3).
fn words_of(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut digit = false;
    for c in cs_lang::fold(s).chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if !cur.is_empty() && c.is_ascii_digit() != digit {
            out.push(std::mem::take(&mut cur));
        }
        digit = c.is_ascii_digit();
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A word heard is this word of a name: the same, its start (three letters
/// or more), its end with at most three letters lost at the start ("xtral"
/// for "voxtral"), or within a few letters, written or by sound.
fn near(heard: &str, name: &str) -> bool {
    if heard == name {
        return true;
    }
    let (h, n) = (heard.chars().count(), name.chars().count());
    if h < 3 || n < 3 {
        return false;
    }
    if name.starts_with(heard) {
        return true;
    }
    if h >= 4 && name.ends_with(heard) && n - h <= 3 {
        return true;
    }
    let tol = match h.max(n) {
        0..=3 => 0,
        4..=5 => 1,
        6..=8 => 2,
        _ => 3,
    };
    if edit_distance(heard, name) <= tol {
        return true;
    }
    let (a, b) = (sound_key(heard), sound_key(name));
    !a.is_empty() && !b.is_empty() && edit_distance(&a, &b) <= tol
}

impl Said {
    pub(crate) fn new(ctx: &Context, utterance: &str) -> Self {
        let lang = cs_lang::Lang::from_code(&ctx.language);
        let texts: Vec<String> = std::iter::once(utterance.to_string())
            .chain(ctx.recent.iter().cloned())
            .collect();
        let num_texts = texts
            .iter()
            .map(|t| cs_server::voice_names::spoken_number_key(lang, t))
            .collect();
        let words = texts.iter().flat_map(|t| words_of(t)).collect();
        Self {
            lang,
            texts,
            num_texts,
            words,
        }
    }

    /// The said-by-user guard for a name the user gives (a person, a new
    /// voice): every word of it loosely in their words (also matching spoken
    /// numbers like "trois" ↔ "3").
    fn loosely(&self, value: &str) -> bool {
        said_loosely(&self.texts, value)
            || said_loosely(
                &self.num_texts,
                &cs_server::voice_names::spoken_number_key(self.lang, value),
            )
    }

    /// The value appears as written (a link).
    fn contains_exact(&self, value: &str) -> bool {
        self.texts.iter().any(|t| t.contains(value))
    }

    /// Most of a message's words were said (two thirds of its words of
    /// three letters or more): the model may trim or reorder, not write.
    fn mostly(&self, value: &str) -> bool {
        let w: Vec<String> = words_of(value)
            .into_iter()
            .filter(|w| w.chars().count() >= 3)
            .collect();
        if w.is_empty() {
            return true;
        }
        let found = w
            .iter()
            .filter(|x| self.words.iter().any(|h| near(h, x)))
            .count();
        found * 3 >= w.len() * 2
    }

    /// How many words of `name` (three letters or more, not a number) some
    /// word heard is near.
    fn score(&self, heard: &[String], name: &str) -> usize {
        words_of(name)
            .into_iter()
            .filter(|w| w.chars().count() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
            .filter(|w| heard.iter().any(|h| near(h, w)))
            .count()
    }

    /// The user's words name `name` among `all` (the entities of its kind):
    /// some word heard is near one of its words, and no other entity has
    /// more of its words heard. "Whisper français" names the French Whisper
    /// (a translation the model reads; every Whisper ties on "whisper"),
    /// "poquette tts" does not name Qwen3-TTS (Pocket TTS has two words
    /// heard, Qwen3-TTS one).
    pub(crate) fn names<'a>(&self, name: &str, all: impl Iterator<Item = &'a str>) -> bool {
        // Words heard together may be one word of the name ("para kit").
        let mut heard: Vec<String> = self.words.clone();
        heard.extend(self.words.windows(2).map(|w| w.concat()));
        let own = self.score(&heard, name);
        own > 0
            && all
                .filter(|o| cs_lang::fold(o) != cs_lang::fold(name))
                .all(|o| self.score(&heard, o) <= own)
    }
}

#[cfg(test)]
mod tests;
