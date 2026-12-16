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

//! Google's Gemini API, native (`generateContent`), streamed
//! (`:streamGenerateContent?alt=sse`). Read on 2026-11-25 from Google's
//! documentation (aistudio.google.com/docs, the API reference of
//! `streamGenerateContent` and `models.list`, the thought-signature and
//! function-calling guides for generateContent).
//!
//! Why the native API and not Google's OpenAI-compatible endpoint, which
//! the chat-completions adapter could drive: Gemini 3 and 4 put an opaque
//! `thoughtSignature` on the first function call of each step, and a
//! request that does not send it back in that same part fails with a 400
//! during a tool loop. The native format documents exactly where it is and
//! how to return it; the compatible endpoint's page says Gemini 3 supports
//! signatures there but does not document the field, so the adapter would
//! depend on an undocumented shape. Here the model's parts are kept as they
//! came (`RawTurn`) and sent back unchanged to the same model; history from
//! another brain gets Google's documented placeholder signature
//! (`skip_thought_signature_validator`).
//!
//! - Endpoint `https://generativelanguage.googleapis.com/v1beta`, key in the
//!   `x-goog-api-key` header (never in the URL).
//! - `systemInstruction` (text), `contents` (`user` / `model` turns of
//!   parts: `text`, `inlineData {mimeType, data}`, `functionCall {id, name,
//!   args}`, `functionResponse {id, name, response}`), `tools:
//!   [{functionDeclarations: [{name, description, parametersJsonSchema}]}]`
//!   (JSON Schema, which our tool schemas are; mutually exclusive with the
//!   OpenAPI-subset `parameters`), `toolConfig.functionCallingConfig.mode
//!   AUTO`, `generationConfig {maxOutputTokens, thinkingConfig
//!   {thinkingLevel}}`.
//! - Web: Google Search grounding together with function declarations is a
//!   Preview on Gemini 3 for generateContent, with no REST example; this
//!   brain therefore gets the app's own `web_search` / `web_fetch` tools,
//!   like the local model (`ChatRequest::web` is ignored here).
//! - Images: `inlineData`, PNG, JPEG, WebP (HEIC, HEIF; no GIF), 20 MB per
//!   request in all.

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

pub const BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta";
/// The pinned host the key is sent to.
pub const HOST: &str = "generativelanguage.googleapis.com";
/// Google's documented value for a function call that carries no signature
/// of the current model (a history written by another brain).
pub const SKIP_SIGNATURE: &str = "skip_thought_signature_validator";
/// Image types the Gemini API reads inline.
pub const IMAGE_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];
/// Inline bytes per request (all of it, text included), per the image
/// understanding guide.
pub const MAX_INLINE_BYTES: usize = 20 * 1024 * 1024;

fn user_parts(text: &str, images: &[crate::message::ImagePart], budget: &mut usize) -> Vec<Value> {
    let mut parts = Vec::new();
    for i in images {
        let b64 = i.base64();
        if !IMAGE_TYPES.contains(&i.media_type.as_str()) || b64.len() > *budget {
            parts.push(json!({"text": "[An image was attached here, but its type or size is not one this API accepts.]"}));
            continue;
        }
        *budget -= b64.len();
        parts.push(json!({"inlineData": {"mimeType": i.media_type, "data": b64}}));
    }
    parts.push(json!({"text": text}));
    parts
}

/// The `contents` array. A model turn of this very model is replayed as it
/// came (its signatures included); any other gets the placeholder
/// signature on its first call.
pub fn contents_json(messages: &[Message], model: &str) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut results: Vec<Value> = Vec::new();
    let mut budget = MAX_INLINE_BYTES - 1024 * 1024;
    let flush = |out: &mut Vec<Value>, results: &mut Vec<Value>| {
        if !results.is_empty() {
            out.push(json!({"role": "user", "parts": std::mem::take(results)}));
        }
    };
    // The images of the latest turns are the ones kept within the budget.
    let mut image_budget_from = messages.len();
    {
        let mut used = 0usize;
        for (i, m) in messages.iter().enumerate().rev() {
            if let Message::User { images, .. } = m {
                used += images
                    .iter()
                    .map(|x| x.data.len() * 4 / 3 + 4)
                    .sum::<usize>();
                if used > budget {
                    break;
                }
            }
            image_budget_from = i;
        }
    }
    for (i, m) in messages.iter().enumerate() {
        match m {
            Message::User {
                text,
                images,
                app_state,
            } => {
                flush(&mut out, &mut results);
                let images = if i >= image_budget_from {
                    &images[..]
                } else {
                    &[]
                };
                let rendered = crate::message::render_user_text(app_state.as_deref(), text);
                out.push(
                    json!({"role": "user", "parts": user_parts(&rendered, images, &mut budget)}),
                );
            }
            Message::Assistant {
                text,
                tool_calls,
                raw,
            } => {
                flush(&mut out, &mut results);
                let replay = raw.as_ref().filter(|r| {
                    r.provider == ProviderKind::Google && r.model == model && r.content.is_array()
                });
                let parts: Vec<Value> = match replay {
                    Some(r) => r.content.as_array().cloned().unwrap_or_default(),
                    None => {
                        let mut p = Vec::new();
                        if !text.is_empty() {
                            p.push(json!({"text": text}));
                        }
                        for (n, c) in tool_calls.iter().enumerate() {
                            let args: Value = serde_json::from_str(&c.arguments)
                                .ok()
                                .filter(Value::is_object)
                                .unwrap_or_else(|| json!({}));
                            let mut part =
                                json!({"functionCall": {"id": c.id, "name": c.name, "args": args}});
                            if n == 0 {
                                part["thoughtSignature"] = json!(SKIP_SIGNATURE);
                            }
                            p.push(part);
                        }
                        p
                    }
                };
                if !parts.is_empty() {
                    out.push(json!({"role": "model", "parts": parts}));
                }
            }
            Message::Tool {
                call_id,
                name,
                content,
                is_error,
            } => {
                let response = if *is_error {
                    json!({"error": content})
                } else {
                    json!({"result": content})
                };
                results.push(
                    json!({"functionResponse": {"id": call_id, "name": name, "response": response}}),
                );
            }
        }
    }
    flush(&mut out, &mut results);
    out
}

/// A tool's JSON Schema for `parametersJsonSchema`: an object schema, the
/// `$schema` keyword left out.
fn schema(s: &Value) -> Value {
    let mut v = s.clone();
    if let Value::Object(o) = &mut v {
        o.remove("$schema");
        o.remove("title");
        o.entry("type").or_insert(json!("object"));
    }
    v
}

pub fn body(model: &str, effort: Option<&str>, req: &ChatRequest<'_>) -> Value {
    let mut b = json!({
        "systemInstruction": {"parts": [{"text": req.system}]},
        "contents": contents_json(req.messages, model),
        "generationConfig": {"maxOutputTokens": req.max_output_tokens},
    });
    if !req.tools.is_empty() {
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({"name": t.name, "description": t.description,
                       "parametersJsonSchema": schema(&t.input_schema)})
            })
            .collect();
        b["tools"] = json!([{"functionDeclarations": decls}]);
        b["toolConfig"] = json!({"functionCallingConfig": {"mode": "AUTO"}});
    }
    if let Some(e) = effort {
        b["generationConfig"]["thinkingConfig"] = json!({"thinkingLevel": e.to_ascii_uppercase()});
    }
    b
}

/// Seconds of a `google.rpc.RetryInfo` detail (`"retryDelay": "17s"`).
fn retry_delay(body: &Value) -> Option<f64> {
    body.pointer("/error/details")?
        .as_array()?
        .iter()
        .find_map(|d| {
            d.get("retryDelay")?
                .as_str()?
                .strip_suffix('s')?
                .parse::<f64>()
                .ok()
        })
}

/// Google's errors: `{error: {code, message, status, details}}`. A bad key
/// comes as 400 `API_KEY_INVALID`; `RESOURCE_EXHAUSTED` is a quota (the
/// free tier's daily limits) or a rate limit, with `RetryInfo` when Google
/// says when to retry.
pub fn classify(status: u16, retry_after: Option<f64>, body: &[u8]) -> ProviderError {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let b = http::parse_error_body(body);
    let msg = if b.message.is_empty() {
        format!("HTTP {status}")
    } else {
        b.message.clone()
    };
    let gstatus = v
        .pointer("/error/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    let text = String::from_utf8_lossy(body);
    let retry = retry_delay(&v).or(retry_after);
    if text.contains("API_KEY_INVALID") || status == 401 {
        return ProviderError::Auth(msg);
    }
    match (status, gstatus) {
        (429, _) | (_, "RESOURCE_EXHAUSTED") => {
            if msg.to_ascii_lowercase().contains("quota") {
                ProviderError::QuotaExceeded(match retry {
                    Some(s) => format!("{msg} (Google says to retry in {} s)", s.ceil()),
                    None => msg,
                })
            } else {
                ProviderError::RateLimited {
                    message: msg,
                    retry_after_secs: retry,
                }
            }
        }
        (400, "FAILED_PRECONDITION") => ProviderError::PermissionDenied(msg),
        (400, _) if msg.to_ascii_lowercase().contains("thinking") => {
            ProviderError::UnsupportedEffort {
                effort: String::new(),
                model: String::new(),
                detail: msg,
            }
        }
        _ => http::classify(status, retry, &b),
    }
}

/// Builds the answer from the stream's chunks.
#[derive(Default)]
pub struct GeminiAccumulator {
    /// The model's parts, as they came (merged across chunks), for replay.
    parts: Vec<Value>,
    text: String,
    calls: Vec<ToolCall>,
    finish: Option<String>,
    usage: Option<Usage>,
    blocked: Option<String>,
}

impl GeminiAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// One chunk (`data:` of the SSE stream); returns the visible text it
    /// adds.
    pub fn on_data(&mut self, data: &str) -> Result<Option<String>, ProviderError> {
        let v: Value = serde_json::from_str(data)
            .map_err(|e| ProviderError::Protocol(format!("unreadable chunk: {e}")))?;
        if let Some(e) = v.get("error") {
            let body = json!({"error": e}).to_string();
            let code = e.get("code").and_then(Value::as_u64).unwrap_or(500) as u16;
            return Err(classify(code, None, body.as_bytes()));
        }
        if let Some(r) = v
            .pointer("/promptFeedback/blockReason")
            .and_then(Value::as_str)
        {
            self.blocked = Some(r.to_string());
        }
        if let Some(u) = v.get("usageMetadata") {
            let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
            self.usage = Some(Usage {
                input_tokens: n("promptTokenCount"),
                output_tokens: n("candidatesTokenCount") + n("thoughtsTokenCount"),
                cached_input_tokens: u.get("cachedContentTokenCount").and_then(Value::as_u64),
            });
        }
        let Some(c) = v.pointer("/candidates/0") else {
            return Ok(None);
        };
        if let Some(f) = c.get("finishReason").and_then(Value::as_str) {
            self.finish = Some(f.to_string());
        }
        let mut visible = String::new();
        for p in c
            .pointer("/content/parts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let mut p = p.clone();
            let thought = p.get("thought").and_then(Value::as_bool) == Some(true);
            if let Some(fc) = p.get_mut("functionCall") {
                let id = match fc.get("id").and_then(Value::as_str) {
                    Some(id) if !id.is_empty() => id.to_string(),
                    _ => {
                        // Results are matched by id: one of ours, kept in
                        // the replayed part too.
                        let id = format!("call_{}", self.calls.len() + 1);
                        fc["id"] = json!(id);
                        id
                    }
                };
                self.calls.push(ToolCall {
                    id,
                    name: fc
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    arguments: fc
                        .get("args")
                        .cloned()
                        .unwrap_or_else(|| json!({}))
                        .to_string(),
                });
            } else if let Some(t) = p.get("text").and_then(Value::as_str)
                && !thought
            {
                visible.push_str(t);
            }
            self.parts.push(p);
        }
        self.text.push_str(&visible);
        Ok((!visible.is_empty()).then_some(visible))
    }

    pub fn finish(mut self, model: &str) -> Result<ChatResponse, ProviderError> {
        if let Some(r) = self.blocked.take() {
            return Ok(self.done(model, StopReason::Refusal(Some(r))));
        }
        let stop = if !self.calls.is_empty() {
            StopReason::ToolUse
        } else {
            match self.finish.as_deref() {
                Some("STOP") | None => StopReason::EndTurn,
                Some("MAX_TOKENS") => StopReason::MaxTokens,
                Some("SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII") => {
                    StopReason::Refusal(self.finish.clone())
                }
                Some("MALFORMED_FUNCTION_CALL") => {
                    return Err(ProviderError::Protocol(
                        "the model wrote a malformed function call".into(),
                    ));
                }
                Some(other) => StopReason::Other(other.to_string()),
            }
        };
        Ok(self.done(model, stop))
    }

    fn done(self, model: &str, stop: StopReason) -> ChatResponse {
        ChatResponse {
            text: self.text,
            tool_calls: self.calls,
            stop,
            usage: self.usage,
            raw: Some(RawTurn {
                provider: ProviderKind::Google,
                model: model.to_string(),
                content: Value::Array(self.parts),
            }),
            first_token_secs: None,
            load_secs: None,
            sources: Default::default(),
        }
    }
}

pub struct GoogleProvider {
    pub api_key: String,
    pub model: String,
    /// `thinkingLevel`, lower case (`minimal` … `xhigh`).
    pub effort: Option<String>,
    pub base_url: String,
    pub context_tokens: u32,
    pub policy: HttpPolicy,
    client: reqwest::Client,
}

impl GoogleProvider {
    pub fn new(api_key: String, model: String, effort: Option<String>) -> Self {
        let policy = HttpPolicy::default();
        Self {
            client: http::client(&policy, false),
            api_key,
            model,
            effort,
            base_url: BASE_URL.into(),
            context_tokens: 128_000,
            policy,
        }
    }

    #[doc(hidden)]
    pub fn with_base_url(mut self, base: &str) -> Self {
        self.base_url = base.trim_end_matches('/').to_string();
        self.client = http::client(&self.policy, true);
        self
    }
}

/// A model id that may go into the request path.
fn path_safe(model: &str) -> bool {
    !model.is_empty()
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
}

#[async_trait]
impl ChatProvider for GoogleProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Google
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn context_tokens(&self) -> u32 {
        self.context_tokens
    }

    fn sees_images(&self) -> bool {
        true
    }

    async fn complete(
        &self,
        req: &ChatRequest<'_>,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        if !path_safe(&self.model) {
            return Err(ProviderError::ModelNotFound(self.model.clone()));
        }
        let body = body(&self.model, self.effort.as_deref(), req);
        let url = format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            self.base_url, self.model
        );
        let make = || {
            self.client
                .post(&url)
                .header("x-goog-api-key", &self.api_key)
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
        let mut acc = GeminiAccumulator::new();
        let mut first: Option<f64> = None;
        let mut on_sse = |ev: SseEvent| -> Result<bool, ProviderError> {
            if let Some(t) = acc.on_data(&ev.data)? {
                first.get_or_insert_with(|| sent.elapsed().as_secs_f64());
                on_event(StreamEvent::Text(t));
            }
            Ok(false)
        };
        http::read_sse(resp, &self.policy, cancel, &mut on_sse).await?;
        let mut r = acc.finish(&self.model)?;
        r.first_token_secs = first.or_else(|| Some(sent.elapsed().as_secs_f64()));
        Ok(r)
    }
}

/// One entry of `models.list`, when it generates content.
pub fn listed_model(v: &Value) -> Option<super::catalog::ProviderModel> {
    let id = v
        .get("name")?
        .as_str()?
        .strip_prefix("models/")?
        .to_string();
    let generates = v
        .get("supportedGenerationMethods")
        .and_then(Value::as_array)
        .is_some_and(|m| m.iter().any(|x| x == "generateContent"));
    if !generates || !id.starts_with("gemini") || id.contains("image") || id.contains("tts") {
        return None;
    }
    Some(super::catalog::ProviderModel {
        display_name: v
            .get("displayName")
            .and_then(Value::as_str)
            .map(String::from),
        context_tokens: v.get("inputTokenLimit").and_then(Value::as_u64),
        ..super::catalog::ProviderModel::id_only(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::ImagePart;

    fn feed(chunks: &[&str]) -> Result<(ChatResponse, String), ProviderError> {
        let mut acc = GeminiAccumulator::new();
        let mut text = String::new();
        for c in chunks {
            if let Some(t) = acc.on_data(c)? {
                text.push_str(&t);
            }
        }
        Ok((acc.finish("gemini-4-neon")?, text))
    }

    #[test]
    fn a_text_stream() {
        let (r, t) = feed(&[
            r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"Bon"}]},"index":0}]}"#,
            r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"jour."}]},"finishReason":"STOP","index":0}],"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":3,"thoughtsTokenCount":20,"totalTokenCount":35}}"#,
        ])
        .unwrap();
        assert_eq!((t.as_str(), r.text.as_str()), ("Bonjour.", "Bonjour."));
        assert_eq!(r.stop, StopReason::EndTurn);
        assert_eq!(r.usage.unwrap().output_tokens, 23);
    }

    #[test]
    fn parallel_calls_keep_their_signature_for_the_replay() {
        // The signature is on the first call only (thought-signature guide).
        let (r, t) = feed(&[
            r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"","thought":true,"thoughtSignature":"sigA"}]}}]}"#,
            r#"{"candidates":[{"content":{"role":"model","parts":[{"functionCall":{"id":"8f2b","name":"list_voices","args":{}},"thoughtSignature":"sigB"},{"functionCall":{"name":"describe_models","args":{"family":"voice"}}}]},"finishReason":"STOP"}]}"#,
        ])
        .unwrap();
        assert_eq!(t, "");
        assert_eq!(r.stop, StopReason::ToolUse);
        assert_eq!(r.tool_calls[0].id, "8f2b");
        assert_eq!(r.tool_calls[1].id, "call_2", "an id of ours when none came");
        assert_eq!(r.tool_calls[1].arguments, r#"{"family":"voice"}"#);
        let raw = r.raw.clone().unwrap();
        // Replayed to the same model as it came, signatures included, with
        // the results grouped in one user turn matched by id.
        let msgs = vec![
            Message::user("Quelles voix ?"),
            Message::Assistant {
                text: String::new(),
                tool_calls: r.tool_calls.clone(),
                raw: Some(raw),
            },
            Message::Tool {
                call_id: "8f2b".into(),
                name: "list_voices".into(),
                content: "[]".into(),
                is_error: false,
            },
            Message::Tool {
                call_id: "call_2".into(),
                name: "describe_models".into(),
                content: "boom".into(),
                is_error: true,
            },
        ];
        let c = contents_json(&msgs, "gemini-4-neon");
        assert_eq!(c[1]["role"], "model");
        assert_eq!(c[1]["parts"][1]["thoughtSignature"], "sigB");
        assert_eq!(c[1]["parts"][2]["functionCall"]["id"], "call_2");
        assert_eq!(c[2]["role"], "user");
        assert_eq!(
            c[2]["parts"][0]["functionResponse"],
            json!({"id": "8f2b", "name": "list_voices", "response": {"result": "[]"}})
        );
        assert_eq!(
            c[2]["parts"][1]["functionResponse"]["response"],
            json!({"error": "boom"})
        );
        // Another model (or another brain's turn): the placeholder, first
        // call only.
        let c = contents_json(&msgs, "gemini-3.8-flash");
        assert_eq!(c[1]["parts"][0]["thoughtSignature"], SKIP_SIGNATURE);
        assert!(c[1]["parts"][1].get("thoughtSignature").is_none());
    }

    #[test]
    fn the_request_body() {
        let tools = vec![cs_server::ToolSpec {
            name: "list_voices".into(),
            title: None,
            description: "Lists the voices.".into(),
            input_schema: json!({"$schema": "x", "type": "object", "properties": {}}),
        }];
        let img = ImagePart {
            media_type: "image/png".into(),
            path: "/x.png".into(),
            data: std::sync::Arc::from(&b"\x89PNG"[..]),
        };
        let gif = ImagePart {
            media_type: "image/gif".into(),
            ..img.clone()
        };
        let msgs = vec![Message::user_with_images("Décris.", vec![img, gif])];
        let req = ChatRequest {
            system: "Tu es l'assistant.",
            messages: &msgs,
            tools: &tools,
            max_output_tokens: 1024,
            web: true,
        };
        let b = body("gemini-4-neon", Some("low"), &req);
        assert_eq!(
            b["systemInstruction"]["parts"][0]["text"],
            "Tu es l'assistant."
        );
        assert_eq!(
            b["contents"][0]["parts"][0],
            json!({"inlineData": {"mimeType": "image/png", "data": "iVBORw=="}})
        );
        assert!(
            b["contents"][0]["parts"][1]["text"]
                .as_str()
                .unwrap()
                .contains("not one this API accepts"),
            "no GIF"
        );
        assert_eq!(b["contents"][0]["parts"][2]["text"], "Décris.");
        let d = &b["tools"][0]["functionDeclarations"][0];
        assert_eq!(d["name"], "list_voices");
        assert!(d["parametersJsonSchema"].get("$schema").is_none());
        assert!(d.get("parameters").is_none(), "mutually exclusive");
        assert_eq!(b["toolConfig"]["functionCallingConfig"]["mode"], "AUTO");
        assert_eq!(
            b["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "LOW"
        );
        assert_eq!(b["generationConfig"]["maxOutputTokens"], 1024);
        // No Google Search tool: the app's web tools come in `tools`.
        assert!(
            !b.to_string().contains("googleSearch") && !b.to_string().contains("google_search")
        );
        assert!(
            body("m", None, &req)["generationConfig"]
                .get("thinkingConfig")
                .is_none()
        );
    }

    #[test]
    fn errors_are_typed() {
        let bad_key = br#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID","domain":"googleapis.com"}]}}"#;
        assert_eq!(classify(400, None, bad_key).kind(), "auth");
        let quota = br#"{"error":{"code":429,"message":"You exceeded your current quota, please check your plan and billing details.","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"17s"}]}}"#;
        let e = classify(429, None, quota);
        assert_eq!(e.kind(), "quota-exceeded");
        assert!(e.to_string().contains("retry in 17 s"), "{e}");
        let rate = br#"{"error":{"code":429,"message":"Too many requests.","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"3s"}]}}"#;
        assert_eq!(
            classify(429, None, rate),
            ProviderError::RateLimited {
                message: "Too many requests.".into(),
                retry_after_secs: Some(3.0)
            }
        );
        let model = br#"{"error":{"code":404,"message":"models/gemini-9 is not found for API version v1beta","status":"NOT_FOUND"}}"#;
        assert_eq!(classify(404, None, model).kind(), "model-not-found");
        let level = br#"{"error":{"code":400,"message":"Thinking level XHIGH is not supported for this model.","status":"INVALID_ARGUMENT"}}"#;
        assert_eq!(classify(400, None, level).kind(), "unsupported-effort");
        let denied = br#"{"error":{"code":403,"message":"Permission denied.","status":"PERMISSION_DENIED"}}"#;
        assert_eq!(classify(403, None, denied).kind(), "permission-denied");
        // An error inside the stream.
        let mut acc = GeminiAccumulator::new();
        let e = acc
            .on_data(r#"{"error":{"code":503,"message":"The model is overloaded.","status":"UNAVAILABLE"}}"#)
            .unwrap_err();
        assert_eq!(e.kind(), "overloaded");
    }

    #[test]
    fn the_models_list_keeps_text_models_with_their_names() {
        let v = json!({"models": [
            {"name": "models/gemini-4-neon", "displayName": "Gemini 4 Neon", "inputTokenLimit": 1048576,
             "supportedGenerationMethods": ["generateContent", "countTokens"]},
            {"name": "models/gemini-embedding-001", "supportedGenerationMethods": ["embedContent"]},
            {"name": "models/gemini-3.1-flash-lite-image", "supportedGenerationMethods": ["generateContent"]}
        ]});
        let listed: Vec<_> = v["models"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(listed_model)
            .collect();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "gemini-4-neon");
        assert_eq!(listed[0].display_name.as_deref(), Some("Gemini 4 Neon"));
        assert_eq!(listed[0].context_tokens, Some(1_048_576));
        assert!(!path_safe("../x") && !path_safe("gemini/4") && path_safe("gemini-3.8-flash"));
    }
}
