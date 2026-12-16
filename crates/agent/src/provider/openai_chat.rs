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

//! OpenAI-compatible chat completions (`POST {base}/chat/completions`,
//! streamed), as served by llama.cpp's `llama-server` (the local provider)
//! and by the many services and servers that copy that API (the custom
//! provider). The official OpenAI provider uses the Responses API instead
//! (`openai_responses.rs`): OpenAI documents that some of its current models
//! only call functions through it.
//!
//! Streamed tool calls arrive as fragments keyed by `index`; a call's `id`
//! and `name` come in its first fragment and `arguments` is the
//! concatenation of every fragment. Some servers send each of several
//! parallel calls whole in one chunk (llama-server with Gemma), some repeat
//! an index for a new call, some omit the index: all are handled.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

use super::http::{self, HttpPolicy};
use super::{ChatRequest, ChatResponse, ProviderError, StopReason, StreamEvent, Usage};
use crate::message::{Message, ToolCall};

/// The `messages` array: system first, then the conversation. Images are
/// left out (a note says one was there): see [`messages_json_with`].
pub fn messages_json(system: &str, messages: &[Message]) -> Vec<Value> {
    messages_json_with(system, messages, false)
}

/// The same; `vision`: the model reads images (`image_url` parts with a
/// data URL), declared by the user for a custom endpoint.
pub fn messages_json_with(system: &str, messages: &[Message], vision: bool) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": system})];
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
            } if !vision => {
                let rendered = crate::message::render_user_text(app_state.as_deref(), text);
                out.push(json!({
                    "role": "user",
                    "content": format!("{rendered}\n{}", crate::message::IMAGE_NOT_SEEN),
                }))
            }
            Message::User {
                text,
                images,
                app_state,
            } => {
                let rendered = crate::message::render_user_text(app_state.as_deref(), text);
                let mut content = vec![json!({"type": "text", "text": rendered})];
                content.extend(
                    images
                        .iter()
                        .map(|i| json!({"type": "image_url", "image_url": {"url": i.data_url()}})),
                );
                out.push(json!({"role": "user", "content": content}))
            }
            Message::Assistant {
                text, tool_calls, ..
            } => {
                if text.is_empty() && tool_calls.is_empty() {
                    continue;
                }
                let mut msg = json!({
                    "role": "assistant",
                    "content": if text.is_empty() { Value::Null } else { json!(text) },
                });
                if !tool_calls.is_empty() {
                    msg["tool_calls"] = tool_calls
                        .iter()
                        .map(|c| {
                            json!({"id": c.id, "type": "function",
                                   "function": {"name": c.name, "arguments": c.arguments}})
                        })
                        .collect();
                }
                out.push(msg);
            }
            Message::Tool {
                call_id, content, ..
            } => out.push(json!({"role": "tool", "tool_call_id": call_id, "content": content})),
        }
    }
    out
}

/// The `tools` array.
pub fn tools_json(tools: &[cs_server::ToolSpec]) -> Vec<Value> {
    tools
        .iter()
        .map(|t| {
            json!({"type": "function", "function": {
                "name": t.name, "description": t.description, "parameters": t.input_schema}})
        })
        .collect()
}

/// A full streaming request body. `extra` adds provider-specific fields
/// (sampling, `chat_template_kwargs`, `max_tokens`...), last so they win.
pub fn body(model: &str, req: &ChatRequest<'_>, extra: &Map<String, Value>) -> Value {
    body_with(model, req, extra, false)
}

/// [`body`], with images sent when the model reads them (`vision`).
pub fn body_with(
    model: &str,
    req: &ChatRequest<'_>,
    extra: &Map<String, Value>,
    vision: bool,
) -> Value {
    let mut b = json!({
        "model": model,
        "messages": messages_json_with(req.system, req.messages, vision),
        "stream": true,
        "stream_options": {"include_usage": true},
    });
    if !req.tools.is_empty() {
        b["tools"] = Value::Array(tools_json(req.tools));
    }
    if let Value::Object(o) = &mut b {
        for (k, v) in extra {
            o.insert(k.clone(), v.clone());
        }
    }
    b
}

#[derive(Debug, Default)]
struct PartialCall {
    id: String,
    name: String,
    arguments: String,
}

/// Folds the streamed chunks into a response.
#[derive(Debug, Default)]
pub struct ChatAccumulator {
    text: String,
    refusal: String,
    /// Keyed by (index, generation): a new id at a used index opens a new call.
    calls: BTreeMap<(i64, u32), PartialCall>,
    generation: BTreeMap<i64, u32>,
    last_key: Option<(i64, u32)>,
    finish: Option<String>,
    usage: Option<Usage>,
    pub done: bool,
}

impl ChatAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// One `data:` payload. Returns the visible text it adds, if any.
    pub fn on_data(&mut self, data: &str) -> Result<Option<String>, ProviderError> {
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(None);
        }
        let v: Value = serde_json::from_str(data)
            .map_err(|e| ProviderError::Protocol(format!("invalid stream chunk: {e}")))?;
        if let Some(err) = v.get("error") {
            let b = http::parse_error_body(v.to_string().as_bytes());
            let status = err
                .get("code")
                .and_then(Value::as_u64)
                .and_then(|c| u16::try_from(c).ok())
                .unwrap_or(500);
            return Err(http::classify(status, None, &b));
        }
        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            self.usage = Some(Usage {
                input_tokens: u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
                output_tokens: u
                    .get("completion_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                cached_input_tokens: u
                    .pointer("/prompt_tokens_details/cached_tokens")
                    .and_then(Value::as_u64),
            });
        }
        let Some(choice) = v.get("choices").and_then(|c| c.get(0)) else {
            return Ok(None);
        };
        if let Some(f) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(f.to_string());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(None);
        };
        if let Some(r) = delta.get("refusal").and_then(Value::as_str) {
            self.refusal.push_str(r);
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for (pos, c) in calls.iter().enumerate() {
                self.tool_fragment(c, pos);
            }
        }
        match delta.get("content").and_then(Value::as_str) {
            Some(t) if !t.is_empty() => {
                self.text.push_str(t);
                Ok(Some(t.to_string()))
            }
            _ => Ok(None),
        }
    }

    fn tool_fragment(&mut self, c: &Value, pos: usize) {
        let id = c.get("id").and_then(Value::as_str).unwrap_or("");
        let f = c.get("function");
        let name = f
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let args = f
            .and_then(|f| f.get("arguments"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let key = match c.get("index").and_then(Value::as_i64) {
            Some(index) => {
                let generation = *self.generation.get(&index).unwrap_or(&0);
                let key = (index, generation);
                let used = self
                    .calls
                    .get(&key)
                    .is_some_and(|p| !p.id.is_empty() && !id.is_empty() && p.id != id);
                if used {
                    // Same index, another id: a new call.
                    self.generation.insert(index, generation + 1);
                    (index, generation + 1)
                } else {
                    key
                }
            }
            // No index: a fragment with an id (or name) starts a new call,
            // one without continues the last.
            None if !id.is_empty() || !name.is_empty() || self.last_key.is_none() => {
                (1_000_000 + self.calls.len() as i64 + pos as i64, 0)
            }
            None => self.last_key.unwrap_or((0, 0)),
        };
        let p = self.calls.entry(key).or_default();
        if !id.is_empty() {
            p.id = id.to_string();
        }
        if !name.is_empty() {
            p.name.push_str(name);
        }
        p.arguments.push_str(args);
        self.last_key = Some(key);
    }

    /// The response so far, once the stream ended.
    pub fn finish(self) -> ChatResponse {
        let tool_calls: Vec<ToolCall> = self
            .calls
            .into_values()
            .enumerate()
            .filter(|(_, p)| !p.name.is_empty() || !p.arguments.is_empty())
            .map(|(i, p)| ToolCall {
                id: if p.id.is_empty() {
                    format!("call_{i}")
                } else {
                    p.id
                },
                name: p.name,
                arguments: if p.arguments.trim().is_empty() {
                    "{}".into()
                } else {
                    p.arguments
                },
            })
            .collect();
        let stop = if !self.refusal.is_empty() {
            StopReason::Refusal(Some(self.refusal.clone()))
        } else {
            match self.finish.as_deref() {
                _ if !tool_calls.is_empty() => StopReason::ToolUse,
                Some("length") => StopReason::MaxTokens,
                Some("content_filter") => StopReason::ContentFilter,
                Some("stop") | None => StopReason::EndTurn,
                Some(other) => StopReason::Other(other.to_string()),
            }
        };
        let text = if self.text.is_empty() {
            self.refusal
        } else {
            self.text
        };
        ChatResponse {
            text,
            tool_calls,
            stop,
            usage: self.usage,
            raw: None,
            first_token_secs: None,
            load_secs: None,
            sources: Default::default(),
        }
    }
}

/// Maps an error answer of an OpenAI-compatible server.
pub fn classify(status: u16, retry_after: Option<f64>, body: &[u8]) -> ProviderError {
    http::classify(status, retry_after, &http::parse_error_body(body))
}

/// Runs one streamed chat completion against `{base_url}/chat/completions`.
#[allow(clippy::too_many_arguments)]
pub async fn stream_chat(
    client: &reqwest::Client,
    base_url: &str,
    api_key: Option<&str>,
    body: &Value,
    policy: &HttpPolicy,
    on_event: &(dyn Fn(StreamEvent) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<ChatResponse, ProviderError> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let make = || {
        let mut r = client.post(&url).json(body);
        if let Some(k) = api_key {
            r = r.bearer_auth(k);
        }
        r
    };
    let (resp, sent) = http::send_with_retry(&make, policy, cancel, on_event, &classify).await?;
    let mut acc = ChatAccumulator::new();
    let mut first: Option<f64> = None;
    let mut on_sse = |ev: super::sse::SseEvent| -> Result<bool, ProviderError> {
        let before = acc.calls.len();
        if let Some(t) = acc.on_data(&ev.data)? {
            first.get_or_insert_with(|| sent.elapsed().as_secs_f64());
            on_event(StreamEvent::Text(t));
        } else if acc.calls.len() > before {
            first.get_or_insert_with(|| sent.elapsed().as_secs_f64());
        }
        Ok(acc.done)
    };
    http::read_sse(resp, policy, cancel, &mut on_sse).await?;
    let mut r = acc.finish();
    r.first_token_secs = first;
    Ok(r)
}

/// Seconds since `t`, for timings.
pub fn since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chunks: &[&str]) -> ChatResponse {
        let mut acc = ChatAccumulator::new();
        for c in chunks {
            acc.on_data(c).unwrap();
        }
        acc.finish()
    }

    #[test]
    fn text_and_usage() {
        let r = run(&[
            r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"Bon"},"finish_reason":null}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"jour !"},"finish_reason":null}]}"#,
            r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":4,"prompt_tokens_details":{"cached_tokens":100}}}"#,
            "[DONE]",
        ]);
        assert_eq!(r.text, "Bonjour !");
        assert_eq!(r.stop, StopReason::EndTurn);
        assert_eq!(
            r.usage,
            Some(Usage {
                input_tokens: 120,
                output_tokens: 4,
                cached_input_tokens: Some(100)
            })
        );
    }

    #[test]
    fn tool_call_split_across_chunks() {
        let r = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"speak","arguments":""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"text\": \"C'est"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":" reparti\", \"voice_id\": \"b7d\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        assert_eq!(r.stop, StopReason::ToolUse);
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(r.tool_calls[0].id, "call_a");
        let args: Value = serde_json::from_str(&r.tool_calls[0].arguments).unwrap();
        assert_eq!(args["text"], "C'est reparti");
    }

    #[test]
    fn gemma_style_parallel_calls() {
        // llama-server with Gemma 4: both calls whole, in one chunk.
        let r = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"x1","type":"function","function":{"name":"transcribe_file","arguments":"{\"path\":\"/tmp/a.wav\"}"}},{"index":1,"id":"x2","type":"function","function":{"name":"transcribe_file","arguments":"{\"path\":\"/tmp/b.wav\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        assert_eq!(r.tool_calls.len(), 2);
        assert_eq!(r.tool_calls[1].arguments, r#"{"path":"/tmp/b.wav"}"#);
        // A server that reuses index 0 for a second call with a new id.
        let r = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"list_voices","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"b","function":{"name":"list_models","arguments":"{}"}}]}}]}"#,
        ]);
        let names: Vec<_> = r.tool_calls.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["list_voices", "list_models"]);
        // No index at all, no id: ids are made up, empty args become {}.
        let r = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"stop_speaking"}}]}}]}"#,
        ]);
        assert_eq!(
            (
                r.tool_calls[0].id.as_str(),
                r.tool_calls[0].arguments.as_str()
            ),
            ("call_0", "{}")
        );
    }

    #[test]
    fn errors_and_refusals_in_the_stream() {
        let mut acc = ChatAccumulator::new();
        let e = acc
            .on_data(r#"{"error":{"code":500,"message":"Context size has been exceeded.","type":"server_error"}}"#)
            .unwrap_err();
        assert_eq!(e.kind(), "server");
        assert!(ChatAccumulator::new().on_data("not json").is_err());
        let r = run(&[
            r#"{"choices":[{"delta":{"refusal":"I can't help with that."}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        assert!(matches!(r.stop, StopReason::Refusal(Some(_))));
        assert_eq!(r.text, "I can't help with that.");
        let r = run(&[r#"{"choices":[{"delta":{"content":"Tro"},"finish_reason":"length"}]}"#]);
        assert_eq!(r.stop, StopReason::MaxTokens);
    }

    #[test]
    fn request_shape() {
        let msgs = vec![
            Message::user("Dis bonjour"),
            Message::Assistant {
                text: String::new(),
                tool_calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "speak".into(),
                    arguments: r#"{"text":"Bonjour"}"#.into(),
                }],
                raw: None,
            },
            Message::Tool {
                call_id: "c1".into(),
                name: "speak".into(),
                content: "Generated 1.0 s of speech.".into(),
                is_error: false,
            },
            Message::Assistant {
                text: String::new(),
                tool_calls: vec![],
                raw: None,
            },
        ];
        let tools = cs_server::tool_specs();
        let req = ChatRequest {
            system: "sys",
            messages: &msgs,
            tools: &tools,
            max_output_tokens: 100,
            web: false,
        };
        let mut extra = Map::new();
        extra.insert("temperature".into(), json!(1.0));
        let b = body("gemma", &req, &extra);
        assert_eq!(
            b["messages"][0],
            json!({"role": "system", "content": "sys"})
        );
        assert_eq!(b["messages"][2]["content"], Value::Null);
        assert_eq!(
            b["messages"][2]["tool_calls"][0]["function"]["name"],
            "speak"
        );
        assert_eq!(b["messages"][3]["tool_call_id"], "c1");
        assert_eq!(
            b["messages"].as_array().unwrap().len(),
            4,
            "empty turn skipped"
        );
        assert_eq!(
            b["tools"].as_array().unwrap().len(),
            cs_server::TOOL_NAMES.len()
        );
        assert_eq!(b["tools"][3]["function"]["name"], "speak");
        assert_eq!(b["temperature"], 1.0);
        assert_eq!(b["stream"], true);
    }
}
