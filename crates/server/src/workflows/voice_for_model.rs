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

//! `choose_voice_for_model`: "use model X" for a model never used before
//! (see [`crate::voice_model`]): which voice the assistant speaks with.
//!
//! | step | answer | next |
//! |---|---|---|
//! | `voice-for-model` | one voice: the user's voices made with that model, then its ready-made voices of the user's language (ZONOS3-Mini's default voices, OmniVoice's designed gallery, a manifest model's presets with their licences), each with Listen and "Add to my voices"; "Voices of the other languages (N)" shows the rest; or "Cloner une nouvelle voix avec ce modèle"; or "Plus tard" | end: the voice adopted if needed, made the assistant's, confirmed with it; or `clone_voice` at its first step with the model chosen; or nothing |
//!
//! Also offered right after a voice model is installed (`after_install`),
//! when it has ready-made voices: the same step, titled as such.
//!
//! Spoken, in code: "la deuxième", "la voix féminine", a voice's name,
//! "écoute la première", "cloner une nouvelle voix", "les autres langues",
//! "plus tard", "annule".

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::stage::protocol::Node;
use crate::studio::ApiResult;
use async_trait::async_trait;
use cs_lang::lex::voice_for_model as w;
use cs_lang::mt;
use cs_lang::{Lang, tr, trn};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// One voice on offer.
#[derive(Debug, Clone, PartialEq)]
pub struct VoiceChoice {
    /// What the host takes back: an existing voice's id, a ready-made key.
    pub key: String,
    pub label: String,
    /// One of the user's own voices (else ready-made, adopted on choice).
    pub mine: bool,
    pub language: String,
    /// `female` or `male`, when known.
    pub gender: Option<String>,
    /// A ready-made voice's own licence (SPDX, or "unknown"), when the
    /// model declares one.
    pub licence: Option<String>,
    /// Upstream's default voice for its language.
    pub default: bool,
    /// The assistant's voice now.
    pub current: bool,
}

#[async_trait]
pub trait VoiceForModelHost: Send + Sync + 'static {
    /// The model's display name.
    fn model_name(&self, model: &str) -> String;
    /// The voices on offer for `model`, in the order shown: the user's
    /// own first, then the ready-made ones of `language` first.
    async fn choices(&self, model: &str, language: &str, lang: Lang) -> Vec<VoiceChoice>;
    /// Plays a sample of `choice` (generated the first time, cached).
    async fn listen(&self, model: &str, choice: &VoiceChoice) -> ApiResult<()>;
    /// Adopts `choice` if needed and makes it the assistant's voice; says
    /// so with that voice. Returns the voice's name.
    async fn choose(&self, model: &str, choice: &VoiceChoice) -> ApiResult<String>;
    /// Stops the sample playing.
    async fn stop(&self) {}
    /// Whether `model` can clone now (`ModelInfo::cloning`), for the
    /// "clone a new voice" line: what it still needs.
    async fn clone_state(&self, _model: &str) -> Option<cs_engine::CloneState> {
        None
    }
    /// Adds `choice` to the user's voices without making it the
    /// assistant's. Returns the voice's name.
    async fn add(&self, _model: &str, _choice: &VoiceChoice) -> ApiResult<String> {
        Err(crate::ApiError::unavailable(mt!(
            workflows::choose_voice_for_model::CANNOT_ADD
        )))
    }
}

pub struct Def {
    pub host: Arc<dyn VoiceForModelHost>,
}

struct ChooseVoice {
    host: Arc<dyn VoiceForModelHost>,
    lang: Lang,
    model: String,
    model_name: String,
    /// What cloning with it still needs (shown on "clone a new voice").
    cloning: Option<cs_engine::CloneState>,
    choices: Vec<VoiceChoice>,
    listened: Option<usize>,
    /// The user's language (ISO 639-1): its ready-made voices are shown.
    language: String,
    /// The other language whose voices are shown (one at a time).
    open: Option<String>,
    /// The voice whose sample plays (as far as the step knows).
    playing: Option<usize>,
    /// Offered right after the model was installed.
    after_install: bool,
    /// Voices added to the user's this time (by index).
    added: Vec<usize>,
    /// A sample being prepared: the model may be starting, which takes
    /// seconds the first time (audio.cpp loads its GPU library and the
    /// weights); the step shows it and its buttons wait.
    loading: Option<Loading>,
    /// Why the last sample could not play.
    failed: Option<String>,
}

/// A sample asked for, prepared on a task of its own so that the step is
/// shown at once (`watch` waits for its end).
struct Loading {
    index: usize,
    result: Arc<std::sync::Mutex<Option<Result<(), String>>>>,
    done: Arc<tokio::sync::Notify>,
    /// The workflow ended: a sample still being prepared is not played.
    _cancel: tokio_util::sync::DropGuard,
}

#[async_trait]
impl WorkflowDef for Def {
    /// Started by the app only.
    fn requested_by_user(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        "choose_voice_for_model"
    }
    fn description(&self) -> String {
        mt!(workflows::choose_voice_for_model::DESCRIPTION)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Ty};
        const P: &[Param] = &[Param::new("model", Ty::VoiceModel, "voice-for-model").required()];
        P
    }
    fn args_help(&self) -> String {
        mt!(workflows::choose_voice_for_model::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let model = args
            .get("model")
            .and_then(Value::as_str)
            .ok_or_else(|| mt!(workflows::choose_voice_for_model::GIVE_MODEL))?
            .to_string();
        let language = ctx.host.default_language().await;
        let choices = self.host.choices(&model, &language, ctx.lang).await;
        let base = language.split(['-', '_']).next().unwrap_or("").to_string();
        Ok(Box::new(ChooseVoice {
            host: self.host.clone(),
            lang: ctx.lang,
            model_name: self.host.model_name(&model),
            cloning: self.host.clone_state(&model).await,
            model,
            choices,
            listened: None,
            language: base,
            open: None,
            playing: None,
            after_install: args
                .get("after_install")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            added: Vec::new(),
            loading: None,
            failed: None,
        }))
    }
}

impl ChooseVoice {
    /// A licence's short form for a line: "CC BY 4.0", "CC0".
    fn licence_short(&self, l: &str) -> String {
        if l == "unknown" {
            return tr!(self.lang, voice_for_model::NO_LICENCE);
        }
        if l.starts_with("CC0") {
            return "CC0".into();
        }
        l.replace('-', " ")
    }

    /// The muted facts of a line: the licence, the gender when known.
    fn meta(&self, c: &VoiceChoice) -> Option<String> {
        let lang = self.lang;
        let mut parts = Vec::new();
        if let Some(l) = &c.licence {
            parts.push(self.licence_short(l));
        }
        match c.gender.as_deref() {
            Some("female") => parts.push(tr!(lang, voice_for_model::FEMALE_TAG)),
            Some("male") => parts.push(tr!(lang, voice_for_model::MALE_TAG)),
            _ => {}
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// The languages of the ready-made voices other than the user's, in
    /// the order they come, with their count.
    fn other_languages(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        if !self.has_own_language() {
            return out;
        }
        for c in self
            .choices
            .iter()
            .filter(|c| !c.mine && c.language != self.language)
        {
            match out.iter_mut().find(|(l, _)| *l == c.language) {
                Some((_, n)) => *n += 1,
                None => out.push((c.language.clone(), 1)),
            }
        }
        out
    }

    /// Voices of the user's language exist, ready-made or already among
    /// the user's (an install adds that language's ready-made ones).
    fn has_own_language(&self) -> bool {
        self.choices.iter().any(|c| c.language == self.language)
    }

    /// The first list: the user's own voices, then the ready-made ones of
    /// the user's language (all of them when it has none).
    fn main_list(&self) -> Vec<usize> {
        let own = self.has_own_language();
        (0..self.choices.len())
            .filter(|&i| {
                let c = &self.choices[i];
                c.mine || !own || c.language == self.language
            })
            .collect()
    }

    /// The open language's voices, if one is open.
    fn open_list(&self) -> Vec<usize> {
        let Some(open) = &self.open else {
            return Vec::new();
        };
        (0..self.choices.len())
            .filter(|&i| !self.choices[i].mine && &self.choices[i].language == open)
            .collect()
    }

    /// The voices shown, in order: what spoken ordinals count.
    fn visible(&self) -> Vec<usize> {
        let mut v = self.main_list();
        v.extend(self.open_list());
        v
    }

    fn by_gender(&self, g: &str) -> Option<usize> {
        self.visible()
            .into_iter()
            .find(|&i| self.choices[i].gender.as_deref() == Some(g))
    }

    fn language_label(&self, code: &str, n: usize) -> String {
        let name = super::language_name(self.lang, code).unwrap_or_else(|| code.to_string());
        trn!(self.lang, voice_for_model::SECTION, n, language = name)
    }

    /// One compact line per voice: play, the name, the licence (and the
    /// gender), the default and current marks, add and use.
    fn list(&self, id: &str, indices: &[usize]) -> Node {
        let lang = self.lang;
        let items: Vec<Value> = indices
            .iter()
            .map(|&i| {
                let c = &self.choices[i];
                let busy = self.loading.is_some();
                if self.loading.as_ref().is_some_and(|l| l.index == i) {
                    // Its buttons wait: what plays next is this sample.
                    let actions = vec![json!({"id": "listen", "label": tr!(lang, voice_for_model::LOADING, model = self.model_name), "icon": "clock", "disabled": true})];
                    let mut item = json!({"id": i.to_string(), "title": c.label, "actions": actions, "meta": tr!(lang, voice_for_model::LOADING, model = self.model_name)});
                    if c.current {
                        item["current"] = "assistant".into();
                    }
                    return item;
                }
                let mut actions = vec![if self.playing == Some(i) {
                    json!({"id": "listen", "label": tr!(lang, voice_for_model::STOP, voice = c.label), "icon": "stop"})
                } else {
                    json!({"id": "listen", "label": tr!(lang, voice_for_model::LISTEN, voice = c.label), "icon": "play"})
                }];
                if !c.mine && !self.added.contains(&i) {
                    actions.push(json!({"id": "add", "label": tr!(lang, voice_for_model::ADD, voice = c.label), "icon": "plus"}));
                }
                if !c.current {
                    // A word, not an icon: choosing is what the step asks.
                    actions.push(json!({"id": "use", "label": tr!(lang, voice_for_model::CHOOSE_SHORT), "tone": "primary"}));
                }
                if busy {
                    for a in &mut actions {
                        a["disabled"] = true.into();
                    }
                }
                let mut item = json!({"id": i.to_string(), "title": c.label, "actions": actions});
                if let Some(m) = self.meta(c) {
                    item["meta"] = m.into();
                }
                if c.default && !c.mine {
                    item["badge"] = tr!(lang, voice_for_model::DEFAULT_TAG).into();
                }
                if c.current {
                    item["current"] = "assistant".into();
                }
                item
            })
            .collect();
        Node::trusted(id, "list")
            .prop("items", items)
            .prop("density", "compact")
    }

    /// Prepares and plays a sample on a task of its own; the step shows
    /// it loading until `refresh` reads the end.
    fn start_listen(&mut self, i: usize, choice: VoiceChoice) {
        let result = Arc::new(std::sync::Mutex::new(None));
        let done = Arc::new(tokio::sync::Notify::new());
        let cancel = tokio_util::sync::CancellationToken::new();
        let (host, model) = (self.host.clone(), self.model.clone());
        let (r, d, c) = (result.clone(), done.clone(), cancel.clone());
        tokio::spawn(async move {
            let out = tokio::select! {
                () = c.cancelled() => return,
                out = host.listen(&model, &choice) => out.map_err(|e| e.message),
            };
            *r.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
            d.notify_one();
        });
        self.playing = None;
        self.loading = Some(Loading {
            index: i,
            result,
            done,
            _cancel: cancel.drop_guard(),
        });
    }

    fn index_of(a: &str, prefix: &str) -> Option<usize> {
        a.strip_prefix(prefix).and_then(|n| n.parse::<usize>().ok())
    }
}

#[async_trait]
impl Workflow for ChooseVoice {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut options: Vec<Opt> = Vec::new();
        // The other languages, folded: one line each with its count.
        for (code, n) in self.other_languages() {
            options.push(
                Opt::new(&format!("lang-{code}"), self.language_label(&code, n)).icon("globe"),
            );
        }
        // A model that clones once completed: the line says what it needs
        // (the clone step offers the token or the install).
        let needs = match &self.cloning {
            Some(cs_engine::CloneState::NeedsToken { .. }) => {
                Some(tr!(lang, clone_voice::model::NEEDS_TOKEN))
            }
            Some(cs_engine::CloneState::NeedsTerms { .. }) => {
                Some(tr!(lang, clone_voice::model::NEEDS_TERMS))
            }
            Some(cs_engine::CloneState::NeedsInstall {
                component: cs_engine::Component::Cloning,
                ..
            }) => Some(tr!(lang, clone_voice::model::CLONING_PARTS)),
            _ => None,
        };
        let mut clone = Opt::new("clone", tr!(lang, voice_for_model::CLONE))
            .icon("plus")
            .said(lang, w::CLONE);
        if let Some(d) = needs {
            clone = clone.describe(d);
        }
        options.push(clone);
        options.push(
            Opt::new("later", tr!(lang, voice_for_model::LATER))
                .icon("close")
                .said(lang, w::LATER),
        );
        let (title, question) = if self.after_install {
            (
                tr!(
                    lang,
                    voice_for_model::INSTALLED_TITLE,
                    model = self.model_name
                ),
                tr!(lang, voice_for_model::INSTALLED_QUESTION),
            )
        } else {
            (
                tr!(lang, voice_for_model::TITLE, model = self.model_name),
                tr!(lang, voice_for_model::QUESTION, model = self.model_name),
            )
        };
        let mut s = Step::new(
            "voice-for-model",
            title,
            question,
            Expect::Choice { options },
        );
        s.can_back = false;
        if self.choices.is_empty() {
            s.body.push(
                Node::trusted("no-voice", "text")
                    .prop("text", tr!(lang, voice_for_model::NO_VOICE)),
            );
            return s;
        }
        if self.after_install {
            s.body.push(Node::trusted("not-yet", "text").prop(
                "text",
                tr!(
                    lang,
                    voice_for_model::NOT_IN_USE_YET,
                    model = self.model_name
                ),
            ));
        }
        if let Some(why) = &self.failed {
            s.notice = Some(why.clone());
        }
        let main = self.main_list();
        if self.has_own_language() {
            let n = main
                .iter()
                .filter(|&&i| self.choices[i].language == self.language)
                .count();
            s.body.push(
                Node::trusted("voices-title", "text")
                    .prop("text", self.language_label(&self.language, n)),
            );
        }
        s.body.push(self.list("act-voices", &main));
        if let Some(open) = &self.open {
            let more = self.open_list();
            s.body.push(
                Node::trusted("more-title", "text")
                    .prop("text", self.language_label(open, more.len())),
            );
            s.body.push(self.list("act-more", &more));
        }
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match input {
            Input::Choice(c) if c == "clone" => Ok(Next::Done(json!({
                "clone": {"model": self.model},
                "say": tr!(lang, voice_for_model::CLONING),
            }))),
            Input::Choice(c) if c == "later" => Ok(Next::Done(json!({"later": true}))),
            Input::Choice(c) if c.starts_with("lang-") => {
                let code = c["lang-".len()..].to_string();
                // One open at a time; the open one closes.
                self.open = if self.open.as_deref() == Some(code.as_str()) {
                    None
                } else {
                    Some(code)
                };
                Ok(Next::Show)
            }
            Input::Choice(c) => {
                let i = Self::index_of(&c, "c").ok_or("unknown voice")?;
                self.use_voice(i).await
            }
            Input::Action(a) if a.starts_with("use-") && self.loading.is_some() => {
                let _ = a;
                Ok(Next::Show)
            }
            Input::Action(a) if a.starts_with("use-") => {
                let i = Self::index_of(&a, "use-").ok_or("unknown voice")?;
                self.use_voice(i).await
            }
            Input::Action(a) if a.starts_with("add-") => {
                let i = Self::index_of(&a, "add-").ok_or("unknown action")?;
                let choice = self.choices.get(i).cloned().ok_or("unknown voice")?;
                self.host
                    .add(&self.model, &choice)
                    .await
                    .map_err(|e| e.message)?;
                if !self.added.contains(&i) {
                    self.added.push(i);
                }
                Ok(Next::Show)
            }
            Input::Action(a) => {
                let i = Self::index_of(&a, "listen-").ok_or("unknown action")?;
                let choice = self.choices.get(i).cloned().ok_or("unknown voice")?;
                if self.loading.is_some() {
                    // One sample at a time: the one being prepared plays.
                    return Ok(Next::Show);
                }
                if self.playing == Some(i) {
                    self.playing = None;
                    self.host.stop().await;
                    return Ok(Next::Show);
                }
                self.listened = Some(i);
                self.failed = None;
                self.start_listen(i, choice);
                Ok(Next::Show)
            }
            _ => Err(tr!(lang, voice_for_model::CHOOSE)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn watch(&self) -> Option<super::Watch> {
        let l = self.loading.as_ref()?;
        let (result, done) = (l.result.clone(), l.done.clone());
        Some(Box::pin(async move {
            // `notify_one` keeps its permit: an end before this wait counts.
            if result.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                done.notified().await;
            }
        }))
    }

    async fn refresh(&mut self, _ctx: &Ctx<'_>) -> bool {
        let Some(l) = &self.loading else {
            return false;
        };
        let Some(r) = l.result.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return false;
        };
        let i = l.index;
        self.loading = None;
        match r {
            Ok(()) => self.playing = Some(i),
            Err(e) => {
                self.playing = None;
                self.failed = Some(e);
            }
        }
        true
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}

    /// "Écoute la deuxième", "la voix féminine", "ajoute Estelle",
    /// "utilise Cosette", "celle-là", "plus tard".
    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<super::voice::Spoken> {
        use super::voice::{Spoken, normalise, ordinal};
        let lex = cs_lang::lexicon(lang);
        let u = normalise(said);
        let gender = |x: &str| -> Option<usize> {
            let x = lex
                .strip_start(w::ARTICLES, x)
                .unwrap_or_else(|| x.to_string());
            if lex.is(w::FEMALE, &x) {
                self.by_gender("female")
            } else if lex.is(w::MALE, &x) {
                self.by_gender("male")
            } else {
                None
            }
        };
        let visible = self.visible();
        let named = |rest: &str| -> Option<usize> {
            gender(rest)
                .or_else(|| ordinal(lang, rest, visible.len()).map(|k| visible[k]))
                .or_else(|| {
                    let r = lex
                        .strip_start(w::VOICE_PREFIX, rest)
                        .filter(|r| !r.is_empty())
                        .unwrap_or_else(|| rest.to_string());
                    visible
                        .iter()
                        .copied()
                        .find(|&i| normalise(&self.choices[i].label) == r)
                })
        };
        if lex.is(w::LATER, &u) {
            return Some(Spoken::Input(Input::Choice("later".into())));
        }
        if let Some(rest) = lex.strip_start(w::LISTEN, &u).filter(|r| !r.is_empty()) {
            let i = named(&rest)?;
            return Some(Spoken::Input(Input::Action(format!("listen-{i}"))));
        }
        if let Some(rest) = lex.strip_start(w::ADD, &u).filter(|r| !r.is_empty()) {
            let i = named(&rest)?;
            return Some(Spoken::Input(Input::Action(format!("add-{i}"))));
        }
        if lex.is(w::THIS_ONE, &u) {
            let i = self.listened?;
            return Some(Spoken::Input(Input::Action(format!("use-{i}"))));
        }
        let pick = lex
            .strip_start(w::USE, &u)
            .or_else(|| lex.strip_start(w::PICK, &u))
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| u.clone());
        if let Some(i) = named(&pick) {
            return Some(Spoken::Input(Input::Action(format!("use-{i}"))));
        }
        super::voice::match_spoken(step, said, lang)
    }
}

impl ChooseVoice {
    async fn use_voice(&mut self, i: usize) -> Result<Next, String> {
        let choice = self.choices.get(i).cloned().ok_or("unknown voice")?;
        let name = self
            .host
            .choose(&self.model, &choice)
            .await
            .map_err(|e| e.message)?;
        // Confirmed by the host, with the new voice: nothing more.
        Ok(Next::Done(json!({"voice": name, "model": self.model})))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Host {
        calls: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl VoiceForModelHost for Host {
        fn model_name(&self, _: &str) -> String {
            "ZONOS3-Mini".into()
        }
        async fn choices(&self, _: &str, _: &str, _: Lang) -> Vec<VoiceChoice> {
            let c = |key: &str, label: &str, mine: bool, g: &str| VoiceChoice {
                key: key.into(),
                label: label.into(),
                mine,
                language: "fr".into(),
                gender: Some(g.into()),
                licence: None,
                default: false,
                current: false,
            };
            vec![
                c("v1", "Bob", true, "male"),
                c("ready:fr-f", "Camille", false, "female"),
                c("ready:fr-m", "John", false, "male"),
            ]
        }
        async fn listen(&self, _: &str, c: &VoiceChoice) -> ApiResult<()> {
            self.calls.lock().unwrap().push(format!("listen {}", c.key));
            Ok(())
        }
        async fn choose(&self, m: &str, c: &VoiceChoice) -> ApiResult<String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("choose {m} {}", c.key));
            Ok(c.label.clone())
        }
    }

    async fn start(host: Arc<Host>) -> Box<dyn Workflow> {
        let stage = crate::stage::Stage::new("fr");
        let wh: Arc<dyn super::super::WorkflowHost> =
            Arc::new(super::super::fake::FakeHost::default());
        let ctx = Ctx {
            host: &wh,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut args = Map::new();
        args.insert("model".into(), "zonos3-mini".into());
        Def { host }.start(&ctx, &args).await.unwrap()
    }

    fn picked(wf: &dyn Workflow, said: &str) -> Option<String> {
        match wf.spoken_answer(&wf.step(), said, Lang::French) {
            Some(super::super::voice::Spoken::Input(Input::Choice(c))) => Some(c),
            Some(super::super::voice::Spoken::Input(Input::Action(a))) => Some(a),
            _ => None,
        }
    }

    fn items(s: &Step, id: &str) -> Vec<Value> {
        s.body
            .iter()
            .find(|n| n.id == id)
            .and_then(|n| n.props.get("items"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    #[tokio::test]
    async fn the_chooser_lists_mine_then_ready_made_then_clone_and_reads_speech() {
        let host = Arc::new(Host::default());
        let wf = start(host.clone()).await;
        let s = wf.step();
        let Expect::Choice { options } = &s.expects else {
            panic!()
        };
        let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["clone", "later"]);
        // One compact line per voice, no cards nor pills.
        let list = s.body.iter().find(|n| n.id == "act-voices").unwrap();
        assert_eq!(list.props["density"], "compact");
        assert_eq!(items(&s, "act-voices").len(), 3);
        assert!(!s.body.iter().any(|n| n.id == "listen-row"));
        assert_eq!(picked(&*wf, "la deuxième").as_deref(), Some("use-1"));
        assert_eq!(picked(&*wf, "la voix féminine").as_deref(), Some("use-1"));
        assert_eq!(picked(&*wf, "John").as_deref(), Some("use-2"));
        assert_eq!(picked(&*wf, "utilise John").as_deref(), Some("use-2"));
        assert_eq!(picked(&*wf, "ajoute John").as_deref(), Some("add-2"));
        assert_eq!(
            picked(&*wf, "écoute la première").as_deref(),
            Some("listen-0")
        );
        assert_eq!(
            picked(&*wf, "cloner une nouvelle voix").as_deref(),
            Some("clone")
        );
        assert_eq!(picked(&*wf, "je ne sais pas trop"), None);
    }

    #[tokio::test]
    async fn a_choice_is_applied_and_clone_hands_over_with_the_model() {
        let host = Arc::new(Host::default());
        let stage = crate::stage::Stage::new("fr");
        let wh: Arc<dyn super::super::WorkflowHost> =
            Arc::new(super::super::fake::FakeHost::default());
        let ctx = Ctx {
            host: &wh,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let mut wf = start(host.clone()).await;
        assert_eq!(
            wf.answer(&ctx, Input::Action("listen-1".into())).await,
            Ok(Next::Show)
        );
        // The sample is being prepared (the model may be starting): the
        // line says so and every button waits.
        let it = items(&wf.step(), "act-voices");
        assert_eq!(it[1]["actions"][0]["icon"], "clock");
        assert!(it.iter().all(|i| {
            i["actions"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["disabled"] == true)
        }));
        assert_eq!(
            wf.answer(&ctx, Input::Action("use-2".into())).await,
            Ok(Next::Show)
        );
        // Once it plays, the line offers Stop.
        wf.watch()
            .expect("a sample being prepared is watched")
            .await;
        assert!(wf.refresh(&ctx).await);
        assert!(wf.watch().is_none());
        let it = items(&wf.step(), "act-voices");
        assert_eq!(it[1]["actions"][0]["icon"], "stop");
        assert!(
            it[2]["actions"]
                .as_array()
                .unwrap()
                .iter()
                .all(|a| a["disabled"].is_null())
        );
        let Ok(Next::Done(r)) = wf.answer(&ctx, Input::Action("use-2".into())).await else {
            panic!()
        };
        assert_eq!(r["voice"], "John");
        assert_eq!(
            *host.calls.lock().unwrap(),
            [
                "listen ready:fr-f".to_string(),
                "choose zonos3-mini ready:fr-m".into()
            ]
        );
        let mut wf = start(host.clone()).await;
        let Ok(Next::Done(r)) = wf.answer(&ctx, Input::Choice("clone".into())).await else {
            panic!()
        };
        assert_eq!(r["clone"]["model"], "zonos3-mini");
    }

    struct Presets {
        added: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl VoiceForModelHost for Presets {
        fn model_name(&self, _: &str) -> String {
            "Pocket TTS".into()
        }
        async fn choices(&self, _: &str, _: &str, _: Lang) -> Vec<VoiceChoice> {
            let c = |key: &str, label: &str, language: &str, default: bool| VoiceChoice {
                key: key.into(),
                label: label.into(),
                mine: false,
                language: language.into(),
                gender: None,
                licence: Some("CC0-1.0".into()),
                default,
                current: false,
            };
            vec![
                c("preset:fr-estelle", "Estelle", "fr", true),
                c("preset:fr-alba", "Alba", "fr", false),
                c("preset:en-alba", "Alba", "en", true),
                c("preset:de-juergen", "Juergen", "de", true),
            ]
        }
        async fn listen(&self, _: &str, _: &VoiceChoice) -> ApiResult<()> {
            Ok(())
        }
        async fn choose(&self, _: &str, c: &VoiceChoice) -> ApiResult<String> {
            Ok(c.label.clone())
        }
        async fn add(&self, _: &str, c: &VoiceChoice) -> ApiResult<String> {
            self.added.lock().unwrap().push(c.key.clone());
            Ok(c.label.clone())
        }
    }

    #[tokio::test]
    async fn after_an_install_the_users_language_comes_first_and_the_rest_is_folded() {
        let stage = crate::stage::Stage::new("fr");
        let wh: Arc<dyn super::super::WorkflowHost> =
            Arc::new(super::super::fake::FakeHost::default());
        let ctx = Ctx {
            host: &wh,
            stage: &stage,
            lang: cs_lang::Lang::French,
            stop: Default::default(),
            detach: Default::default(),
        };
        let host = Arc::new(Presets {
            added: Mutex::default(),
        });
        let mut args = Map::new();
        args.insert("model".into(), "pocket-tts".into());
        args.insert("after_install".into(), true.into());
        let mut wf = Def { host: host.clone() }.start(&ctx, &args).await.unwrap();
        let s = wf.step();
        assert!(s.title.contains("Pocket TTS est installé"), "{}", s.title);
        let Expect::Choice { options } = &s.expects else {
            panic!()
        };
        let ids: Vec<&str> = options.iter().map(|o| o.id.as_str()).collect();
        // The other languages folded, one line each with its count.
        assert_eq!(ids, ["lang-en", "lang-de", "clone", "later"]);
        assert!(options[0].label.contains("1 voice") || options[0].label.contains("1 voix"));
        // French only, one line each: name, licence short, default tag.
        let fr = items(&s, "act-voices");
        assert_eq!(fr.len(), 2);
        assert_eq!(fr[0]["title"], "Estelle");
        assert_eq!(fr[0]["meta"], "CC0");
        assert_eq!(fr[0]["badge"], "par défaut");
        assert!(
            s.body
                .iter()
                .any(|n| n.props.get("text").and_then(Value::as_str) == Some("Français · 2 voix"))
        );
        assert_eq!(picked(&*wf, "la deuxième").as_deref(), Some("use-1"));
        assert_eq!(picked(&*wf, "plus tard").as_deref(), Some("later"));
        // The fixture the page is checked against (`stage:check`): the
        // step's body, French voices only, one line each.
        let body = Node::trusted("voices", "stack").prop("gap", "sm");
        let body = s.body.iter().cloned().fold(body, |n, c| n.child(c));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/stage_fixtures/server/voice_for_model/after_install.json");
        let v = serde_json::to_value(&body).unwrap();
        if std::env::var_os("STAGE_FIXTURES_WRITE").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
        } else {
            let want: Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(v, want, "run with STAGE_FIXTURES_WRITE=1");
        }
        // Added without becoming the assistant's voice; the step stays.
        assert_eq!(
            wf.answer(&ctx, Input::Action("add-0".into())).await,
            Ok(Next::Show)
        );
        assert_eq!(*host.added.lock().unwrap(), ["preset:fr-estelle"]);
        assert_eq!(
            items(&wf.step(), "act-voices")[0]["actions"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        // A language opens; one at a time.
        assert_eq!(
            wf.answer(&ctx, Input::Choice("lang-en".into())).await,
            Ok(Next::Show)
        );
        assert_eq!(items(&wf.step(), "act-more").len(), 1);
        assert_eq!(picked(&*wf, "la troisième").as_deref(), Some("use-2"));
        let Ok(Next::Done(r)) = wf.answer(&ctx, Input::Choice("later".into())).await else {
            panic!()
        };
        assert_eq!(r["later"], true);
    }
}
