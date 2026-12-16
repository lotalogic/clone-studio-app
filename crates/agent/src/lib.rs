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

//! Clone Studio's assistant: an LLM agent that talks with the user and uses
//! Clone Studio's tools (the same eight tools as the local MCP server,
//! called in-process), answering aloud with one of the user's voices.
//!
//! - [`provider`]: the chat providers behind one trait: the managed local
//!   `llama-server` (default), Anthropic, OpenAI, and any OpenAI-compatible
//!   endpoint; model lists, effort levels, connection tests, privacy notice.
//! - [`agent`]: the loop (steps, tools, cancellation, speak-once rule).
//! - [`context`]: keeping requests inside the context window.
//! - [`prompt`]: the system prompt with the voice list, from [`lang`]: the
//!   rules (English text files) and one file per assistant language.
//! - [`speech`]: sentence-by-sentence speech of the answer.
//! - [`handsfree`]: turn-taking when the microphone stays open.
//! - [`tools`]: the tool registry (extension point for more tool boxes).
//! - [`owner_gate`]: the owner's voice only (speaker verification's
//!   decisions, the held interruption, the assistant-voice clone check).
//! - [`voice_commands`]: sleep and wake by voice, and the blocked
//!   condition, decided in code.
//! - [`web`]: the web for brains without their own (`web_search`,
//!   `web_fetch`, address checks, page text), and each turn's sources.
//! - [`cli`] and [`delegated`]: the vendors' command-line agents (Claude
//!   Code, Codex) as the brain, restricted to Clone Studio's MCP tools.
//!
//! No Tauri here: the desktop app wires it in `src-tauri/src/assistant.rs`.

pub mod agent;
pub mod answer_lang;
pub mod ask;
pub mod audio_commands;
pub mod channels;
pub mod cli;
pub mod clip_guard;
pub mod context;
pub mod continuation;
pub mod delegated;
pub mod display;
pub mod echo_check;
pub mod greeting;
pub mod guides;
pub mod handsfree;
pub mod interpreter;
pub mod lang;
pub mod message;
pub mod owner_gate;
pub mod privacy;
pub mod prompt;
pub mod provider;
pub mod speech;
pub mod timing;
pub mod tools;
pub mod voice_commands;
pub mod web;
pub mod worker;

pub use agent::{
    Agent, AgentConfig, AgentEvent, AgentState, EventSink, SpeechPlan, ToolRecord, TurnAppState,
    TurnError, TurnInput, TurnOutcome, TurnReport, TurnTimings, WARM_PLACEHOLDER,
};
pub use delegated::{DelegatedBrain, McpAccess, TurnBridge, run_delegated_turn};
pub use lang::{Say, say};
pub use message::{
    APP_STATE_CLOSE, APP_STATE_OPEN, Conversation, Message, RawTurn, ToolCall, format_app_state,
    render_user_text, strip_app_state_tags,
};
pub use prompt::{
    BrainBrief, PageBrief, PromptLanguage, VoiceBrief, WebAccess, brain_prompt, owner_prompt,
    page_prompt, stage_prompt, system_prompt, system_prompt_named, web_prompt,
};
pub use provider::{
    ChatProvider, ProviderConfig, ProviderError, ProviderEvent, ProviderKind, WarmReport,
    build_provider,
};
pub use speech::{Heard, Speaker, SpeechHandle, SpeechStats, Utterance};
pub use timing::{TimelineSummary, TurnTimeline};
pub use tools::{ToolBox, ToolRegistry};
pub mod volume;
