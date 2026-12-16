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

//! Anthropic's Messages API (`POST https://api.anthropic.com/v1/messages`),
//! streamed, written against the official documentation (Streaming
//! Messages, Tool use, Effort, Errors pages of platform.claude.com, read on
//! 2026-11-20) since there is no official Rust SDK.
//!
//! - Headers: `x-api-key`, `anthropic-version: 2026-10-21` (the version that
//!   rejects sampling parameters, so none are sent).
//! - Tools: `{name, description, input_schema}`. Calls come back as
//!   `tool_use` blocks; results go back as `tool_result` blocks in the next
//!   user message, all results of one turn in one message.
//! - Effort: `output_config.effort` (`low`..`max`, per model; omitted = the
//!   model's default). `thinking` is not sent: current models think
//!   adaptively by default, and some reject an explicit `disabled`.
//! - Thinking blocks are signed and bound to the conversation prefix
//!   (system, tools, earlier messages): they are replayed unchanged within a
//!   turn (required between `tool_use` and `tool_result`), and stripped from
//!   earlier turns because the system prompt is regenerated each turn;
//!   removing a leading run of thinking blocks is allowed by the API.
//! - Web (setting `assistant.web`): the server tools `web_search` and
//!   `web_fetch` (Messages API server tools, no beta header): the
//!   `_20260209` versions (dynamic filtering) on the models that take them,
//!   the basic `web_search_20250305` / `web_fetch_20250910` otherwise
//!   ([`web_tool_types`]). They run on Anthropic's side within the same
//!   response: `server_tool_use` blocks (input streamed as
//!   `input_json_delta`), then `web_search_tool_result` /
//!   `web_fetch_tool_result` blocks, all replayed as they came; text
//!   blocks may carry `citations` (`citations_delta`). A long server loop
//!   ends with `stop_reason: "pause_turn"`: the conversation is sent again
//!   unchanged to continue it. Errors of these tools come as result blocks
//!   whose content is an object with `error_code`, not as HTTP errors.
//!   Anthropic bills each search.
//! - Stream events: `message_start`, `content_block_start`,
//!   `content_block_delta` (`text_delta`, `input_json_delta`,
//!   `thinking_delta`, `signature_delta`), `content_block_stop`,
//!   `message_delta` (`stop_reason`, `stop_details`, usage), `message_stop`,
//!   `ping`, `error`.

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::http::{self, HttpPolicy};
use super::sse::SseEvent;
use super::{
    ChatProvider, ChatRequest, ChatResponse, ProviderError, ProviderKind, StopReason, StreamEvent,
    Usage,
};
use crate::message::{Message, RawTurn, ToolCall};

pub const BASE_URL: &str = "https://api.anthropic.com";
pub const API_VERSION: &str = "2026-10-21";

/// Block types that carry reasoning, signed by the API.
fn is_thinking(block: &Value) -> bool {
    matches!(
        block.get("type").and_then(Value::as_str),
        Some("thinking" | "redacted_thinking")
    )
}

/// The `messages` array. `current_turn_start`: index in `messages` of the
/// user message that started the current turn; thinking blocks before it
/// are stripped (see the module doc), `strip_all` strips every one (the
/// documented recovery after a signature error).
/// Largest image the Messages API takes (5 MB per image).
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

/// An image block (base64; the image before the words, as the docs
/// advise), or a note when it is over the API's limit.
fn image_block(i: &crate::message::ImagePart) -> Value {
    if i.data.len() > MAX_IMAGE_BYTES {
        return json!({"type": "text", "text": "[An image was attached here, but it is larger than the 5 MB this API accepts.]"});
    }
    json!({"type": "image", "source": {"type": "base64", "media_type": i.media_type, "data": i.base64()}})
}

pub fn messages_json(
    messages: &[Message],
    model: &str,
    current_turn_start: usize,
    strip_all: bool,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut pending_results: Vec<Value> = Vec::new();
    let flush = |out: &mut Vec<Value>, pending: &mut Vec<Value>| {
        if !pending.is_empty() {
            out.push(json!({"role": "user", "content": std::mem::take(pending)}));
        }
    };
    for (i, m) in messages.iter().enumerate() {
        match m {
            Message::Tool {
                call_id,
                content,
                is_error,
                ..
            } => {
                let mut r =
                    json!({"type": "tool_result", "tool_use_id": call_id, "content": content});
                if *is_error {
                    r["is_error"] = json!(true);
                }
                pending_results.push(r);
            }
            Message::User {
                text,
                images,
                app_state,
            } => {
                flush(&mut out, &mut pending_results);
                let mut content: Vec<Value> = images.iter().map(image_block).collect();
                let rendered = crate::message::render_user_text(app_state.as_deref(), text);
                content.push(json!({"type": "text", "text": rendered}));
                out.push(json!({"role": "user", "content": content}));
            }
            Message::Assistant {
                text,
                tool_calls,
                raw,
            } => {
                flush(&mut out, &mut pending_results);
                let replay = raw.as_ref().filter(|r| {
                    r.provider == ProviderKind::Anthropic
                        && r.model == model
                        && r.content.is_array()
                });
                let mut blocks: Vec<Value> = match replay {
                    Some(r) => r.content.as_array().cloned().unwrap_or_default(),
                    None => {
                        let mut b = Vec::new();
                        if !text.is_empty() {
                            b.push(json!({"type": "text", "text": text}));
                        }
                        for c in tool_calls {
                            let input: Value = serde_json::from_str(&c.arguments)
                                .ok()
                                .filter(Value::is_object)
                                .unwrap_or_else(|| json!({}));
                            b.push(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input}));
                        }
                        b
                    }
                };
                if strip_all || i < current_turn_start {
                    blocks.retain(|b| !is_thinking(b));
                }
                // An assistant message must not be empty; a text block must
                // not end with whitespace when it is the last block.
                if blocks.is_empty() {
                    continue;
                }
                out.push(json!({"role": "assistant", "content": blocks}));
            }
        }
    }
    flush(&mut out, &mut pending_results);
    out
}

pub fn tools_json(tools: &[cs_server::ToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema}))
        .collect()
}

/// Searches and fetches allowed per request.
pub const WEB_MAX_USES: u32 = 5;
/// Tokens of a fetched page Anthropic puts in the context.
pub const WEB_FETCH_MAX_CONTENT_TOKENS: u32 = 20_000;

/// The web tool versions `model` takes: the dynamic-filtering ones on Fable
/// and Mythos, Opus 5.x and 4.6 to 4.8, Sonnet 5.x and 4.6; the basic ones
/// on older models (as Anthropic's tool documentation lists them, read on
/// 2026-11-21).
pub fn web_tool_types(model: &str) -> (&'static str, &'static str) {
    let m = model.to_ascii_lowercase();
    let current = [
        "claude-fable",
        "claude-mythos",
        "claude-opus-5",
        "claude-opus-4-8",
        "claude-opus-4-7",
        "claude-opus-4-6",
        "claude-sonnet-5",
        "claude-sonnet-4-6",
    ];
    if current.iter().any(|p| m.starts_with(p)) {
        ("web_search_20260209", "web_fetch_20260209")
    } else {
        ("web_search_20250305", "web_fetch_20250910")
    }
}

/// The two server tools.
pub fn web_tools_json(model: &str) -> [Value; 2] {
    let (search, fetch) = web_tool_types(model);
    [
        json!({"type": search, "name": "web_search", "max_uses": WEB_MAX_USES}),
        json!({"type": fetch, "name": "web_fetch", "max_uses": WEB_MAX_USES,
               "citations": {"enabled": true},
               "max_content_tokens": WEB_FETCH_MAX_CONTENT_TOKENS}),
    ]
}

pub fn body(
    model: &str,
    effort: Option<&str>,
    req: &ChatRequest<'_>,
    current_turn_start: usize,
    strip_all: bool,
) -> Value {
    let mut b = json!({
        "model": model,
        // Room for adaptive thinking as well as the spoken answer.
        "max_tokens": req.max_output_tokens.max(16_000),
        "stream": true,
        // Caches the prefix (tools, system, history) automatically.
        "cache_control": {"type": "ephemeral"},
        "system": req.system,
        "messages": messages_json(req.messages, model, current_turn_start, strip_all),
    });
    let mut tools = tools_json(req.tools);
    if req.web {
        tools.extend(web_tools_json(model));
    }
    if !tools.is_empty() {
        b["tools"] = Value::Array(tools);
    }
    if let Some(e) = effort {
        b["output_config"] = json!({"effort": e});
    }
    b
}

#[derive(Debug)]
enum Block {
    Text(String),
    ToolUse {
        id: String,
        name: String,
        json: String,
    },
    Thinking {
        thinking: String,
        signature: String,
    },
    /// A server tool call (web search or fetch): its input streams like a
    /// tool_use's.
    ServerToolUse {
        start: Value,
        json: String,
    },
    /// Anything else (redacted thinking, server tool results): kept as
    /// started.
    Other(Value),
}

/// Folds the stream into a response and the raw content to replay.
#[derive(Debug, Default)]
pub struct MessageAccumulator {
    blocks: Vec<(u64, Block)>,
    stop_reason: Option<String>,
    stop_detail: Option<String>,
    usage: Usage,
    /// Web pages cited, read and found by the server tools.
    sources: crate::web::SourceSet,
    started_server_tool: Option<String>,
    pub done: bool,
}

/// The pages of a server tool result block.
fn result_sources(block: &Value, sources: &mut crate::web::SourceSet) {
    use cs_server::WebSource;
    let content = block.get("content");
    match block.get("type").and_then(Value::as_str) {
        Some("web_search_tool_result") => {
            // A list on success; an object with `error_code` on failure.
            let hits = content
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let found = hits.iter().filter_map(|h| {
                WebSource::new(
                    h.get("url")?.as_str()?,
                    h.get("title").and_then(Value::as_str).unwrap_or(""),
                )
            });
            cs_server::web_source::merge(&mut sources.found, found);
        }
        Some("web_fetch_tool_result") => {
            let Some(c) = content
                .filter(|c| c.get("type").and_then(Value::as_str) == Some("web_fetch_result"))
            else {
                return;
            };
            if let Some(s) = c.get("url").and_then(Value::as_str).and_then(|u| {
                WebSource::new(
                    u,
                    c.pointer("/content/title")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                )
            }) {
                cs_server::web_source::merge(&mut sources.read, [s]);
            }
        }
        _ => {}
    }
}

/// A citation of a text block (web search or fetched page).
fn citation_source(c: &Value) -> Option<cs_server::WebSource> {
    cs_server::WebSource::new(
        c.get("url")?.as_str()?,
        c.get("title")
            .or_else(|| c.get("document_title"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    )
}

impl MessageAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    fn block(&mut self, index: u64) -> Option<&mut Block> {
        self.blocks
            .iter_mut()
            .find(|(i, _)| *i == index)
            .map(|(_, b)| b)
    }

    /// The server tool a `content_block_start` just began, once.
    pub fn take_server_tool(&mut self) -> Option<String> {
        self.started_server_tool.take()
    }

    /// One SSE event; returns visible text it adds.
    pub fn on_event(&mut self, ev: &SseEvent) -> Result<Option<String>, ProviderError> {
        let v: Value = serde_json::from_str(&ev.data)
            .map_err(|e| ProviderError::Protocol(format!("invalid event: {e}")))?;
        let kind = v
            .get("type")
            .and_then(Value::as_str)
            .or(ev.event.as_deref())
            .unwrap_or("");
        match kind {
            "message_start" => {
                let u = v.pointer("/message/usage");
                let get = |k: &str| u.and_then(|u| u.get(k)).and_then(Value::as_u64);
                self.usage.input_tokens = get("input_tokens").unwrap_or(0)
                    + get("cache_creation_input_tokens").unwrap_or(0)
                    + get("cache_read_input_tokens").unwrap_or(0);
                self.usage.cached_input_tokens = get("cache_read_input_tokens");
                self.usage.output_tokens = get("output_tokens").unwrap_or(0);
            }
            "content_block_start" => {
                let index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
                let cb = v.get("content_block").cloned().unwrap_or(Value::Null);
                let s = |k: &str| cb.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                let block = match cb.get("type").and_then(Value::as_str) {
                    Some("text") => Block::Text(s("text")),
                    Some("tool_use") => Block::ToolUse {
                        id: s("id"),
                        name: s("name"),
                        json: String::new(),
                    },
                    Some("thinking") => Block::Thinking {
                        thinking: s("thinking"),
                        signature: s("signature"),
                    },
                    Some("server_tool_use") => {
                        self.started_server_tool = Some(s("name"));
                        Block::ServerToolUse {
                            start: cb,
                            json: String::new(),
                        }
                    }
                    _ => {
                        result_sources(&cb, &mut self.sources);
                        Block::Other(cb)
                    }
                };
                self.blocks.push((index, block));
            }
            "content_block_delta" => {
                let index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
                let d = v.get("delta").cloned().unwrap_or(Value::Null);
                let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                match (d.get("type").and_then(Value::as_str), self.block(index)) {
                    (Some("text_delta"), Some(Block::Text(t))) => {
                        let piece = s("text");
                        t.push_str(&piece);
                        return Ok((!piece.is_empty()).then_some(piece));
                    }
                    (Some("input_json_delta"), Some(Block::ToolUse { json, .. }))
                    | (Some("input_json_delta"), Some(Block::ServerToolUse { json, .. })) => {
                        json.push_str(&s("partial_json"))
                    }
                    (Some("citations_delta"), Some(Block::Text(_))) => {
                        if let Some(src) = d.get("citation").and_then(citation_source) {
                            cs_server::web_source::merge(&mut self.sources.cited, [src]);
                        }
                    }
                    (Some("thinking_delta"), Some(Block::Thinking { thinking, .. })) => {
                        thinking.push_str(&s("thinking"))
                    }
                    (Some("signature_delta"), Some(Block::Thinking { signature, .. })) => {
                        signature.push_str(&s("signature"))
                    }
                    _ => {} // unknown delta types are ignored, as documented
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(r.to_string());
                }
                let details = v.pointer("/delta/stop_details").filter(|d| !d.is_null());
                if let Some(d) = details {
                    self.stop_detail = d
                        .get("explanation")
                        .and_then(Value::as_str)
                        .or_else(|| d.get("category").and_then(Value::as_str))
                        .map(String::from);
                }
                if let Some(o) = v.pointer("/usage/output_tokens").and_then(Value::as_u64) {
                    self.usage.output_tokens = o;
                }
            }
            "message_stop" => self.done = true,
            "error" => {
                let b = http::parse_error_body(ev.data.as_bytes());
                let status = match b.kind.as_deref() {
                    Some("overloaded_error") => 529,
                    Some("rate_limit_error") => 429,
                    Some("api_error") => 500,
                    Some("invalid_request_error") => 400,
                    Some("authentication_error") => 401,
                    _ => 500,
                };
                return Err(http::classify(status, None, &b));
            }
            _ => {} // ping, content_block_stop, future events
        }
        Ok(None)
    }

    pub fn finish(self, model: &str) -> Result<ChatResponse, ProviderError> {
        let mut text = String::new();
        let mut tool_calls = Vec::new();
        let mut raw = Vec::new();
        for (_, b) in self.blocks {
            match b {
                Block::Text(t) => {
                    text.push_str(&t);
                    raw.push(json!({"type": "text", "text": t}));
                }
                Block::ToolUse { id, name, json } => {
                    let args = if json.trim().is_empty() {
                        "{}".to_string()
                    } else {
                        json
                    };
                    // The raw block needs the parsed input; a call whose
                    // input does not parse is replayed with {} (the loop
                    // reports the bad arguments to the model anyway).
                    let input: Value = serde_json::from_str(&args)
                        .ok()
                        .filter(Value::is_object)
                        .unwrap_or_else(|| json!({}));
                    raw.push(json!({"type": "tool_use", "id": id, "name": name, "input": input}));
                    tool_calls.push(ToolCall {
                        id,
                        name,
                        arguments: args,
                    });
                }
                Block::Thinking {
                    thinking,
                    signature,
                } => raw.push(
                    json!({"type": "thinking", "thinking": thinking, "signature": signature}),
                ),
                Block::ServerToolUse { mut start, json } => {
                    if !json.trim().is_empty()
                        && let Ok(input) = serde_json::from_str::<Value>(&json)
                    {
                        start["input"] = input;
                    }
                    raw.push(start)
                }
                Block::Other(v) => raw.push(v),
            }
        }
        let stop = match self.stop_reason.as_deref() {
            Some("end_turn") | Some("stop_sequence") => StopReason::EndTurn,
            Some("tool_use") => StopReason::ToolUse,
            Some("pause_turn") => StopReason::PauseTurn,
            Some("max_tokens") => StopReason::MaxTokens,
            Some("refusal") => StopReason::Refusal(self.stop_detail),
            Some(other) => StopReason::Other(other.to_string()),
            None if !self.done => {
                return Err(ProviderError::Interrupted(
                    "the stream ended before the message was complete".into(),
                ));
            }
            None => StopReason::EndTurn,
        };
        Ok(ChatResponse {
            text,
            tool_calls,
            stop,
            usage: Some(self.usage),
            raw: Some(RawTurn {
                provider: ProviderKind::Anthropic,
                model: model.to_string(),
                content: Value::Array(raw),
            }),
            first_token_secs: None,
            load_secs: None,
            sources: self.sources,
        })
    }
}

/// Maps an Anthropic error answer, recognising effort problems.
pub fn classify(status: u16, retry_after: Option<f64>, body: &[u8]) -> ProviderError {
    http::classify(status, retry_after, &http::parse_error_body(body))
}

fn effort_error(e: ProviderError, effort: Option<&str>, model: &str) -> ProviderError {
    match (e, effort) {
        (ProviderError::InvalidRequest(m), Some(effort))
            if http::mentions_effort(&http::ErrorBody {
                message: m.clone(),
                ..Default::default()
            }) =>
        {
            ProviderError::UnsupportedEffort {
                effort: effort.to_string(),
                model: model.to_string(),
                detail: m,
            }
        }
        (e, _) => e,
    }
}

fn is_signature_error(e: &ProviderError) -> bool {
    matches!(e, ProviderError::InvalidRequest(m)
        if m.contains("signature") && m.contains("thinking"))
}

pub struct AnthropicProvider {
    pub api_key: String,
    pub model: String,
    pub effort: Option<String>,
    pub base_url: String,
    pub context_tokens: u32,
    pub policy: HttpPolicy,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(api_key: String, model: String, effort: Option<String>) -> Self {
        let policy = HttpPolicy::default();
        Self {
            client: http::client(&policy, false),
            api_key,
            model,
            effort,
            base_url: BASE_URL.into(),
            // The models take far more; this bounds cost per request.
            context_tokens: 64_000,
            policy,
        }
    }

    /// Tests only: another host.
    #[doc(hidden)]
    pub fn with_base_url(mut self, base: &str) -> Self {
        self.base_url = base.trim_end_matches('/').to_string();
        self.client = http::client(&self.policy, true);
        self
    }

    pub fn request(&self, path: &str) -> reqwest::RequestBuilder {
        self.client
            .get(format!("{}{path}", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
    }

    async fn once(
        &self,
        req: &ChatRequest<'_>,
        strip_all: bool,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        let turn_start = req.messages.iter().rposition(Message::is_user).unwrap_or(0);
        let body = body(
            &self.model,
            self.effort.as_deref(),
            req,
            turn_start,
            strip_all,
        );
        let url = format!("{}/v1/messages", self.base_url);
        let make = || {
            self.client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", API_VERSION)
                .json(&body)
        };
        let (resp, sent) = http::send_with_retry(&make, &self.policy, cancel, on_event, &classify)
            .await
            .map_err(|e| effort_error(e, self.effort.as_deref(), &self.model))?;
        let mut acc = MessageAccumulator::new();
        let mut first: Option<f64> = None;
        let mut on_sse = |ev: SseEvent| -> Result<bool, ProviderError> {
            let text = acc.on_event(&ev)?;
            if let Some(name) = acc.take_server_tool() {
                on_event(StreamEvent::ServerTool(name));
            }
            if let Some(t) = text {
                first.get_or_insert_with(|| sent.elapsed().as_secs_f64());
                on_event(StreamEvent::Text(t));
            }
            Ok(acc.done)
        };
        http::read_sse(resp, &self.policy, cancel, &mut on_sse).await?;
        let mut r = acc.finish(&self.model)?;
        r.first_token_secs = first.or_else(|| Some(sent.elapsed().as_secs_f64()));
        Ok(r)
    }
}

#[async_trait]
impl ChatProvider for AnthropicProvider {
    fn sees_images(&self) -> bool {
        true
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn context_tokens(&self) -> u32 {
        self.context_tokens
    }

    async fn complete(
        &self,
        req: &ChatRequest<'_>,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        match self.once(req, false, on_event, cancel).await {
            // Documented recovery: strip every thinking block, retry once.
            Err(e) if is_signature_error(&e) => {
                log::info!("assistant: thinking blocks refused, retrying without them");
                self.once(req, true, on_event, cancel).await
            }
            r => r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(events: &[(&str, &str)]) -> Result<(ChatResponse, String), ProviderError> {
        let mut acc = MessageAccumulator::new();
        let mut text = String::new();
        for (e, d) in events {
            if let Some(t) = acc.on_event(&SseEvent {
                event: Some(e.to_string()),
                data: d.to_string(),
            })? {
                text.push_str(&t);
            }
        }
        Ok((acc.finish("claude-x")?, text))
    }

    #[test]
    fn text_tool_use_and_thinking() {
        // Shapes from the "Streaming request with tool use" and thinking
        // examples of the Streaming Messages page.
        let (r, streamed) = feed(&[
            ("message_start", r#"{"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":"claude-x","content":[],"stop_reason":null,"usage":{"input_tokens":472,"cache_read_input_tokens":400,"output_tokens":2}}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"EqQB"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":0}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#),
            ("ping", r#"{"type": "ping"}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Je "}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"regarde."}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":1}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"speak","input":{}}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":""}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"text\":"}}"#),
            ("content_block_delta", r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":" \"Bonjour\"}"}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":2}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":3,"content_block":{"type":"tool_use","id":"toolu_2","name":"list_voices","input":{}}}"#),
            ("content_block_stop", r#"{"type":"content_block_stop","index":3}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"tool_use","stop_sequence":null},"usage":{"output_tokens":89}}"#),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ])
        .unwrap();
        assert_eq!(streamed, "Je regarde.");
        assert_eq!(r.text, "Je regarde.");
        assert_eq!(r.stop, StopReason::ToolUse);
        assert_eq!(r.tool_calls.len(), 2, "parallel tool_use blocks");
        assert_eq!(r.tool_calls[0].arguments, r#"{"text": "Bonjour"}"#);
        assert_eq!(r.tool_calls[1].arguments, "{}");
        assert_eq!(
            r.usage.unwrap(),
            Usage {
                input_tokens: 872,
                output_tokens: 89,
                cached_input_tokens: Some(400)
            }
        );
        let raw = r.raw.unwrap().content;
        assert_eq!(
            raw[0],
            json!({"type": "thinking", "thinking": "", "signature": "EqQB"})
        );
        assert_eq!(raw[2]["input"], json!({"text": "Bonjour"}));
    }

    #[test]
    fn refusal_errors_and_cut_streams() {
        let (r, _) = feed(&[
            ("message_start", r#"{"type":"message_start","message":{"usage":{"input_tokens":5}}}"#),
            ("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"refusal","stop_details":{"type":"refusal","category":"cyber","explanation":null}},"usage":{"output_tokens":1}}"#),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ])
        .unwrap();
        assert_eq!(r.stop, StopReason::Refusal(Some("cyber".into())));
        let e = feed(&[(
            "error",
            r#"{"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}"#,
        )])
        .unwrap_err();
        assert_eq!(e.kind(), "overloaded");
        let e = feed(&[
            ("message_start", r#"{"type":"message_start","message":{"usage":{}}}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#),
        ])
        .unwrap_err();
        assert_eq!(e.kind(), "interrupted");
    }

    #[test]
    fn request_translation() {
        let raw = RawTurn {
            provider: ProviderKind::Anthropic,
            model: "claude-x".into(),
            content: json!([
                {"type": "thinking", "thinking": "", "signature": "S1"},
                {"type": "tool_use", "id": "t1", "name": "list_voices", "input": {}}
            ]),
        };
        let msgs = vec![
            Message::user("Bonjour"),
            Message::Assistant {
                text: "Salut".into(),
                tool_calls: vec![],
                raw: Some(RawTurn {
                    content: json!([{"type": "thinking", "thinking": "", "signature": "OLD"},
                                    {"type": "text", "text": "Salut"}]),
                    ..raw.clone()
                }),
            },
            Message::user("Mes voix ?"),
            Message::Assistant {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "t1".into(),
                    name: "list_voices".into(),
                    arguments: "{}".into(),
                }],
                raw: Some(raw.clone()),
            },
            Message::Tool {
                call_id: "t1".into(),
                name: "list_voices".into(),
                content: "2 voice(s).".into(),
                is_error: false,
            },
            Message::Tool {
                call_id: "t2".into(),
                name: "speak".into(),
                content: "Error (busy): x".into(),
                is_error: true,
            },
        ];
        let m = messages_json(&msgs, "claude-x", 2, false);
        assert_eq!(m.len(), 5);
        // Earlier turn: thinking stripped; current turn: replayed as is.
        assert_eq!(m[1]["content"], json!([{"type": "text", "text": "Salut"}]));
        assert_eq!(m[3]["content"][0]["signature"], "S1");
        // Both results in one user message.
        assert_eq!(m[4]["role"], "user");
        assert_eq!(m[4]["content"].as_array().unwrap().len(), 2);
        assert_eq!(m[4]["content"][1]["is_error"], true);
        // Another model: neutral blocks, no thinking.
        let m = messages_json(&msgs, "claude-y", 2, false);
        assert_eq!(
            m[3]["content"],
            json!([{"type": "tool_use", "id": "t1", "name": "list_voices", "input": {}}])
        );
        // Recovery path strips everything.
        let m = messages_json(&msgs, "claude-x", 2, true);
        assert!(
            !m.to_vec()
                .iter()
                .any(|x| x.to_string().contains("thinking"))
        );

        let tools = cs_server::tool_specs();
        let req = ChatRequest {
            system: "S",
            messages: &msgs[..1],
            tools: &tools,
            max_output_tokens: 1024,
            web: false,
        };
        let b = body("claude-x", Some("low"), &req, 0, false);
        assert_eq!(b["output_config"], json!({"effort": "low"}));
        assert_eq!(b["system"], "S");
        assert!(b.get("temperature").is_none() && b.get("thinking").is_none());
        assert_eq!(b["tools"][0]["name"], "list_voices");
        assert!(b["tools"][0]["input_schema"].is_object());
        assert!(
            body("claude-x", None, &req, 0, false)
                .get("output_config")
                .is_none()
        );
    }

    #[test]
    fn web_tools_in_the_request_only_when_on() {
        let msgs = vec![Message::user("Quel temps à Paris ?")];
        let tools = cs_server::tool_specs();
        let mut req = ChatRequest {
            system: "S",
            messages: &msgs,
            tools: &tools,
            max_output_tokens: 1024,
            web: false,
        };
        let names = |b: &Value| -> Vec<String> {
            b["tools"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t.get("type").is_some())
                .map(|t| {
                    format!(
                        "{}:{}",
                        t["name"].as_str().unwrap(),
                        t["type"].as_str().unwrap()
                    )
                })
                .collect()
        };
        assert!(names(&body("claude-opus-5-5", None, &req, 0, false)).is_empty());
        req.web = true;
        assert_eq!(
            names(&body("claude-opus-5-5", None, &req, 0, false)),
            [
                "web_search:web_search_20260209",
                "web_fetch:web_fetch_20260209"
            ]
        );
        assert_eq!(
            names(&body("claude-haiku-4-5", None, &req, 0, false)),
            [
                "web_search:web_search_20250305",
                "web_fetch:web_fetch_20250910"
            ]
        );
        let b = body("claude-sonnet-5-5", None, &req, 0, false);
        let fetch = b["tools"].as_array().unwrap().last().unwrap();
        assert_eq!(fetch["max_uses"], WEB_MAX_USES);
        assert_eq!(fetch["citations"]["enabled"], true);
        // Our own tools are still there, and none of them is a web tool.
        assert!(
            b["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "list_voices")
        );
    }

    #[test]
    fn server_web_tools_stream_sources_and_pause() {
        // Shapes from the web search tool page's streaming example.
        let mut acc = MessageAccumulator::new();
        let mut text = String::new();
        let mut started = Vec::new();
        for (e, d) in [
            (
                "message_start",
                r#"{"type":"message_start","message":{"usage":{"input_tokens":10}}}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{}}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\": \"marée"}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":" Brest\"}"}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":0}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[{"type":"web_search_result","url":"https://maree.example/brest","title":"Marées à Brest","encrypted_content":"EnC","page_age":"1 day"},{"type":"web_search_result","url":"https://shom.example/","title":"SHOM"}]}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":1}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":2,"content_block":{"type":"text","text":"","citations":[]}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":2,"delta":{"type":"citations_delta","citation":{"type":"web_search_result_location","url":"https://maree.example/brest","title":"Marées à Brest","cited_text":"PM 14h02","encrypted_index":"Eo8"}}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"Pleine mer à 14 h 02."}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":2}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":3,"content_block":{"type":"web_fetch_tool_result","tool_use_id":"srvtoolu_2","content":{"type":"web_fetch_tool_error","error_code":"url_not_accessible"}}}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","delta":{"stop_reason":"pause_turn"},"usage":{"output_tokens":50}}"#,
            ),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ] {
            if let Some(t) = acc
                .on_event(&SseEvent {
                    event: Some(e.into()),
                    data: d.into(),
                })
                .unwrap()
            {
                text.push_str(&t);
            }
            if let Some(n) = acc.take_server_tool() {
                started.push(n);
            }
        }
        assert_eq!(started, ["web_search"]);
        let r = acc.finish("claude-opus-5-5").unwrap();
        assert_eq!(r.stop, StopReason::PauseTurn);
        assert_eq!(text, "Pleine mer à 14 h 02.");
        assert!(r.tool_calls.is_empty(), "server tools are not ours to run");
        let raw = r.raw.unwrap().content;
        assert_eq!(raw[0]["type"], "server_tool_use");
        assert_eq!(
            raw[0]["input"],
            json!({"query": "marée Brest"}),
            "replayed whole"
        );
        assert_eq!(raw[1]["content"][0]["encrypted_content"], "EnC");
        let s = r.sources.finish();
        assert_eq!(s.len(), 1, "cited first");
        assert_eq!(
            (s[0].site.as_str(), s[0].title.as_str()),
            ("maree.example", "Marées à Brest")
        );
    }

    #[test]
    fn effort_and_signature_errors_are_typed() {
        let e = effort_error(
            classify(400, None, br#"{"type":"error","error":{"type":"invalid_request_error","message":"output_config.effort: 'xhigh' is not supported for this model"}}"#),
            Some("xhigh"),
            "claude-x",
        );
        assert_eq!(e.kind(), "unsupported-effort");
        let s = classify(400, None, br#"{"type":"error","error":{"type":"invalid_request_error","message":"messages.5.content.0: Invalid `signature` in `thinking` block."}}"#);
        assert!(is_signature_error(&s));
    }
}
