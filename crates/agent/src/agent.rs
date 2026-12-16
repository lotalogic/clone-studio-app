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

//! The agent loop: one user turn = up to [`AgentConfig::max_steps`] model
//! requests, with tool calls run between them.
//!
//! **Speak-once rule.** The app reads the assistant's text aloud with the
//! assistant voice, as it streams. The `speak` tool is for "say X (with
//! voice Y)" requests. Once a `speak` call has succeeded in a turn, the rest
//! of that turn's text is shown but not read (it is a confirmation such as
//! "C'est fait."), so nothing is said twice. Text streamed before that call
//! (a short preamble) is read. Before running `speak`, `stop_speaking` or
//! `listen`, the loop waits for the assistant's own speech to finish, so
//! they do not cut it and `listen` does not record it.
//!
//! **Malformed calls** (unknown tool, arguments that are not a JSON object):
//! the model is told once, in the tool result, and may try again; a second
//! malformed call in the same turn ends the turn with a fixed answer.
//! Argument errors the tools themselves report (missing field, bad value)
//! are ordinary tool errors.
//!
//! **Cancellation** at any point: the request is dropped (which stops
//! generation), a running tool's future is dropped and `stop_speaking` is
//! called (it stops what this assistant's `speak` started), speech stops.
//! The conversation keeps what was completed: calls without a result get a
//! "cancelled" result so the next request is well formed. When the answer
//! was being read aloud, the history keeps only what was actually said
//! before the cut, marked as interrupted ([`INTERRUPTED_MARK`]): the user
//! did not hear the rest, and the model must not believe they did.

use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use crate::context;
use crate::message::{Conversation, Message, ToolCall};
use crate::prompt::{Canned, PromptLanguage, canned};
use crate::provider::{
    ChatProvider, ChatRequest, ProviderError, ProviderEvent, StopReason, StreamEvent, Usage,
};
use crate::speech::{SentenceSplitter, Speaker, SpeechQueue, SpeechStats};
use crate::tools::{ToolRegistry, cut, describe_call};
use cs_server::ToolSpec;

#[derive(Debug, Clone)]
pub struct AgentConfig {
    pub max_steps: u32,
    /// Output tokens reserved per request.
    pub max_output_tokens: u32,
    /// Longest wait for one tool call.
    pub tool_timeout: Duration,
    /// Longest wait for a tool that waits for the user
    /// (`cs_server::LONG_TOOLS`: `ui_ask`, `workflow_answer`); they bound
    /// their own waits.
    pub long_tool_timeout: Duration,
    /// Longest wait for one model request (loading the model included).
    pub request_timeout: Duration,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            max_steps: 8,
            max_output_tokens: 1024,
            // `speak` with OmniVoice after a model swap can take a while.
            tool_timeout: Duration::from_secs(300),
            long_tool_timeout: Duration::from_secs(30 * 60),
            request_timeout: Duration::from_secs(600),
        }
    }
}

impl AgentConfig {
    /// The timeout of tool `name`.
    pub fn timeout_for(&self, name: &str) -> Duration {
        if cs_server::LONG_TOOLS.contains(&name) {
            self.long_tool_timeout
        } else {
            self.tool_timeout
        }
    }
}

/// How the turn's answer is spoken; `None` in [`TurnInput::speech`] = text
/// only.
#[derive(Clone)]
pub struct SpeechPlan {
    pub speaker: Arc<dyn Speaker>,
    pub voice_id: String,
    /// Speak sentence by sentence as the text streams (fast voices), or the
    /// whole answer at the end (a voice that needs the LLM unloaded).
    pub stream_sentences: bool,
    /// Someone can see the stage: once a tool showed content there, the
    /// rest of the turn is not read (`display`), but a short first
    /// sentence. False: nobody sees it, reading is the only delivery.
    pub display_mutes: bool,
}

/// Compact host-state snapshot to attach to a turn's user message when the
/// state is new, changed, has pending journal entries, or was evicted by
/// context fitting (`cs_server::state_snapshot::AppStateSnapshot`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnAppState {
    /// Compact JSON payload wrapped in `<app_state>...</app_state>` when sent.
    pub json: String,
    /// Deterministic hash of the steady state (excluding `changed`).
    pub hash: u64,
    /// True when the snapshot carries non-empty `changed` entries.
    pub has_changes: bool,
}

impl TurnAppState {
    pub fn from_snapshot(snapshot: &cs_server::AppStateSnapshot) -> Self {
        Self {
            json: snapshot.to_compact_json(),
            hash: snapshot.state_hash(),
            has_changes: snapshot.has_changes(),
        }
    }
}

pub struct TurnInput {
    pub user_text: String,
    pub system_prompt: String,
    pub language: PromptLanguage,
    pub speech: Option<SpeechPlan>,
    /// The brain's own web tools are allowed (setting `assistant.web`):
    /// the provider's server-side tools (`ChatRequest::web`), a CLI's own.
    /// The app-side tools for the other brains are a tool box the host adds.
    pub web: bool,
    /// Images given with the words (a paste on the stage), for a brain that
    /// sees them; usually none.
    pub images: Vec<crate::message::ImagePart>,
    /// Current app state snapshot, attached before the user's words when
    /// first turn, state changed, journal non-empty, or evicted from context.
    pub app_state: Option<TurnAppState>,
}

/// `AssistantAgentState` in api.ts (the agent part of the status).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentState {
    Thinking,
    CallingTool,
    Speaking,
}

/// Streamed during a turn.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum AgentEvent {
    Status {
        state: AgentState,
        /// The tool being called, for `calling-tool`.
        tool: Option<String>,
    },
    /// Assistant text, in order (all steps of the turn).
    Delta {
        text: String,
    },
    ToolStarted {
        call_id: String,
        name: String,
        /// One line for people, e.g. `speak « Bonjour » (voice b7d24e10)`.
        summary: String,
    },
    ToolFinished {
        call_id: String,
        name: String,
        ok: bool,
        /// The tool's one-line result (or error).
        result: String,
    },
    Provider(ProviderEvent),
    /// Speech of the assistant's text started or stopped.
    Speaking {
        on: bool,
    },
}

/// `AssistantTurnOutcome` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TurnOutcome {
    Complete,
    Cancelled,
    Error,
    StepLimit,
    Malformed,
    Refused,
}

/// A tool call of the turn, for the history. `AssistantToolCall` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRecord {
    pub call_id: String,
    pub name: String,
    pub summary: String,
    pub ok: bool,
    pub result: String,
}

/// `AssistantTimings` in api.ts (transcription is added by the host).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTimings {
    /// From the start of the turn to the first visible token.
    pub first_token_secs: Option<f64>,
    /// From the start of the turn to the end of the text.
    pub text_secs: f64,
    /// Whole turn, speech included.
    pub total_secs: f64,
    /// Time spent loading the local model during the turn.
    pub model_load_secs: f64,
    pub steps: u32,
    pub speech: Option<SpeechStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    /// `AssistantErrorKind` in api.ts.
    pub kind: String,
    pub message: String,
    /// `insufficient-memory` only: the figures, for the UI's own words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<cs_engine::MemoryShortfall>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnReport {
    pub outcome: TurnOutcome,
    /// The final text shown (possibly a fixed message, or partial when cut).
    pub answer: String,
    pub error: Option<TurnError>,
    pub tool_calls: Vec<ToolRecord>,
    /// A `speak` call succeeded (so the end of the answer was not read).
    pub spoke_with_tool: bool,
    pub usage: Option<Usage>,
    pub timings: TurnTimings,
    /// Old turns left out of the last request to fit the context.
    pub dropped_turns: usize,
    /// The web pages the turn used (cited, else read, else the top search
    /// results), for `show_sources`.
    pub sources: Vec<cs_server::WebSource>,
}

/// Ends the text of an answer cut while it was read aloud.
pub const INTERRUPTED_MARK: &str =
    "[Interrupted by the user: only the words above were said aloud.]";
/// The text of an answer cut before any of it was said aloud.
pub const INTERRUPTED_SILENT: &str = "[Interrupted by the user before anything was said aloud.]";

/// After a cancelled turn whose answer was read aloud: the assistant
/// messages whose text was meant to be spoken (`meant`, indexes into
/// `messages`) keep only what `heard` says was said, and the last of them
/// says it was interrupted. Their provider replay (`raw`) is dropped: it
/// holds the unsaid text.
pub fn keep_what_was_heard(
    messages: &mut [Message],
    meant: &[usize],
    heard: &[crate::speech::Heard],
) {
    let mut last = None;
    for &i in meant {
        let Some(Message::Assistant { text, raw, .. }) = messages.get_mut(i) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        let said: Vec<&str> = heard
            .iter()
            .filter(|h| h.tag == i as u64)
            .map(|h| h.text.as_str())
            .collect();
        *text = said.join(" ");
        *raw = None;
        last = Some(i);
    }
    if let Some(Message::Assistant { text, .. }) = last.and_then(|i| messages.get_mut(i)) {
        *text = if text.trim().is_empty() {
            INTERRUPTED_SILENT.to_string()
        } else {
            format!("{text} {INTERRUPTED_MARK}")
        };
    }
}

/// The user's words in a warm-up request: a placeholder, since only what
/// comes before it is meant to be reused.
pub const WARM_PLACEHOLDER: &str = ".";

/// Tools during which the assistant must be silent.
const QUIET_TOOLS: [&str; 3] = ["speak", "stop_speaking", "listen"];

pub struct Agent {
    pub provider: Arc<dyn ChatProvider>,
    pub tools: ToolRegistry,
    pub config: AgentConfig,
}

/// Where a turn's events go. `'static` so the speech queue can report too.
pub type EventSink = Arc<dyn Fn(AgentEvent) + Send + Sync>;

impl Agent {
    pub fn new(provider: Arc<dyn ChatProvider>, tools: ToolRegistry) -> Self {
        Self {
            provider,
            tools,
            config: AgentConfig::default(),
        }
    }

    /// The prompt's fixed part in tokens (system prompt and tool schemas,
    /// as `context` estimates them) and the room left before the answer.
    fn budget(&self, system: &str, specs: &[ToolSpec]) -> (usize, usize) {
        let schema_chars: usize = specs
            .iter()
            .map(|s| s.name.len() + s.description.len() + s.input_schema.to_string().len())
            .sum();
        let fixed_tokens = context::estimate_tokens(system.len() + schema_chars) + 64;
        let budget = (self.provider.context_tokens() as usize)
            .saturating_sub(self.config.max_output_tokens as usize);
        (fixed_tokens, budget)
    }

    /// One step's request. The turn and the warm-up both build theirs here,
    /// so the prompt they make llama-server read is the same up to the
    /// user's words (`tests/warm_up.rs`).
    fn request<'a>(
        &self,
        system: &'a str,
        messages: &'a [Message],
        specs: &'a [ToolSpec],
        web: bool,
    ) -> ChatRequest<'a> {
        ChatRequest {
            system,
            messages,
            tools: specs,
            max_output_tokens: self.config.max_output_tokens,
            web,
        }
    }

    /// Fills the provider's prompt cache with what the next turn's first
    /// request will start with: `system_prompt`, the tools and the
    /// conversation so far, followed by a placeholder for the user's words
    /// ([`WARM_PLACEHOLDER`]). Only the local provider does anything
    /// ([`ChatProvider::warm`]); nothing is added to `conv`.
    pub async fn warm_up(
        &self,
        conv: &Conversation,
        system_prompt: &str,
        web: bool,
        cancel: &CancellationToken,
    ) -> Result<Option<crate::provider::WarmReport>, ProviderError> {
        let mut messages = conv.messages.clone();
        messages.push(Message::user_with_images(WARM_PLACEHOLDER, Vec::new()));
        let specs = self.tools.specs();
        let (fixed_tokens, budget) = self.budget(system_prompt, &specs);
        let fitted = context::fit(&messages, fixed_tokens, budget);
        let req = self.request(system_prompt, &fitted.messages, &specs, web);
        self.provider.warm(&req, cancel).await
    }

    /// Runs one user turn on `conv`, streaming events. Never panics on a
    /// provider or tool failure: the report says what happened.
    pub async fn run_turn(
        &self,
        conv: &mut Conversation,
        input: TurnInput,
        emit: EventSink,
        cancel: &CancellationToken,
    ) -> TurnReport {
        let started = Instant::now();
        let images = if self.provider.sees_images() {
            input.images.clone()
        } else {
            Vec::new()
        };
        let safe_user_text = crate::message::strip_app_state_tags(input.user_text.trim());
        let text = if input.images.is_empty() || !images.is_empty() {
            safe_user_text
        } else {
            format!("{safe_user_text}\n{}", crate::message::IMAGE_NOT_SEEN)
        };
        let needs_state = input.app_state.as_ref().is_some_and(|st| {
            conv.last_state_hash != Some(st.hash)
                || st.has_changes
                || !conv.messages.iter().any(Message::has_app_state)
        });
        let initial_state = if needs_state {
            input.app_state.as_ref().map(|st| {
                log::debug!(
                    "app_state: attached to turn (has_changes={})",
                    st.has_changes
                );
                crate::message::format_app_state(&st.json)
            })
        } else {
            None
        };
        conv.messages
            .push(Message::user_with_state(text, images, initial_state));
        if needs_state && let Some(st) = &input.app_state {
            conv.last_state_hash = Some(st.hash);
        }
        let specs = self.tools.specs();
        let (fixed_tokens, budget) = self.budget(&input.system_prompt, &specs);

        let speech = input.speech.as_ref().map(|p| {
            let e = emit.clone();
            let on_speaking: Arc<dyn Fn(bool) + Send + Sync> = Arc::new(move |on| {
                e(AgentEvent::Speaking { on });
                if on {
                    e(AgentEvent::Status {
                        state: AgentState::Speaking,
                        tool: None,
                    });
                }
            });
            let q = SpeechQueue::start_with_stop(
                p.speaker.clone(),
                p.voice_id.clone(),
                on_speaking,
                cancel.child_token(),
            );
            (q, p.stream_sentences)
        });
        let mut splitter = SentenceSplitter::new();
        let mut spoke_with_tool = false;
        // The prompt of the workflow step left waiting, said at the end.
        let mut workflow_said: Option<String> = None;
        let shown = crate::display::Shown::for_turn(
            input.speech.as_ref().is_some_and(|p| p.display_mutes),
            &input.user_text,
        );

        let mut report = TurnReport {
            outcome: TurnOutcome::Complete,
            answer: String::new(),
            error: None,
            tool_calls: Vec::new(),
            spoke_with_tool: false,
            usage: None,
            timings: TurnTimings::default(),
            dropped_turns: 0,
            sources: Vec::new(),
        };
        let mut sources = crate::web::SourceSet::default();
        // The previous request paused (`pause_turn`): its text and this
        // one's are one answer.
        let mut paused = false;
        let mut usage = Usage::default();
        let mut got_usage = false;
        let mut malformed = 0u32;
        // The last non-empty text of a step: the answer.
        let mut answer = String::new();
        // A fixed answer the app added (step limit, malformed, refusal).
        let mut fixed: Option<String> = None;
        // The message holding `answer`, and those whose text is read aloud.
        let mut answer_msg: Option<usize> = None;
        let mut meant: Vec<usize> = Vec::new();

        let mut step = 0u32;
        loop {
            if step >= self.config.max_steps {
                report.outcome = TurnOutcome::StepLimit;
                fixed = Some(canned(input.language, Canned::StepLimit));
                break;
            }
            step += 1;
            report.timings.steps = step;
            emit(AgentEvent::Status {
                state: AgentState::Thinking,
                tool: None,
            });
            // The index this step's assistant message will have: the tag of
            // the sentences it speaks.
            let step_msg = conv.messages.len();
            let mut fitted = context::fit(&conv.messages, fixed_tokens, budget);
            if let Some(st) = &input.app_state
                && !fitted.messages.iter().any(Message::has_app_state)
            {
                let cur = conv.current_turn_start();
                if let Some(Message::User { app_state, .. }) = conv.messages.get_mut(cur) {
                    log::debug!("app_state: re-attached after context fitting dropped prior state");
                    *app_state = Some(crate::message::format_app_state(&st.json));
                    conv.last_state_hash = Some(st.hash);
                }
                fitted = context::fit(&conv.messages, fixed_tokens, budget);
            }
            report.dropped_turns = fitted.dropped_turns;
            let req = self.request(&input.system_prompt, &fitted.messages, &specs, input.web);
            let stream_speech = speech
                .as_ref()
                .filter(|(_, streaming)| *streaming && !spoke_with_tool)
                .map(|(q, _)| q);
            if stream_speech.is_some() {
                meant.push(step_msg);
            }
            let state = std::sync::Mutex::new((String::new(), None::<f64>, &mut splitter));
            // A provider-side tool (a web search) is running: the status
            // says so until the text resumes.
            let in_server_tool = std::sync::atomic::AtomicBool::new(false);
            let on_event = |ev: StreamEvent| match ev {
                StreamEvent::ServerTool(name) => {
                    in_server_tool.store(true, std::sync::atomic::Ordering::SeqCst);
                    emit(AgentEvent::Status {
                        state: AgentState::CallingTool,
                        tool: Some(name),
                    });
                }
                StreamEvent::Text(t) => {
                    if in_server_tool.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        emit(AgentEvent::Status {
                            state: AgentState::Thinking,
                            tool: None,
                        });
                    }
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    st.1.get_or_insert_with(|| started.elapsed().as_secs_f64());
                    st.0.push_str(&t);
                    if let Some(q) = stream_speech {
                        for s in st.2.push(&t) {
                            if let Some(s) = shown.keep(&s) {
                                q.say_tagged(&s, step_msg as u64);
                            }
                        }
                    }
                    drop(st);
                    emit(AgentEvent::Delta { text: t });
                }
                StreamEvent::Notice(n) => emit(AgentEvent::Provider(n)),
            };
            crate::timing::mark(|t| t.request(Instant::now()));
            let call = self.provider.complete(&req, &on_event, cancel);
            let result = match tokio::time::timeout(self.config.request_timeout, call).await {
                Ok(r) => r,
                Err(_) => Err(ProviderError::Timeout(cs_lang::mt!(
                    agent::NO_ANSWER_WITHIN,
                    secs = self.config.request_timeout.as_secs()
                ))),
            };
            let (streamed, first, _) = state.into_inner().unwrap_or_else(|e| e.into_inner());
            if report.timings.first_token_secs.is_none() {
                report.timings.first_token_secs = first;
            }
            let resp = match result {
                Ok(r) => r,
                Err(e) => {
                    // Keep what was said before the failure.
                    if !streamed.trim().is_empty() {
                        conv.messages.push(Message::Assistant {
                            text: streamed.clone(),
                            tool_calls: vec![],
                            raw: None,
                        });
                        answer = streamed;
                        answer_msg = Some(step_msg);
                    }
                    if matches!(e, ProviderError::Cancelled) || cancel.is_cancelled() {
                        report.outcome = TurnOutcome::Cancelled;
                    } else {
                        report.outcome = TurnOutcome::Error;
                        report.error = Some(TurnError {
                            kind: e.kind().into(),
                            message: e.to_string(),
                            memory: e.memory().cloned(),
                        });
                    }
                    break;
                }
            };
            if let Some(u) = &resp.usage {
                usage.add(u);
                got_usage = true;
            }
            if let Some(s) = resp.load_secs {
                report.timings.model_load_secs += s;
            }
            sources.merge(resp.sources.clone());
            let text = resp.text.clone();
            // A provider that returned text without streaming it (rare).
            if streamed.is_empty() && !text.is_empty() {
                emit(AgentEvent::Delta { text: text.clone() });
                if let Some((q, true)) = speech.as_ref().filter(|_| !spoke_with_tool) {
                    for s in splitter.push(&text) {
                        if let Some(s) = shown.keep(&s) {
                            q.say_tagged(&s, step_msg as u64);
                        }
                    }
                }
            }
            if !text.trim().is_empty() {
                answer = if paused {
                    format!("{answer}{text}")
                } else {
                    text.clone()
                };
                answer_msg = Some(step_msg);
            }
            paused = resp.stop == StopReason::PauseTurn;

            if let StopReason::Refusal(detail) = &resp.stop {
                conv.messages.push(Message::Assistant {
                    text: text.clone(),
                    tool_calls: vec![],
                    raw: resp.raw.clone(),
                });
                report.outcome = TurnOutcome::Refused;
                if text.trim().is_empty() {
                    fixed = Some(canned(input.language, Canned::Refused));
                }
                report.error = Some(TurnError {
                    kind: "refusal".into(),
                    message: detail
                        .clone()
                        .unwrap_or_else(|| cs_lang::mt!(agent::DECLINED)),
                    memory: None,
                });
                break;
            }

            if resp.tool_calls.is_empty() && paused {
                // Sent again as it is: the provider resumes its own tools.
                conv.messages.push(Message::Assistant {
                    text,
                    tool_calls: vec![],
                    raw: resp.raw,
                });
                continue;
            }
            if resp.tool_calls.is_empty() {
                conv.messages.push(Message::Assistant {
                    text,
                    tool_calls: vec![],
                    raw: resp.raw,
                });
                if resp.stop == StopReason::MaxTokens {
                    report.error = Some(TurnError {
                        kind: "max-tokens".into(),
                        message: cs_lang::mt!(agent::MAX_TOKENS),
                        memory: None,
                    });
                }
                break;
            }

            // Tool calls: validate, record, run in order.
            let calls = resp.tool_calls.clone();
            conv.messages.push(Message::Assistant {
                text,
                tool_calls: calls.clone(),
                raw: resp.raw,
            });
            let mut any_malformed = false;
            let mut cancelled_at: Option<usize> = None;
            for (i, c) in calls.iter().enumerate() {
                if cancel.is_cancelled() {
                    cancelled_at = Some(i);
                    break;
                }
                let parsed = parse_args(c, &self.tools);
                let args_value = parsed
                    .as_ref()
                    .map(|m| Value::Object(m.clone()))
                    .unwrap_or(Value::Null);
                let summary = describe_call(&c.name, &args_value);
                emit(AgentEvent::ToolStarted {
                    call_id: c.id.clone(),
                    name: c.name.clone(),
                    summary: summary.clone(),
                });
                let (content, ok, line) = match parsed {
                    Err(why) => {
                        any_malformed = true;
                        let msg = cs_lang::mt!(agent::INVALID_CALL, why = why);
                        (msg.clone(), false, msg)
                    }
                    Ok(args) => {
                        if QUIET_TOOLS.contains(&c.name.as_str())
                            && let Some((q, streaming)) = &speech
                        {
                            // Say what was streamed so far, and wait for it.
                            if *streaming
                                && !spoke_with_tool
                                && let Some(rest) = splitter.finish()
                                && let Some(rest) = shown.keep(&rest)
                            {
                                q.say_tagged(&rest, step_msg as u64);
                            }
                            tokio::select! {
                                _ = cancel.cancelled() => {}
                                _ = q.drain() => {}
                            }
                        } else if cs_server::LONG_TOOLS.contains(&c.name.as_str())
                            && let Some((q, true)) = &speech
                            && !spoke_with_tool
                            && let Some(rest) = splitter.finish()
                        {
                            // A question before `ui_ask`: said while the
                            // answer is awaited (not after it), and not
                            // waited for, so the user may answer over it.
                            // Said even after a display: the app's dialogue.
                            q.say_tagged(&rest, step_msg as u64);
                        } else if crate::display::DISPLAY_TOOLS.contains(&c.name.as_str())
                            && let Some((q, true)) = &speech
                            && !spoke_with_tool
                            && !shown.active()
                            && let Some(rest) = splitter.finish()
                        {
                            // Said before the display: not muted by it.
                            q.say_tagged(&rest, step_msg as u64);
                        }
                        emit(AgentEvent::Status {
                            state: AgentState::CallingTool,
                            tool: Some(c.name.clone()),
                        });
                        let run = self.tools.call(&c.name, args);
                        let limit = self.config.timeout_for(&c.name);
                        let out = tokio::select! {
                            _ = cancel.cancelled() => None,
                            r = tokio::time::timeout(limit, run) => Some(r),
                        };
                        match out {
                            None => {
                                cancelled_at = Some(i);
                                // Stop what this assistant's `speak` may have started.
                                let _ = self
                                    .tools
                                    .call("stop_speaking", serde_json::Map::new())
                                    .await;
                                break;
                            }
                            Some(Err(_)) => {
                                let msg = cs_lang::mt!(agent::TOOL_TIMEOUT, secs = limit.as_secs());
                                (msg.clone(), false, msg)
                            }
                            Some(Ok(None)) => {
                                any_malformed = true;
                                let msg =
                                    format!("Error (invalid_call): unknown tool {:?}.", c.name);
                                (msg.clone(), false, msg)
                            }
                            Some(Ok(Some(o))) => {
                                if c.name == "speak" && !o.is_error {
                                    spoke_with_tool = true;
                                }
                                shown.on_tool(&c.name, !o.is_error);
                                // A workflow's step: the app's own words
                                // ask it, once, when the turn ends (only the
                                // step still waiting then: a later workflow
                                // call replaces it); what was streamed before
                                // is said now; the rest of the turn is shown,
                                // not read.
                                if let Some(prompt) = workflow_prompt(&c.name, &o)
                                    && let Some((q, streaming)) = &speech
                                {
                                    if *streaming
                                        && !spoke_with_tool
                                        && let Some(rest) = splitter.finish()
                                    {
                                        q.say_tagged(&rest, step_msg as u64);
                                    }
                                    workflow_said = Some(prompt.to_string());
                                    spoke_with_tool = true;
                                }
                                if let (false, Some(v)) = (o.is_error, &o.structured) {
                                    sources.add_tool_result(&c.name, v);
                                }
                                (
                                    context::cut_tool_result(
                                        &o.text(),
                                        context::max_result_chars(&c.name),
                                    ),
                                    !o.is_error,
                                    o.summary.clone(),
                                )
                            }
                        }
                    }
                };
                let line = cut(&line, 200);
                emit(AgentEvent::ToolFinished {
                    call_id: c.id.clone(),
                    name: c.name.clone(),
                    ok,
                    result: line.clone(),
                });
                report.tool_calls.push(ToolRecord {
                    call_id: c.id.clone(),
                    name: c.name.clone(),
                    summary,
                    ok,
                    result: line,
                });
                conv.messages.push(Message::Tool {
                    call_id: c.id.clone(),
                    name: c.name.clone(),
                    content,
                    is_error: !ok,
                });
            }
            if let Some(i) = cancelled_at {
                // Calls without a result get one: the history stays valid.
                for c in &calls[i..] {
                    conv.messages.push(Message::Tool {
                        call_id: c.id.clone(),
                        name: c.name.clone(),
                        content: cs_lang::mt!(agent::CANCELLED),
                        is_error: true,
                    });
                }
                report.outcome = TurnOutcome::Cancelled;
                break;
            }
            if any_malformed {
                malformed += 1;
                if malformed >= 2 {
                    report.outcome = TurnOutcome::Malformed;
                    fixed = Some(canned(input.language, Canned::Malformed));
                    break;
                }
            }
        }
        if let Some(msg) = fixed.as_deref() {
            emit(AgentEvent::Delta {
                text: format!("{}{msg}", if answer.is_empty() { "" } else { "\n" }),
            });
            answer_msg = Some(conv.messages.len());
            conv.messages.push(Message::Assistant {
                text: msg.to_string(),
                tool_calls: vec![],
                raw: None,
            });
            answer = msg.to_string();
        }
        // The last step's message, for the rest of the streamed text.
        let last_msg = conv
            .messages
            .iter()
            .rposition(|m| matches!(m, Message::Assistant { .. }))
            .unwrap_or(0) as u64;
        report.timings.text_secs = started.elapsed().as_secs_f64();

        // Speech: the rest of the streamed text, or the whole answer for a
        // slow voice; nothing more once `speak` succeeded.
        if let Some((q, streaming)) = speech {
            let cancelled = report.outcome == TurnOutcome::Cancelled || cancel.is_cancelled();
            if !cancelled && let Some(p) = workflow_said.take() {
                q.say_tagged(&p, WORKFLOW_PROMPT_TAG);
            }
            if cancelled {
                q.stop();
            } else if !spoke_with_tool {
                if streaming {
                    if let Some(rest) = splitter.finish()
                        && let Some(rest) = shown.keep(&rest)
                    {
                        q.say_tagged(&rest, last_msg);
                    }
                    if let Some(msg) = fixed.as_deref() {
                        q.say_tagged(msg, last_msg);
                        meant.extend(answer_msg);
                    }
                } else if let Some(said) = shown.filter_text(&answer) {
                    q.say_tagged(&said, answer_msg.unwrap_or(0) as u64);
                }
            }
            // A slow voice reads the whole answer at the end (only it).
            if !streaming && !spoke_with_tool {
                meant.extend(answer_msg);
            }
            let stopper = q.stopper();
            let finish = q.finish();
            tokio::pin!(finish);
            let stats = tokio::select! {
                s = &mut finish => s,
                _ = cancel.cancelled() => {
                    report.outcome = TurnOutcome::Cancelled;
                    stopper.cancel();
                    finish.await
                }
            };
            // The queue stops with the turn (its token is a child of it): it may
            // have finished first.
            if cancel.is_cancelled() {
                report.outcome = TurnOutcome::Cancelled;
            }
            if report.outcome == TurnOutcome::Cancelled {
                meant.sort_unstable();
                meant.dedup();
                keep_what_was_heard(&mut conv.messages, &meant, &stats.heard);
            }
            report.timings.speech = Some(stats);
        }
        report.answer = answer.trim().to_string();
        report.sources = sources.finish();
        report.spoke_with_tool = spoke_with_tool;
        report.usage = got_usage.then_some(usage);
        report.timings.total_secs = started.elapsed().as_secs_f64();
        report
    }
}

/// The tag of a workflow prompt in the speech queue: no message's, so a
/// cut prompt never rewrites the history.
const WORKFLOW_PROMPT_TAG: u64 = u64::MAX;

/// What a successful workflow tool asks the turn to say (`say_now`).
pub(crate) fn workflow_prompt<'a>(name: &str, o: &'a cs_server::ToolOutput) -> Option<&'a str> {
    if o.is_error || !cs_server::WORKFLOW_TOOLS.contains(&name) {
        return None;
    }
    o.structured
        .as_ref()?
        .get("say_now")?
        .as_str()
        .filter(|s| !s.trim().is_empty())
}

/// The arguments of a call as a JSON object, or why not.
fn parse_args(
    c: &ToolCall,
    tools: &ToolRegistry,
) -> Result<serde_json::Map<String, Value>, String> {
    if !tools.has(&c.name) {
        return Err(cs_lang::mt!(
            agent::NO_SUCH_TOOL,
            name = format!("{:?}", cut(&c.name, 60))
        ));
    }
    let raw = if c.arguments.trim().is_empty() {
        "{}"
    } else {
        c.arguments.as_str()
    };
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(cs_lang::mt!(agent::NOT_AN_OBJECT)),
        Err(e) => Err(cs_lang::mt!(agent::NOT_JSON, error = e)),
    }
}
