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

//! `ask_brain`: one question of the user sent once to another AI they name
//! ("ask ChatGPT to summarise this book"), without switching the
//! assistant's brain, its answer shown on the stage as a chat page (the
//! question as the user's bubble, the answer rendered from Markdown by the
//! page as inert text, the AI's name, icon and model as the header).
//!
//! Only a brain the user has already set up (ready in the brains listing)
//! is asked; what leaves the machine is the user's question (and, for a
//! follow-up, the earlier questions and answers of this page) to that one
//! provider, never the assistant's prompt, tools or conversation. The
//! vendors' command-line agents (`*-cli`) run only as the assistant
//! (restricted to the app's tools on a private MCP server): they are shown
//! disabled, "not available for a one-off question".
//!
//! The thread lives in this workflow only, while its page is open: at most
//! [`MAX_EXCHANGES`] exchanges and [`MAX_THREAD_BYTES`] of text, the
//! oldest leaving first. Nothing of the answer reaches the assistant's
//! model (the result carries none of it).
//!
//! | step | expects | then |
//! |---|---|---|
//! | `ab-brain` | choice: a ready brain (the others disabled, with why) | `ab-question`, or `ab-running` when the question is known |
//! | `ab-question` | text (dictation) | `ab-running` |
//! | `ab-running` | none (cancellable) | `ab-answer`; on failure or cancel back to the question (or the answer page) with why |
//! | `ab-answer` | choice: `follow-up`, `close`; `transcript#ab-thread` (Markdown, header) | `ab-follow-up`; done |
//! | `ab-follow-up` | text (dictation), the thread above it | `ab-running` |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use super::params::{self, Param, Source, Ty};
use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::brains::{self, BrainChoice, BrainEntry, BrainsHost, BrainsReport, Target};
use crate::stage::protocol::Node;

pub const NAME: &str = "ask_brain";
/// Question-and-answer pairs kept in one page's thread.
pub const MAX_EXCHANGES: usize = 6;
/// Longest question sent.
pub const MAX_QUESTION_CHARS: usize = 4_000;
/// Longest answer kept (bytes, cut at a character boundary): within the
/// stage's limit for one turn (`scene::MAX_TURN_CHARS`).
pub const MAX_ANSWER_BYTES: usize = 30_000;
/// The thread's text, at most (bytes): within the stage's scene limit.
pub const MAX_THREAD_BYTES: usize = 64 * 1024;

/// The providers a spoken name may designate, as the brains listing names
/// them.
pub const PROVIDERS: [&str; 8] = [
    "local",
    "anthropic",
    "openai",
    "google",
    "custom",
    "claude-cli",
    "codex-cli",
    "agy-cli",
];

static PARAMS: &[Param] = &[
    Param::new("brain", Ty::Brain, "ab-brain")
        .required()
        .from(&[Source::Request, Source::Args]),
    Param::new("question", Ty::Question, "ab-question")
        .required()
        .from(&[Source::Request, Source::Args]),
];

/// A provider that can take a one-off question: a chat API (hosted, a
/// custom endpoint or the local model), not a vendor's agent program.
pub fn one_off(provider: &str) -> bool {
    !provider.ends_with("-cli")
}

/// One question and its answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Exchange {
    pub question: String,
    pub answer: String,
}

/// What the asked AI answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// Markdown, as the provider wrote it.
    pub text: String,
    /// The model that answered (its id).
    pub model: String,
}

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq)]
pub enum AskError {
    /// The user stopped it.
    Cancelled,
    /// The reason, for the user, from the app's error lines (quota, key,
    /// sign-in, network...).
    Failed(String),
}

/// The host side: one request to one provider, nothing else.
#[async_trait]
pub trait AskHost: Send + Sync + 'static {
    /// Sends `thread` then `question` to `choice`'s provider (its model when
    /// one is named, else the one it uses) as one request: a neutral
    /// instruction, no tools, no app context. Only a ready provider that
    /// takes one-off questions ([`one_off`]) is asked; the host checks it
    /// again. Stops when `stop` is cancelled.
    async fn ask(
        &self,
        choice: &BrainChoice,
        thread: &[Exchange],
        question: &str,
        stop: &CancellationToken,
    ) -> Result<Answer, AskError>;
}

pub struct Def {
    pub brains: Arc<dyn BrainsHost>,
    pub host: Arc<dyn AskHost>,
}

// ---------------------------------------------------------------- words

/// A request to ask a named AI, read in code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// One of [`PROVIDERS`].
    pub provider: &'static str,
    /// The words after the name (its case and punctuation kept), when any.
    pub question: Option<String>,
    /// Where the request starts in the utterance (its token): 0 when it
    /// opens it.
    pub at: usize,
}

/// The provider a value names: its id, or one of its names as said
/// ("ChatGPT", "the local model").
pub fn provider_of(lang: Lang, s: &str) -> Option<&'static str> {
    let s = cs_lang::trim_heard(s);
    if let Some(p) = PROVIDERS.iter().find(|p| p.eq_ignore_ascii_case(s)) {
        return Some(p);
    }
    let folded = cs_lang::fold(s);
    let lex = cs_lang::lexicon(lang);
    let folded = lex
        .strip_start(cs_lang::lex::brains::ARTICLES, &folded)
        .unwrap_or(folded);
    PROVIDERS
        .iter()
        .copied()
        .find(|p| brains::provider_names(lang, p).contains(&folded))
}

/// The longest provider name at token `i`, and how many tokens it takes.
fn provider_at(lex: &cs_lang::Lexicon, words: &[&str], i: usize) -> Option<(&'static str, usize)> {
    use cs_lang::lex::brains::providers as p;
    let concepts = [
        p::LOCAL,
        p::ANTHROPIC,
        p::OPENAI,
        p::GOOGLE,
        p::CUSTOM,
        p::CLAUDE_CLI,
        p::CODEX_CLI,
    ];
    let mut best: Option<(&'static str, usize)> = None;
    for (id, c) in PROVIDERS.iter().zip(concepts) {
        if let Some(n) = lex.starts_at(c, words, i)
            && best.is_none_or(|(_, m)| n > m)
        {
            best = Some((id, n));
        }
    }
    best
}

/// The question as said: separators and spaces off its ends.
fn clean(s: &str) -> Option<String> {
    let s = s
        .trim_start_matches(|c: char| c.is_whitespace() || ",:;-–—".contains(c))
        .trim_end();
    (!s.is_empty()).then(|| s.to_string())
}

/// "Ask ChatGPT to summarise this book", "demande à Claude de …", "ChatGPT
/// に…聞いて": the AI named after an asking verb (`ask_brain.toml`
/// `ask`, articles aside, then `connector`), or, in languages that put the
/// verb last, before it (`addressed`, `ask_end`). `None` when the
/// utterance names no AI that way.
pub fn read(lang: Lang, text: &str) -> Option<Asked> {
    use cs_lang::lex::ask_brain as w;
    let lex = cs_lang::lexicon(lang);
    let toks = cs_lang::tokens(text);
    let words: Vec<&str> = toks.iter().map(|t| t.folded.as_str()).collect();
    for i in 0..words.len() {
        if let Some(n) = lex.starts_at(w::ASK, &words, i) {
            let mut j = i + n;
            if let Some(a) = lex.starts_at(cs_lang::lex::brains::ARTICLES, &words, j)
                && provider_at(&lex, &words, j + a).is_some()
            {
                j += a;
            }
            if let Some((provider, m)) = provider_at(&lex, &words, j) {
                let mut k = j + m;
                if let Some(c) = lex.starts_at(w::CONNECTOR, &words, k) {
                    k += c;
                }
                return Some(Asked {
                    provider,
                    question: toks.get(k).and_then(|t| clean(&text[t.start..])),
                    at: i,
                });
            }
        }
        if let Some((provider, m)) = provider_at(&lex, &words, i) {
            let mut k = i + m;
            if let Some(a) = lex.starts_at(w::ADDRESSED, &words, k) {
                k += a;
            }
            if let Some(e) =
                (k..words.len()).find(|&e| lex.starts_at(w::ASK_END, &words, e).is_some())
            {
                return Some(Asked {
                    provider,
                    question: (e > k)
                        .then(|| clean(&text[toks[k].start..toks[e].start]))
                        .flatten(),
                    at: i,
                });
            }
        }
    }
    None
}

/// `text` cut to at most `max` bytes at a character boundary.
fn cut(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// The oldest exchanges leave until the thread fits; true when some left.
pub fn bound(thread: &mut Vec<Exchange>) -> bool {
    let size =
        |t: &[Exchange]| -> usize { t.iter().map(|e| e.question.len() + e.answer.len()).sum() };
    let mut dropped = false;
    while thread.len() > MAX_EXCHANGES || (thread.len() > 1 && size(thread) > MAX_THREAD_BYTES) {
        thread.remove(0);
        dropped = true;
    }
    dropped
}

// ---------------------------------------------------------------- workflow

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Brain,
    Question,
    Running,
    Answer,
    FollowUp,
}

struct Asking {
    host: Arc<dyn AskHost>,
    report: BrainsReport,
    lang: Lang,
    brain: Option<BrainChoice>,
    /// The question to send next.
    question: Option<String>,
    thread: Vec<Exchange>,
    /// The model of the last answer.
    model: String,
    at: At,
    notice: Option<String>,
    /// The oldest exchanges left the thread.
    dropped: bool,
    /// The brain came from the start (said with the request): no way back
    /// to its choice.
    brain_given: bool,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::ask_brain::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::ask_brain::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let report = self.brains.brains().await.current_first();
        let mut w = Asking {
            host: self.host.clone(),
            report,
            lang: ctx.lang,
            brain: None,
            question: None,
            thread: Vec::new(),
            model: String::new(),
            at: At::Brain,
            notice: None,
            dropped: false,
            brain_given: false,
        };
        let mut values = Map::new();
        for k in ["brain", "model", "question"] {
            if let Some(v) = args.get(k) {
                values.insert(k.into(), v.clone());
            }
        }
        // A brain that cannot be asked is not an error of the start: its
        // step shows it disabled, with why.
        w.apply(&values);
        w.brain_given = w.brain.is_some();
        Ok(Box::new(w))
    }
}

impl Asking {
    fn entry(&self, provider: &str) -> Option<&BrainEntry> {
        self.report.get(provider)
    }

    /// The AI's name as the page shows it ("ChatGPT (OpenAI)").
    fn name(&self) -> String {
        let p = self.brain.as_ref().map_or("", |b| b.provider.as_str());
        self.entry(p)
            .map_or_else(|| p.to_string(), |b| b.name.clone())
    }

    /// Why `provider` cannot be asked now (`None`: it can).
    fn refusal(&self, provider: &str) -> Option<String> {
        let Some(b) = self.entry(provider) else {
            return Some(mt!(workflows::ask_brain::CHOOSE));
        };
        if !one_off(provider) {
            return Some(tr!(self.lang, ask_brain::NOT_ONE_OFF));
        }
        if !b.ready() {
            let why = b
                .user_must
                .clone()
                .or_else(|| b.why.clone())
                .unwrap_or_else(|| b.state.clone());
            return Some(tr!(
                self.lang,
                ask_brain::NOT_READY,
                provider = b.name,
                why = why
            ));
        }
        None
    }

    /// A brain from a value: a provider id, or its name or a model as said
    /// (the listing's matching).
    fn brain_of(&self, v: &str) -> Option<BrainChoice> {
        if PROVIDERS.contains(&v) || self.entry(v).is_some() {
            return Some(BrainChoice {
                provider: v.to_string(),
                model: None,
                effort: None,
            });
        }
        match brains::match_target(self.lang, v, &self.report)? {
            Target::One(c) => Some(c),
            Target::Ambiguous => None,
        }
    }

    /// Sets the brain; another one than before starts a new thread (its
    /// exchanges are never sent to a provider the user did not name for
    /// them). `Err`: why it cannot be asked.
    fn set_brain(&mut self, choice: BrainChoice) -> Result<(), String> {
        if let Some(why) = self.refusal(&choice.provider) {
            return Err(why);
        }
        if self
            .brain
            .as_ref()
            .is_some_and(|b| b.provider != choice.provider)
        {
            self.thread.clear();
            self.dropped = false;
        }
        self.brain = Some(choice);
        Ok(())
    }

    fn set_question(&mut self, q: &str) -> Result<(), String> {
        let q = q.trim();
        if q.is_empty() {
            return Err(tr!(self.lang, params::ask::QUESTION));
        }
        if q.chars().count() > MAX_QUESTION_CHARS {
            return Err(tr!(self.lang, ask_brain::TOO_LONG));
        }
        self.question = Some(q.to_string());
        Ok(())
    }

    /// Where the workflow goes once its values changed.
    fn advance(&mut self) {
        self.at = match (&self.brain, &self.question) {
            (None, _) => At::Brain,
            (Some(_), None) if self.thread.is_empty() => At::Question,
            (Some(_), None) => At::Answer,
            (Some(_), Some(_)) => At::Running,
        };
    }

    /// Applies the values it knows; a brain that cannot be asked is not
    /// taken (the brain chosen before stays), with why. Returns the keys
    /// applied.
    fn apply(&mut self, values: &Map<String, Value>) -> Vec<String> {
        let mut applied = Vec::new();
        if let Some(b) = values.get("brain").and_then(Value::as_str) {
            match self.brain_of(b) {
                Some(mut c) => {
                    if c.model.is_none()
                        && let Some(m) = values
                            .get("model")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|m| !m.is_empty())
                        && self.entry(&c.provider).is_some_and(|e| {
                            e.model(m).is_some_and(|bm| bm.unavailable.is_none()) || e.model == m
                        })
                    {
                        c.model = Some(m.to_owned());
                    }
                    match self.set_brain(c) {
                        Ok(()) => applied.push("brain".to_string()),
                        Err(why) => self.notice = Some(why),
                    }
                }
                None => self.notice = Some(mt!(workflows::ask_brain::CHOOSE)),
            }
        }
        if let Some(q) = values.get("question").and_then(Value::as_str) {
            match self.set_question(q) {
                Ok(()) => applied.push("question".to_string()),
                Err(why) => self.notice = Some(why),
            }
        }
        if !applied.is_empty() {
            self.advance();
        }
        applied
    }

    fn options(&self) -> Vec<Opt> {
        self.report
            .brains
            .iter()
            .map(|b| {
                let names = brains::provider_names(self.lang, &b.provider);
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut o = Opt::new(&b.provider, b.name.clone())
                    .icon(brains::icon(&b.provider))
                    .aliases(&refs);
                if !b.model.is_empty() {
                    o = o.describe(brains::model_label(b, &b.model));
                }
                match self.refusal(&b.provider) {
                    Some(why) => o.disabled(why),
                    None => o,
                }
            })
            .collect()
    }

    /// The chat as the page shows it: the questions as the user's bubbles,
    /// the answers as Markdown, the AI's name, icon and model above.
    fn thread_node(&self, pending: Option<&str>) -> Node {
        let mut turns = Vec::new();
        for e in &self.thread {
            turns.push(json!({"role": "user", "text": e.question}));
            turns.push(json!({"role": "assistant", "text": e.answer}));
        }
        if let Some(q) = pending {
            turns.push(json!({"role": "user", "text": q}));
        }
        let provider = self.brain.as_ref().map_or("", |b| b.provider.as_str());
        let mut n = Node::trusted("ab-thread", "transcript")
            .prop("turns", Value::Array(turns))
            .prop("format", "markdown")
            .prop("name", self.name())
            .prop("icon", brains::icon(provider));
        let model = match self.entry(provider) {
            Some(b) if !self.model.is_empty() => brains::model_label(b, &self.model),
            _ => self.model.clone(),
        };
        if !model.is_empty() {
            n = n.prop("model", model);
        }
        n
    }

    fn running_question(&self) -> Option<&str> {
        self.question.as_deref()
    }
}

#[async_trait]
impl Workflow for Asking {
    fn step(&self) -> Step {
        let lang = self.lang;
        let name = self.name();
        let mut s = match self.at {
            At::Brain => {
                let mut s = params::ask_step(
                    &PARAMS[0],
                    lang,
                    tr!(lang, ask_brain::TITLE),
                    self.options(),
                    String::new(),
                );
                s.can_back = false;
                s
            }
            At::Question => {
                let mut s = params::ask_step(
                    &PARAMS[1],
                    lang,
                    tr!(lang, ask_brain::TITLE_PROVIDER, provider = name),
                    Vec::new(),
                    self.question.clone().unwrap_or_default(),
                );
                s.can_back = !self.brain_given;
                s
            }
            At::Running => {
                let label = tr!(lang, ask_brain::ASKING, provider = name);
                let mut s = Step::new(
                    "ab-running",
                    tr!(lang, ask_brain::TITLE_PROVIDER, provider = name),
                    label.clone(),
                    Expect::Progress { label },
                );
                s.cancellable = true;
                s.body = vec![self.thread_node(self.running_question())];
                s
            }
            At::Answer => {
                let mut s = Step::new(
                    "ab-answer",
                    name.clone(),
                    tr!(lang, ask_brain::HERE_IS, provider = name),
                    Expect::Choice {
                        options: vec![
                            Opt::new("follow-up", tr!(lang, ask_brain::FOLLOW_UP))
                                .icon("pencil")
                                .said(lang, cs_lang::lex::ask_brain::FOLLOW_UP),
                            Opt::new("close", tr!(lang, ask_brain::CLOSE))
                                .icon("close")
                                .said(lang, cs_lang::lex::ask_brain::CLOSE),
                        ],
                    },
                );
                s.body = vec![self.thread_node(None)];
                s.can_back = false;
                s.can_cancel = false;
                if self.dropped && self.notice.is_none() {
                    s.notice = Some(tr!(lang, ask_brain::EARLIER_DROPPED));
                }
                s
            }
            At::FollowUp => {
                let mut s = Step::new(
                    "ab-follow-up",
                    name.clone(),
                    tr!(lang, params::ask::QUESTION),
                    Expect::Text {
                        label: tr!(lang, ask_brain::FOLLOW_UP_LABEL),
                        value: self.question.clone().unwrap_or_default(),
                    },
                );
                s.body = vec![self.thread_node(None)];
                s.focus = 1;
                s.dictation = true;
                s
            }
        };
        if let Some(n) = &self.notice {
            s.notice = Some(n.clone());
        }
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        self.notice = None;
        match (self.at, input) {
            (At::Brain, Input::Choice(id)) => {
                let c = self
                    .brain_of(&id)
                    .ok_or_else(|| mt!(workflows::ask_brain::CHOOSE))?;
                self.set_brain(c)?;
            }
            (At::Brain, Input::Text(t)) => {
                let c = self
                    .brain_of(cs_lang::trim_heard(&t))
                    .ok_or_else(|| mt!(workflows::ask_brain::CHOOSE))?;
                self.set_brain(c)?;
            }
            (At::Question | At::FollowUp, Input::Text(t)) => self.set_question(&t)?,
            (At::Answer, Input::Choice(c)) if c == "follow-up" => {
                self.at = At::FollowUp;
                return Ok(Next::Show);
            }
            (At::Answer, Input::Choice(c)) if c == "close" => {
                // Nothing of the answers: they are another provider's words,
                // not for the assistant's model.
                return Ok(Next::Done(json!({
                    "brain": self.brain.as_ref().map(|b| b.provider.clone()),
                    "exchanges": self.thread.len(),
                })));
            }
            _ => return Err(mt!(workflows::ask_brain::CHOOSE)),
        }
        self.advance();
        Ok(Next::Show)
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        let (Some(brain), Some(question)) = (self.brain.clone(), self.question.clone()) else {
            self.advance();
            return Next::Show;
        };
        log::info!(
            "ask_brain: one request to {} ({} earlier exchanges)",
            brain.provider,
            self.thread.len()
        );
        match self
            .host
            .ask(&brain, &self.thread, &question, &ctx.stop)
            .await
        {
            Ok(a) => {
                let (text, was_cut) = cut(&a.text, MAX_ANSWER_BYTES);
                let mut answer = text.to_string();
                if was_cut {
                    answer.push_str("\n\n");
                    answer.push_str(&tr!(self.lang, ask_brain::CUT));
                }
                self.thread.push(Exchange { question, answer });
                if bound(&mut self.thread) {
                    self.dropped = true;
                }
                self.model = a.model;
                self.question = None;
                self.at = At::Answer;
            }
            Err(e) => {
                log::info!("ask_brain: no answer from {}", brain.provider);
                self.notice = Some(match e {
                    AskError::Cancelled => tr!(self.lang, ask_brain::CANCELLED),
                    AskError::Failed(cause) => tr!(
                        self.lang,
                        ask_brain::FAILED,
                        provider = self.name(),
                        cause = cause
                    ),
                });
                // The question stays in its field, to send again or change.
                self.at = if self.thread.is_empty() {
                    At::Question
                } else {
                    At::FollowUp
                };
            }
        }
        Next::Show
    }

    fn back(&mut self) -> bool {
        self.notice = None;
        match self.at {
            At::Question if !self.brain_given => {
                self.brain = None;
                self.at = At::Brain;
                true
            }
            At::FollowUp => {
                self.question = None;
                self.at = At::Answer;
                true
            }
            _ => false,
        }
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}

    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        self.notice = None;
        let applied = self.apply(values);
        if applied.is_empty() {
            // Nothing usable: the step stays as it was, with why.
            return Err(self
                .notice
                .take()
                .unwrap_or_else(|| mt!(workflows::run::TAKES_NO_VALUES)));
        }
        Ok(applied)
    }

    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        let a = read(self.lang, text)?;
        let mut m = Map::new();
        m.insert("brain".into(), a.provider.into());
        if let Some(q) = a.question {
            m.insert("question".into(), q.into());
        }
        Some(m)
    }

    fn slots(&self) -> Value {
        // The AI only: the question and the answers are the user's and the
        // other provider's words, shown on the page.
        json!({
            "brain": self.brain.as_ref().map(|b| b.provider.clone()),
            "exchanges": self.thread.len(),
        })
    }
}

// ---------------------------------------------------------------- tests' host

/// A host answering from a script (tests).
#[derive(Default)]
pub struct FakeAsk {
    /// Answers given in order (`Err` for a failure); when empty, an echo.
    pub script: std::sync::Mutex<std::collections::VecDeque<Result<Answer, AskError>>>,
    /// (provider, earlier exchanges, question) of every request.
    pub asked: std::sync::Mutex<Vec<(String, usize, String)>>,
    /// Waits for the stop instead of answering.
    pub hang: std::sync::atomic::AtomicBool,
}

#[async_trait]
impl AskHost for FakeAsk {
    async fn ask(
        &self,
        choice: &BrainChoice,
        thread: &[Exchange],
        question: &str,
        stop: &CancellationToken,
    ) -> Result<Answer, AskError> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).push((
            choice.provider.clone(),
            thread.len(),
            question.to_string(),
        ));
        if self.hang.load(std::sync::atomic::Ordering::SeqCst) {
            stop.cancelled().await;
            return Err(AskError::Cancelled);
        }
        let next = self
            .script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        next.unwrap_or_else(|| {
            Ok(Answer {
                text: format!("# {question}"),
                model: "m".into(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(lang: Lang, text: &str) -> Option<(&'static str, Option<String>, usize)> {
        read(lang, text).map(|a| (a.provider, a.question, a.at))
    }

    #[test]
    fn requests_read_in_code() {
        let en = Lang::English;
        assert_eq!(
            r(en, "ask ChatGPT to make me a summary of Dune"),
            Some(("openai", Some("make me a summary of Dune".into()), 0))
        );
        assert_eq!(
            r(en, "Nova, ask Claude Code: what is a monad?"),
            Some(("claude-cli", Some("what is a monad?".into()), 1))
        );
        assert_eq!(
            r(en, "ask the local model why the sky is blue"),
            Some(("local", Some("why the sky is blue".into()), 0))
        );
        assert_eq!(r(en, "ask Gemini"), Some(("google", None, 0)));
        assert_eq!(r(en, "ask Alice to call me"), None);
        assert_eq!(r(en, "what does ChatGPT cost"), None);
        let fr = Lang::French;
        assert_eq!(
            r(fr, "Demande à ChatGPT de me faire un résumé de Dune"),
            Some(("openai", Some("me faire un résumé de Dune".into()), 0))
        );
        assert_eq!(
            r(fr, "demande au modèle local pourquoi le ciel est bleu"),
            Some(("local", Some("pourquoi le ciel est bleu".into()), 0))
        );
        // English is understood in every language.
        assert_eq!(
            r(fr, "ask Gemini to translate this"),
            Some(("google", Some("translate this".into()), 0))
        );
        // Verb last.
        assert_eq!(
            r(Lang::from_code("ja"), "ChatGPTにデューンの要約を聞いて"),
            Some(("openai", Some("デューンの要約を".into()), 0))
        );
    }

    #[test]
    fn the_thread_is_bounded() {
        let e = |n: usize| Exchange {
            question: "q".into(),
            answer: "a".repeat(n),
        };
        let mut t: Vec<Exchange> = (0..MAX_EXCHANGES).map(|_| e(10)).collect();
        assert!(!bound(&mut t));
        t.push(e(10));
        assert!(bound(&mut t));
        assert_eq!(t.len(), MAX_EXCHANGES);
        let mut big = vec![e(40_000), e(30_000)];
        assert!(bound(&mut big));
        assert_eq!(big.len(), 1);
        assert_eq!(big[0].answer.len(), 30_000);
        let (s, was) = cut("ééé", 3);
        assert_eq!((s, was), ("é", true));
    }
}
