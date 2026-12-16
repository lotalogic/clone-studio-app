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

//! Chat providers: one trait, four implementations.
//!
//! | Kind | API | Where |
//! |---|---|---|
//! | `local` | OpenAI chat completions | the managed `llama-server` on 127.0.0.1 (default) |
//! | `anthropic` | Anthropic Messages | `https://api.anthropic.com` (pinned) |
//! | `openai` | OpenAI Responses | `https://api.openai.com/v1` (pinned) |
//! | `custom` | OpenAI chat completions | any base URL (https, or http on loopback) |
//!
//! Two more kinds are not chat providers but delegated agents (see
//! `crate::cli`): `claude-cli` (Claude Code) and `codex-cli` (OpenAI Codex),
//! the vendors' own command-line agents on the user's subscription login,
//! restricted to Clone Studio's MCP tools.
//!
//! Every adapter translates the neutral [`Message`]s and [`ToolSpec`]s to
//! its API and streams back text deltas and tool calls. API keys are sent
//! only to their provider's pinned host (custom: to the URL the user gave),
//! and never logged.

pub mod anthropic;
pub mod catalog;
pub mod config;
pub mod google;
pub mod http;
pub mod local;
pub mod openai_chat;
pub mod openai_responses;
pub mod recommended;
pub mod sse;

use async_trait::async_trait;
use cs_server::ToolSpec;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::message::{Message, RawTurn, ToolCall};

pub use config::{ProviderConfig, build_provider};

/// `LlmProviderKind` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Local,
    Anthropic,
    Openai,
    /// Google's Gemini API (`google.rs`).
    Google,
    Custom,
    /// Claude Code (`claude -p`), a delegated agent.
    #[serde(rename = "claude-cli")]
    ClaudeCli,
    /// OpenAI Codex (`codex exec`), a delegated agent.
    #[serde(rename = "codex-cli")]
    CodexCli,
    /// Antigravity CLI (`agy acp`), a delegated agent.
    #[serde(rename = "agy-cli")]
    AgyCli,
    /// opencode (`opencode run`), a delegated agent on the providers the
    /// user connected in it (its own sign-in or keys).
    #[serde(rename = "opencode-cli")]
    OpencodeCli,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 9] = [
        Self::Local,
        Self::Anthropic,
        Self::Openai,
        Self::Google,
        Self::Custom,
        Self::ClaudeCli,
        Self::CodexCli,
        Self::AgyCli,
        Self::OpencodeCli,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Anthropic => "anthropic",
            Self::Openai => "openai",
            Self::Google => "google",
            Self::Custom => "custom",
            Self::ClaudeCli => "claude-cli",
            Self::CodexCli => "codex-cli",
            Self::AgyCli => "agy-cli",
            Self::OpencodeCli => "opencode-cli",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Local => "Local model",
            Self::Anthropic => "Anthropic (Claude)",
            Self::Openai => "OpenAI",
            Self::Google => "Google (Gemini)",
            Self::Custom => "Custom endpoint",
            Self::ClaudeCli => "Claude Code (CLI)",
            Self::CodexCli => "Codex (CLI)",
            Self::AgyCli => "Antigravity (CLI)",
            Self::OpencodeCli => "opencode (CLI)",
        }
    }

    /// Whether the conversation leaves the machine. `custom` on a loopback
    /// URL does not, which [`config::is_loopback_url`] decides.
    pub fn is_hosted(self) -> bool {
        matches!(
            self,
            Self::Anthropic
                | Self::Openai
                | Self::Google
                | Self::ClaudeCli
                | Self::CodexCli
                | Self::AgyCli
                | Self::OpencodeCli
        )
    }

    /// How the provider is reached: what the user needs to use it. A list
    /// says it on each provider, which tells a vendor's program on a
    /// subscription from the same vendor's API with a key.
    pub fn access(self) -> cs_server::brains::Access {
        use cs_server::brains::Access;
        match self {
            Self::Local => Access::ThisComputer,
            Self::Anthropic | Self::Openai | Self::Google => Access::ApiKey,
            Self::Custom => Access::Endpoint,
            Self::ClaudeCli | Self::CodexCli | Self::AgyCli | Self::OpencodeCli => {
                Access::Subscription
            }
        }
    }

    /// A vendor CLI that runs its own agent loop (see `crate::cli`), not a
    /// chat API.
    pub fn is_cli(self) -> bool {
        matches!(
            self,
            Self::ClaudeCli | Self::CodexCli | Self::AgyCli | Self::OpencodeCli
        )
    }
}

/// One request: the system prompt, the conversation as it should be sent
/// (already fitted to the context), and the tools.
pub struct ChatRequest<'a> {
    pub system: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolSpec],
    pub max_output_tokens: u32,
    /// The provider's own web tools may be offered (setting `assistant.web`):
    /// Anthropic's web search and fetch, OpenAI's web search. Providers
    /// without any ignore it (the app gives them `web_search`/`web_fetch`
    /// in `tools` instead).
    pub web: bool,
}

/// Something worth telling the user while a request runs.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ProviderEvent {
    /// The local model had to be loaded for this request; `load_secs` is what this request waited for it.
    ModelLoaded { model: String, load_secs: f64 },
    /// A rate limit or an overload: the request is retried after `wait_secs`.
    Retrying {
        attempt: u32,
        wait_secs: f64,
        reason: String,
    },
    /// The local model was loaded although memory is tight: the machine may
    /// slow down, other apps may be pushed to swap.
    MemoryTight {
        model: String,
        needed_bytes: u64,
        available_bytes: u64,
    },
}

/// Streamed while a request runs.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// Visible text, in order.
    Text(String),
    Notice(ProviderEvent),
    /// The provider started one of its own tools (a web search on its
    /// servers): for the status, nothing to run here.
    ServerTool(String),
}

/// Why the model stopped.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "kebab-case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    /// The provider paused a long server-side tool loop (Anthropic
    /// `pause_turn`): send the conversation again, as it is, to continue.
    PauseTurn,
    /// The output limit cut the answer.
    MaxTokens,
    /// The model declined (Anthropic `refusal`, OpenAI refusal content); the
    /// detail is the provider's category or explanation, when given.
    Refusal(Option<String>),
    /// The provider's content filter removed output (OpenAI).
    ContentFilter,
    Other(String),
}

/// Tokens of one request, or summed over a turn. `UsageInfo` in api.ts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Input tokens served from the provider's prompt cache, when reported.
    pub cached_input_tokens: Option<u64>,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cached_input_tokens = match (self.cached_input_tokens, other.cached_input_tokens) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
        };
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub stop: StopReason,
    pub usage: Option<Usage>,
    /// What to replay to the same provider and model (see [`RawTurn`]).
    pub raw: Option<RawTurn>,
    /// From sending the request to the first visible token or tool call.
    pub first_token_secs: Option<f64>,
    /// Seconds spent loading a local model for this request.
    pub load_secs: Option<f64>,
    /// Web pages the provider's own web tools used (cited, read, found).
    pub sources: crate::web::SourceSet,
}

/// A failure, typed so the UI can explain it (`AssistantError.kind` in
/// api.ts is [`ProviderError::kind`]). Messages are English.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProviderError {
    /// No key, no model, or a bad URL: the settings must be completed.
    #[error("{0}")]
    NotConfigured(String),
    #[error("The API key was refused: {0}")]
    Auth(String),
    #[error("Access denied: {0}")]
    PermissionDenied(String),
    #[error("Model not found or not available to this account: {0}")]
    ModelNotFound(String),
    /// The model rejects this effort level (or effort altogether).
    #[error(
        "The model {model} does not accept the effort level \"{effort}\". Choose another level. ({detail})"
    )]
    UnsupportedEffort {
        effort: String,
        model: String,
        detail: String,
    },
    #[error("The request was refused: {0}")]
    InvalidRequest(String),
    #[error("Rate limit reached, try again in a moment. ({message})")]
    RateLimited {
        message: String,
        retry_after_secs: Option<f64>,
    },
    /// Credits, spend limit or quota: retrying does not help.
    #[error("The account has no credit or reached its spending limit: {0}")]
    QuotaExceeded(String),
    #[error("The service is overloaded, try again later. ({0})")]
    Overloaded(String),
    #[error("The service failed: {0}")]
    Server(String),
    #[error("Could not reach the service: {0}")]
    Network(String),
    #[error("No answer in time: {0}")]
    Timeout(String),
    /// The connection broke after the answer had started.
    #[error("The answer was cut off: {0}")]
    Interrupted(String),
    #[error("Cancelled.")]
    Cancelled,
    /// The local model could not be used (not installed, failed to start).
    #[error("{0}")]
    Local(String),
    /// The local model was not loaded: it would not fit in memory now.
    #[error(
        "Not enough free memory to load the local model ({}). Close some apps, or use a hosted model.",
        .0.describe()
    )]
    InsufficientMemory(cs_engine::MemoryShortfall),
    #[error("Unexpected answer from the service: {0}")]
    Protocol(String),
    /// A delegated agent's command-line program is not on this computer.
    #[error(
        "The {program} command was not found on this computer. Install it, or enter its full path in the assistant's settings."
    )]
    CliNotFound { program: String },
    /// The CLI is installed but not signed in to the user's account.
    #[error("{name} is not signed in. Open a terminal, run `{login}`, sign in, then try again.")]
    CliNotLoggedIn { name: String, login: String },
    /// The installed CLI is older than the flags Clone Studio relies on.
    #[error(
        "{name} {found} is too old: Clone Studio needs version {minimum} or later. Update it (`{update}`) and try again."
    )]
    CliTooOld {
        name: String,
        found: String,
        minimum: String,
        update: String,
    },
    /// The installed CLI is a version its restrictions were never verified
    /// with (newer than the tested series): it is not run.
    #[error(
        "{name} {found} was not tested with Clone Studio: only version {tested} is accepted, because its configuration changes between versions."
    )]
    CliUntested {
        name: String,
        found: String,
        tested: String,
    },
    /// The CLI tried to do something outside Clone Studio's tools; the run
    /// was stopped.
    #[error("The answer was stopped for safety: {0}")]
    CliUnsafe(String),
}

impl ProviderError {
    /// `AssistantErrorKind` in api.ts.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NotConfigured(_) => "not-configured",
            Self::Auth(_) => "auth",
            Self::PermissionDenied(_) => "permission-denied",
            Self::ModelNotFound(_) => "model-not-found",
            Self::UnsupportedEffort { .. } => "unsupported-effort",
            Self::InvalidRequest(_) => "invalid-request",
            Self::RateLimited { .. } => "rate-limited",
            Self::QuotaExceeded(_) => "quota-exceeded",
            Self::Overloaded(_) => "overloaded",
            Self::Server(_) => "server",
            Self::Network(_) => "network",
            Self::Timeout(_) => "timeout",
            Self::Interrupted(_) => "interrupted",
            Self::Cancelled => "cancelled",
            Self::Local(_) => "local-model",
            Self::InsufficientMemory(_) => "insufficient-memory",
            Self::Protocol(_) => "protocol",
            Self::CliNotFound { .. } => "cli-not-found",
            Self::CliNotLoggedIn { .. } => "cli-not-logged-in",
            Self::CliTooOld { .. } => "cli-too-old",
            Self::CliUntested { .. } => "cli-untested",
            Self::CliUnsafe(_) => "cli-unsafe",
        }
    }

    /// The memory figures of an `insufficient-memory` error.
    pub fn memory(&self) -> Option<&cs_engine::MemoryShortfall> {
        match self {
            Self::InsufficientMemory(s) => Some(s),
            _ => None,
        }
    }

    /// Worth retrying the same request, before any output was received.
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::RateLimited { .. } | Self::Overloaded(_) | Self::Server(_) | Self::Network(_)
        )
    }
}

/// A chat-completion API with tools and streaming.
#[async_trait]
pub trait ChatProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    /// The model id requests use.
    fn model(&self) -> &str;
    /// Tokens of context the agent may fill (prompt + history + tools),
    /// before leaving room for the answer.
    fn context_tokens(&self) -> u32;
    /// The model reads images given with the user's words (a paste).
    fn sees_images(&self) -> bool {
        false
    }
    /// Sends one request and streams it. `on_event` gets text deltas as they
    /// arrive; tool calls come complete in the response. Honours `cancel`
    /// at any point (the connection is dropped, which stops generation).
    async fn complete(
        &self,
        request: &ChatRequest<'_>,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError>;

    /// Reads `request`'s prompt into the provider's prompt cache without
    /// answering (one token at most), so the next request with the same
    /// prefix starts at once. Only a provider whose cache is ours to fill
    /// does anything (the local `llama-server`); the others return
    /// `Ok(None)`, sending nothing.
    async fn warm(
        &self,
        _request: &ChatRequest<'_>,
        _cancel: &CancellationToken,
    ) -> Result<Option<WarmReport>, ProviderError> {
        Ok(None)
    }
}

/// What a prompt-cache warm-up did ([`ChatProvider::warm`]).
#[derive(Debug, Clone, PartialEq)]
pub struct WarmReport {
    /// Seconds spent loading the model first, if it had to.
    pub load_secs: Option<f64>,
    /// Seconds of the request itself (the prompt read, one token).
    pub request_secs: f64,
    pub usage: Option<Usage>,
}

#[cfg(test)]
mod tests {
    use super::ProviderKind;

    /// A provider added here without an icon of its own in
    /// `cs_server::brains::icon` would show the neutral mark everywhere.
    #[test]
    fn every_provider_kind_has_an_icon_of_its_own() {
        for kind in ProviderKind::ALL {
            let icon = cs_server::brains::icon(kind.as_str());
            assert_ne!(icon, "brain", "{}", kind.as_str());
            assert!(cs_server::stage::scene::ICONS.contains(&icon), "{icon}");
        }
    }
}
