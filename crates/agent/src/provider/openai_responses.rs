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

//! OpenAI's Responses API (`POST https://api.openai.com/v1/responses`),
//! streamed, written against the official documentation (Function calling,
//! Reasoning, Streaming API responses, Responses streaming events, Error
//! codes pages of developers.openai.com, read on 2026-11-20). OpenAI
//! documents that some of its current models (GPT-6 Astra, GPT-6.1 Sol)
//! only call functions through this API, not through chat completions.
//!
//! - `store: false`: nothing is kept on OpenAI's side between requests; the
//!   whole conversation is sent each time and reasoning items come back with
//!   `encrypted_content`, which must be replayed with the function results.
//! - Input items: `{role: "user"|"assistant", content}`, the model's output
//!   items as they came (replayed for the same model), `{type:
//!   "function_call", call_id, name, arguments}` and `{type:
//!   "function_call_output", call_id, output}`.
//! - Tools: `{type: "function", name, description, parameters}`.
//! - Effort: `reasoning.effort` (`none`, `minimal`, `low`, `medium`, `high`,
//!   `xhigh`, `max`, per model); omitted = the model's default.
//! - Web (setting `assistant.web`): the hosted tool `{"type": "web_search"}`
//!   (guide "Web search", read on 2026-11-21), with `include:
//!   ["web_search_call.action.sources"]` for the pages consulted. The
//!   search runs on OpenAI's side: `web_search_call` output items (replayed
//!   with the rest of the output for the same model), and `url_citation`
//!   annotations (`url`, `title`) on the text. OpenAI bills each call.
//! - Stream events used: `response.output_text.delta`,
//!   `response.refusal.delta`, `response.output_item.added` / `.done`,
//!   `response.function_call_arguments.delta`, `response.completed`,
//!   `response.incomplete`, `response.failed`, `error`.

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

pub const BASE_URL: &str = "https://api.openai.com/v1";

pub fn input_json(messages: &[Message], model: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for m in messages {
        match m {
            Message::User {
                text,
                images,
                app_state,
            } if images.is_empty() => {
                let rendered = crate::message::render_user_text(app_state.as_deref(), text);
                out.push(json!({"role": "user", "content": rendered}))
            }
            Message::User {
                text,
                images,
                app_state,
            } => {
                let rendered = crate::message::render_user_text(app_state.as_deref(), text);
                let mut content = vec![json!({"type": "input_text", "text": rendered})];
                content.extend(images.iter().map(
                    |i| json!({"type": "input_image", "image_url": i.data_url(), "detail": "auto"}),
                ));
                out.push(json!({"role": "user", "content": content}))
            }
            Message::Assistant {
                text,
                tool_calls,
                raw,
            } => {
                let replay = raw.as_ref().filter(|r| {
                    r.provider == ProviderKind::Openai && r.model == model && r.content.is_array()
                });
                if let Some(r) = replay {
                    out.extend(r.content.as_array().cloned().unwrap_or_default());
                    continue;
                }
                if !text.is_empty() {
                    out.push(json!({"role": "assistant", "content": text}));
                }
                for c in tool_calls {
                    out.push(json!({"type": "function_call", "call_id": c.id,
                                    "name": c.name, "arguments": c.arguments}));
                }
            }
            Message::Tool {
                call_id, content, ..
            } => out.push(
                json!({"type": "function_call_output", "call_id": call_id, "output": content}),
            ),
        }
    }
    out
}

pub fn tools_json(tools: &[cs_server::ToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| {
            json!({"type": "function", "name": t.name, "description": t.description,
                   "parameters": t.input_schema})
        })
        .collect()
}

pub fn body(model: &str, effort: Option<&str>, req: &ChatRequest<'_>) -> Value {
    let mut b = json!({
        "model": model,
        "instructions": req.system,
        "input": input_json(req.messages, model),
        "stream": true,
        "store": false,
        "max_output_tokens": req.max_output_tokens.max(16_000),
    });
    let mut tools = tools_json(req.tools);
    if req.web {
        tools.push(json!({"type": "web_search"}));
        b["include"] = json!(["web_search_call.action.sources"]);
    }
    if !tools.is_empty() {
        b["tools"] = Value::Array(tools);
    }
    if let Some(e) = effort {
        b["reasoning"] = json!({"effort": e});
    }
    b
}

/// The pages of a response's output: `url_citation` annotations of the
/// text (cited) and the sources of `web_search_call` actions (found, or
/// read for `open_page`).
pub fn output_sources(output: &Value) -> crate::web::SourceSet {
    use cs_server::WebSource;
    let mut s = crate::web::SourceSet::default();
    for item in output.as_array().into_iter().flatten() {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => {
                for c in item
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    for a in c
                        .get("annotations")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        if a.get("type").and_then(Value::as_str) == Some("url_citation")
                            && let Some(w) = a.get("url").and_then(Value::as_str).and_then(|u| {
                                WebSource::new(
                                    u,
                                    a.get("title").and_then(Value::as_str).unwrap_or(""),
                                )
                            })
                        {
                            cs_server::web_source::merge(&mut s.cited, [w]);
                        }
                    }
                }
            }
            Some("web_search_call") => {
                let action = item.get("action");
                let found = action
                    .and_then(|a| a.get("sources"))
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|x| WebSource::new(x.get("url")?.as_str()?, ""));
                cs_server::web_source::merge(&mut s.found, found);
                if action.and_then(|a| a.get("type")).and_then(Value::as_str) == Some("open_page")
                    && let Some(w) = action
                        .and_then(|a| a.get("url"))
                        .and_then(Value::as_str)
                        .and_then(|u| WebSource::new(u, ""))
                {
                    cs_server::web_source::merge(&mut s.read, [w]);
                }
            }
            _ => {}
        }
    }
    s
}

#[derive(Debug, Default)]
pub struct ResponseAccumulator {
    text: String,
    refusal: String,
    /// Function calls by output index, as they stream.
    calls: Vec<(u64, ToolCall)>,
    /// Output items as completed, in order (the replay content).
    items: Vec<(u64, Value)>,
    final_output: Option<Value>,
    usage: Option<Usage>,
    incomplete: Option<String>,
    /// A hosted tool (web search) just started, once.
    started_server_tool: Option<String>,
    pub done: bool,
}

impl ResponseAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    fn usage_of(r: &Value) -> Option<Usage> {
        let u = r.get("usage").filter(|u| !u.is_null())?;
        Some(Usage {
            input_tokens: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
            output_tokens: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
            cached_input_tokens: u
                .pointer("/input_tokens_details/cached_tokens")
                .and_then(Value::as_u64),
        })
    }

    /// The hosted tool an output item just started, once.
    pub fn take_server_tool(&mut self) -> Option<String> {
        self.started_server_tool.take()
    }

    pub fn on_event(&mut self, ev: &SseEvent) -> Result<Option<String>, ProviderError> {
        let v: Value = serde_json::from_str(&ev.data)
            .map_err(|e| ProviderError::Protocol(format!("invalid event: {e}")))?;
        let kind = v
            .get("type")
            .and_then(Value::as_str)
            .or(ev.event.as_deref())
            .unwrap_or("");
        let index = v.get("output_index").and_then(Value::as_u64).unwrap_or(0);
        match kind {
            "response.output_text.delta" => {
                let d = v.get("delta").and_then(Value::as_str).unwrap_or("");
                self.text.push_str(d);
                return Ok((!d.is_empty()).then(|| d.to_string()));
            }
            "response.refusal.delta" => {
                self.refusal
                    .push_str(v.get("delta").and_then(Value::as_str).unwrap_or(""));
            }
            "response.output_item.added" => {
                let item = v.get("item").cloned().unwrap_or(Value::Null);
                if item.get("type").and_then(Value::as_str) == Some("web_search_call") {
                    self.started_server_tool = Some("web_search".into());
                }
                if item.get("type").and_then(Value::as_str) == Some("function_call") {
                    let s = |k: &str| {
                        item.get(k)
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string()
                    };
                    self.calls.push((
                        index,
                        ToolCall {
                            id: s("call_id"),
                            name: s("name"),
                            arguments: s("arguments"),
                        },
                    ));
                }
            }
            "response.function_call_arguments.delta" => {
                let d = v.get("delta").and_then(Value::as_str).unwrap_or("");
                if let Some((_, c)) = self.calls.iter_mut().rev().find(|(i, _)| *i == index) {
                    c.arguments.push_str(d);
                }
            }
            "response.output_item.done" => {
                let item = v.get("item").cloned().unwrap_or(Value::Null);
                if item.get("type").and_then(Value::as_str) == Some("function_call") {
                    let s = |k: &str| item.get(k).and_then(Value::as_str).map(String::from);
                    if let Some((_, c)) = self.calls.iter_mut().rev().find(|(i, _)| *i == index) {
                        if let Some(a) = s("arguments") {
                            c.arguments = a;
                        }
                        if let Some(id) = s("call_id") {
                            c.id = id;
                        }
                    }
                }
                self.items.push((index, item));
            }
            "response.completed" => {
                let r = v.get("response").cloned().unwrap_or(Value::Null);
                self.usage = Self::usage_of(&r);
                self.final_output = r.get("output").cloned().filter(Value::is_array);
                self.done = true;
            }
            "response.incomplete" => {
                let r = v.get("response").cloned().unwrap_or(Value::Null);
                self.usage = Self::usage_of(&r);
                self.final_output = r.get("output").cloned().filter(Value::is_array);
                self.incomplete = Some(
                    r.pointer("/incomplete_details/reason")
                        .and_then(Value::as_str)
                        .unwrap_or("incomplete")
                        .to_string(),
                );
                self.done = true;
            }
            "response.failed" => {
                let e = v.pointer("/response/error").cloned().unwrap_or(Value::Null);
                let b = http::parse_error_body(json!({"error": e}).to_string().as_bytes());
                let status = match b.code.as_deref() {
                    Some("rate_limit_exceeded") => 429,
                    Some("server_is_overloaded") => 503,
                    Some("invalid_prompt") => 400,
                    _ => 500,
                };
                return Err(http::classify(status, None, &b));
            }
            "error" => {
                // Seen in two shapes: fields at the top level, or nested under
                // `error` (which the first real call returned on 2026-11-20,
                // leaving only "error" as the message). Read both.
                let e = v.get("error").filter(|e| e.is_object()).unwrap_or(&v);
                let s = |k: &str| e.get(k).and_then(Value::as_str).map(String::from);
                let b = http::ErrorBody {
                    message: s("message").unwrap_or_else(|| {
                        // Nothing readable: keep the raw event, shortened.
                        let raw = v.to_string();
                        raw.chars().take(300).collect()
                    }),
                    code: s("code"),
                    param: s("param"),
                    kind: s("type").filter(|t| t != "error"),
                };
                log::warn!(
                    "OpenAI stream error event: code {:?}, type {:?}: {}",
                    b.code,
                    b.kind,
                    b.message
                );
                let code = b.code.as_deref().unwrap_or("");
                let kind = b.kind.as_deref().unwrap_or("");
                let status = if code.contains("quota")
                    || code.contains("billing")
                    || code.contains("rate_limit")
                {
                    429
                } else if code.contains("overloaded") {
                    503
                } else if code == "invalid_api_key" || kind == "authentication_error" {
                    401
                } else if code == "model_not_found" {
                    404
                } else if kind == "invalid_request_error" || code == "invalid_prompt" {
                    400
                } else {
                    500
                };
                return Err(http::classify(status, None, &b));
            }
            _ => {}
        }
        Ok(None)
    }

    pub fn finish(self, model: &str) -> Result<ChatResponse, ProviderError> {
        if !self.done {
            return Err(ProviderError::Interrupted(
                "the stream ended before the response was complete".into(),
            ));
        }
        let output = self.final_output.unwrap_or_else(|| {
            let mut items = self.items;
            items.sort_by_key(|(i, _)| *i);
            Value::Array(items.into_iter().map(|(_, v)| v).collect())
        });
        // The completed output is authoritative for the calls.
        let mut tool_calls: Vec<ToolCall> = output
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|i| i.get("type").and_then(Value::as_str) == Some("function_call"))
                    .map(|i| {
                        let s =
                            |k: &str| i.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                        ToolCall {
                            id: s("call_id"),
                            name: s("name"),
                            arguments: s("arguments"),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if tool_calls.is_empty() {
            tool_calls = self.calls.into_iter().map(|(_, c)| c).collect();
        }
        for c in &mut tool_calls {
            if c.arguments.trim().is_empty() {
                c.arguments = "{}".into();
            }
        }
        let stop = if !self.refusal.is_empty() {
            StopReason::Refusal(Some(self.refusal.clone()))
        } else if !tool_calls.is_empty() {
            StopReason::ToolUse
        } else {
            match self.incomplete.as_deref() {
                None => StopReason::EndTurn,
                Some("max_output_tokens") => StopReason::MaxTokens,
                Some("content_filter") => StopReason::ContentFilter,
                Some(other) => StopReason::Other(other.to_string()),
            }
        };
        let text = if self.text.is_empty() {
            self.refusal
        } else {
            self.text
        };
        let sources = output_sources(&output);
        Ok(ChatResponse {
            text,
            tool_calls,
            stop,
            usage: self.usage,
            raw: Some(RawTurn {
                provider: ProviderKind::Openai,
                model: model.to_string(),
                content: output,
            }),
            first_token_secs: None,
            load_secs: None,
            sources,
        })
    }
}

pub fn classify(status: u16, retry_after: Option<f64>, body: &[u8]) -> ProviderError {
    let b = http::parse_error_body(body);
    let e = http::classify(status, retry_after, &b);
    match e {
        ProviderError::InvalidRequest(_) if http::mentions_effort(&b) => {
            ProviderError::UnsupportedEffort {
                effort: String::new(),
                model: String::new(),
                detail: b.message,
            }
        }
        e => e,
    }
}

pub struct OpenAiProvider {
    pub api_key: String,
    pub model: String,
    pub effort: Option<String>,
    pub base_url: String,
    pub context_tokens: u32,
    pub policy: HttpPolicy,
    client: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(api_key: String, model: String, effort: Option<String>) -> Self {
        let policy = HttpPolicy::default();
        Self {
            client: http::client(&policy, false),
            api_key,
            model,
            effort,
            base_url: BASE_URL.into(),
            context_tokens: 64_000,
            policy,
        }
    }

    #[doc(hidden)]
    pub fn with_base_url(mut self, base: &str) -> Self {
        self.base_url = base.trim_end_matches('/').to_string();
        self.client = http::client(&self.policy, true);
        self
    }

    pub fn request(&self, path: &str) -> reqwest::RequestBuilder {
        self.client
            .get(format!("{}{path}", self.base_url))
            .bearer_auth(&self.api_key)
    }
}

#[async_trait]
impl ChatProvider for OpenAiProvider {
    fn sees_images(&self) -> bool {
        true
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::Openai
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
        let body = body(&self.model, self.effort.as_deref(), req);
        let url = format!("{}/responses", self.base_url);
        let make = || {
            self.client
                .post(&url)
                .bearer_auth(&self.api_key)
                .json(&body)
        };
        let (resp, sent) = http::send_with_retry(&make, &self.policy, cancel, on_event, &classify)
            .await
            .map_err(|e| match e {
                ProviderError::UnsupportedEffort { detail, .. } => {
                    ProviderError::UnsupportedEffort {
                        effort: self.effort.clone().unwrap_or_default(),
                        model: self.model.clone(),
                        detail,
                    }
                }
                e => e,
            })?;
        let mut acc = ResponseAccumulator::new();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(events: &[&str]) -> Result<(ChatResponse, String), ProviderError> {
        let mut acc = ResponseAccumulator::new();
        let mut text = String::new();
        for d in events {
            if let Some(t) = acc.on_event(&SseEvent {
                event: None,
                data: d.to_string(),
            })? {
                text.push_str(&t);
            }
        }
        Ok((acc.finish("gpt-x")?, text))
    }

    #[test]
    fn text_response() {
        // Shapes from the Streaming example of "Create a model response".
        let (r, t) = feed(&[
            r#"{"type":"response.created","response":{"id":"resp_1","status":"in_progress","output":[]}}"#,
            r#"{"type":"response.output_item.added","output_index":0,"item":{"id":"msg_1","type":"message","status":"in_progress","role":"assistant","content":[]}}"#,
            r#"{"type":"response.output_text.delta","item_id":"msg_1","output_index":0,"content_index":0,"delta":"Bon"}"#,
            r#"{"type":"response.output_text.delta","item_id":"msg_1","output_index":0,"content_index":0,"delta":"jour"}"#,
            r#"{"type":"response.output_item.done","output_index":0,"item":{"id":"msg_1","type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":"Bonjour","annotations":[]}]}}"#,
            r#"{"type":"response.completed","response":{"id":"resp_1","status":"completed","output":[{"id":"msg_1","type":"message","status":"completed","role":"assistant","content":[{"type":"output_text","text":"Bonjour","annotations":[]}]}],"usage":{"input_tokens":50,"input_tokens_details":{"cached_tokens":10},"output_tokens":3}}}"#,
        ])
        .unwrap();
        assert_eq!((t.as_str(), r.text.as_str()), ("Bonjour", "Bonjour"));
        assert_eq!(r.stop, StopReason::EndTurn);
        assert_eq!(r.usage.unwrap().cached_input_tokens, Some(10));
        assert_eq!(r.raw.unwrap().content[0]["id"], "msg_1");
    }

    #[test]
    fn parallel_function_calls_with_reasoning() {
        // Event shapes from the Function calling guide's streaming section.
        let (r, _) = feed(&[
            r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[]}}"#,
            r#"{"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"gAAA"}}"#,
            r#"{"type":"response.output_item.added","response_id":"resp_1","output_index":1,"item":{"type":"function_call","id":"fc_1","call_id":"call_1","name":"transcribe_file","arguments":""}}"#,
            r#"{"type":"response.function_call_arguments.delta","response_id":"resp_1","item_id":"fc_1","output_index":1,"delta":"{\"path\":"}"#,
            r#"{"type":"response.output_item.added","response_id":"resp_1","output_index":2,"item":{"type":"function_call","id":"fc_2","call_id":"call_2","name":"transcribe_file","arguments":""}}"#,
            r#"{"type":"response.function_call_arguments.delta","response_id":"resp_1","item_id":"fc_1","output_index":1,"delta":"\"/tmp/a.wav\"}"}"#,
            r#"{"type":"response.function_call_arguments.delta","response_id":"resp_1","item_id":"fc_2","output_index":2,"delta":"{\"path\":\"/tmp/b.wav\"}"}"#,
            r#"{"type":"response.output_item.done","output_index":1,"item":{"type":"function_call","id":"fc_1","call_id":"call_1","name":"transcribe_file","arguments":"{\"path\":\"/tmp/a.wav\"}"}}"#,
            r#"{"type":"response.output_item.done","output_index":2,"item":{"type":"function_call","id":"fc_2","call_id":"call_2","name":"transcribe_file","arguments":"{\"path\":\"/tmp/b.wav\"}"}}"#,
            r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":1,"output_tokens":2}}}"#,
        ])
        .unwrap();
        assert_eq!(r.stop, StopReason::ToolUse);
        let ids: Vec<_> = r.tool_calls.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["call_1", "call_2"]);
        assert_eq!(r.tool_calls[0].arguments, r#"{"path":"/tmp/a.wav"}"#);
        // Without `output` on completed, the done items are the replay.
        let raw = r.raw.unwrap().content;
        assert_eq!(raw[0]["encrypted_content"], "gAAA");
        assert_eq!(raw.as_array().unwrap().len(), 3);
    }

    #[test]
    fn failures() {
        let e = feed(&[
            r#"{"type":"response.failed","response":{"status":"failed","error":{"code":"server_error","message":"The model failed to generate a response."}}}"#,
        ])
        .unwrap_err();
        assert_eq!(e.kind(), "server");
        let nested = feed(&[r#"{"type":"error","error":{"type":"insufficient_quota","code":"insufficient_quota","message":"You exceeded your current quota.","param":null},"sequence_number":1}"#]).unwrap_err();
        assert_eq!(nested.kind(), "quota-exceeded", "{nested:?}");
        let bare = feed(&[r#"{"type":"error","sequence_number":1}"#]).unwrap_err();
        assert!(bare.to_string().contains("sequence_number"), "{bare}");
        let e = feed(&[r#"{"type":"error","code":"rate_limit_exceeded","message":"Slow down","param":null,"sequence_number":1}"#]).unwrap_err();
        assert_eq!(e.kind(), "rate-limited");
        let e = feed(&[r#"{"type":"response.output_text.delta","output_index":0,"delta":"Hal"}"#])
            .unwrap_err();
        assert_eq!(e.kind(), "interrupted");
        let (r, _) = feed(&[
            r#"{"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"output":[]}}"#,
        ])
        .unwrap();
        assert_eq!(r.stop, StopReason::MaxTokens);
        let (r, _) = feed(&[
            r#"{"type":"response.refusal.delta","output_index":0,"delta":"I can't help with that."}"#,
            r#"{"type":"response.completed","response":{"status":"completed","output":[]}}"#,
        ])
        .unwrap();
        assert!(matches!(r.stop, StopReason::Refusal(_)));
        let e = classify(
            400,
            None,
            br#"{"error":{"message":"Unsupported value: 'none' is not supported with this model.","type":"invalid_request_error","param":"reasoning.effort","code":"unsupported_value"}}"#,
        );
        assert_eq!(e.kind(), "unsupported-effort");
    }

    #[test]
    fn web_search_request_and_sources() {
        let msgs = vec![Message::user("Météo ?")];
        let tools = cs_server::tool_specs();
        let mut req = ChatRequest {
            system: "S",
            messages: &msgs,
            tools: &tools,
            max_output_tokens: 500,
            web: false,
        };
        let b = body("gpt-x", None, &req);
        assert!(
            !b["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["type"] == "web_search")
        );
        assert!(b.get("include").is_none());
        req.web = true;
        let b = body("gpt-x", None, &req);
        assert_eq!(
            b["tools"].as_array().unwrap().last().unwrap(),
            &json!({"type": "web_search"})
        );
        assert_eq!(b["include"], json!(["web_search_call.action.sources"]));
        // Shapes from the web search guide's example output.
        let mut acc = ResponseAccumulator::new();
        let ev = |d: &str| SseEvent {
            event: None,
            data: d.into(),
        };
        acc.on_event(&ev(r#"{"type":"response.output_item.added","output_index":0,"item":{"type":"web_search_call","id":"ws_1","status":"in_progress"}}"#)).unwrap();
        assert_eq!(acc.take_server_tool().as_deref(), Some("web_search"));
        assert_eq!(acc.take_server_tool(), None);
        acc.on_event(&ev(
            r#"{"type":"response.output_text.delta","output_index":1,"delta":"Il pleut."}"#,
        ))
        .unwrap();
        acc.on_event(&ev(r#"{"type":"response.completed","response":{"status":"completed","output":[
            {"type":"web_search_call","id":"ws_1","status":"completed","action":{"type":"search","query":"météo Paris","sources":[{"type":"url","url":"https://meteo.example/paris"},{"type":"url","url":"https://autre.example/"}]}},
            {"type":"message","id":"msg_1","status":"completed","role":"assistant","content":[{"type":"output_text","text":"Il pleut.","annotations":[{"type":"url_citation","start_index":0,"end_index":9,"url":"https://meteo.example/paris","title":"Météo Paris"}]}]}
        ]}}"#)).unwrap();
        let r = acc.finish("gpt-x").unwrap();
        assert_eq!(r.stop, StopReason::EndTurn);
        assert_eq!(
            r.raw.as_ref().unwrap().content[0]["type"],
            "web_search_call"
        );
        assert_eq!(r.sources.found.len(), 2);
        let s = r.sources.finish();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].title, "Météo Paris");
    }

    #[test]
    fn request_translation() {
        let msgs = vec![
            Message::user("Lis /tmp/a.wav"),
            Message::Assistant {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "call_1".into(),
                    name: "transcribe_file".into(),
                    arguments: r#"{"path":"/tmp/a.wav"}"#.into(),
                }],
                raw: Some(RawTurn {
                    provider: ProviderKind::Openai,
                    model: "gpt-x".into(),
                    content: json!([{"type":"reasoning","id":"rs_1","encrypted_content":"gAAA","summary":[]},
                                    {"type":"function_call","id":"fc_1","call_id":"call_1","name":"transcribe_file","arguments":"{\"path\":\"/tmp/a.wav\"}"}]),
                }),
            },
            Message::Tool {
                call_id: "call_1".into(),
                name: "transcribe_file".into(),
                content: "Transcribed 2.0 s of audio.".into(),
                is_error: false,
            },
        ];
        let i = input_json(&msgs, "gpt-x");
        assert_eq!(i.len(), 4);
        assert_eq!(i[1]["type"], "reasoning");
        assert_eq!(
            i[3],
            json!({"type": "function_call_output", "call_id": "call_1", "output": "Transcribed 2.0 s of audio."})
        );
        // Another model: neutral items only.
        let i = input_json(&msgs, "gpt-y");
        assert_eq!(i[1]["type"], "function_call");
        assert_eq!(i.len(), 3);
        let tools = cs_server::tool_specs();
        let req = ChatRequest {
            system: "S",
            messages: &msgs,
            tools: &tools,
            max_output_tokens: 500,
            web: false,
        };
        let b = body("gpt-x", Some("low"), &req);
        assert_eq!(b["reasoning"], json!({"effort": "low"}));
        assert_eq!(b["store"], false);
        assert_eq!(b["instructions"], "S");
        assert_eq!(b["tools"][3]["name"], "speak");
        assert_eq!(b["tools"][3]["type"], "function");
        assert!(body("gpt-x", None, &req).get("reasoning").is_none());
    }
}
