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

//! The local provider: the managed `llama-server`, leased from the engine
//! for one request at a time (the engine's memory rule: the LLM and
//! OmniVoice are never in memory together), driven through the
//! OpenAI-compatible chat completions it serves.

use async_trait::async_trait;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::http::{self, HttpPolicy};
use super::{
    ChatProvider, ChatRequest, ChatResponse, ProviderError, ProviderEvent, ProviderKind,
    StreamEvent,
};

/// One request's hold on the local server. Dropping it releases the memory
/// rule's read lease: hold it for one request only.
pub struct LocalLease {
    pub base_url: String,
    pub api_key: String,
    /// The model id the server answers to.
    pub model: String,
    pub context_tokens: u32,
    /// Sampling fields for the request body (temperature, top_p, top_k...).
    pub sampling: Map<String, Value>,
    /// Seconds this lease waited for the model to load, if it had to.
    pub load_secs: Option<f64>,
    /// The load went ahead with little memory to spare.
    pub memory_warning: Option<cs_engine::MemoryShortfall>,
    pub guard: Box<dyn Send + Sync>,
}

/// What the local provider needs from the host (the engine in the app, a
/// plain URL in the terminal example).
#[async_trait]
pub trait LocalLlm: Send + Sync {
    /// The model that will answer (for events and the conversation).
    fn model_id(&self) -> String;
    fn context_tokens(&self) -> u32;
    /// Makes the server available (loading the model if needed, unloading
    /// OmniVoice first) and leases it for one request.
    async fn acquire(&self) -> Result<LocalLease, ProviderError>;

    /// The same, for a request nobody waits for (the prompt cache's
    /// warm-up): the host may let a voice model take the memory back
    /// meanwhile, stopping the server and failing the request.
    async fn acquire_speculative(&self) -> Result<LocalLease, ProviderError> {
        self.acquire().await
    }
}

pub struct LocalProvider {
    llm: Arc<dyn LocalLlm>,
    model_id: String,
    /// The model's thinking mode (`chat_template_kwargs.enable_thinking`):
    /// off by default, as validated by the trial (latency).
    pub thinking: bool,
    pub policy: HttpPolicy,
    client: reqwest::Client,
}

impl LocalProvider {
    pub fn new(llm: Arc<dyn LocalLlm>, thinking: bool) -> Self {
        let policy = HttpPolicy {
            // Processing a long prompt cold takes ~100 s for 11k tokens on
            // an M2 Pro (trial); the first token can come late.
            first_byte_timeout: Duration::from_secs(300),
            idle_timeout: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(5),
            // A local server that answers 503 is still loading.
            max_retries: 2,
            ..HttpPolicy::default()
        };
        Self {
            client: http::client(&policy, true),
            model_id: llm.model_id(),
            llm,
            thinking,
            policy,
        }
    }

    pub fn extra(&self, lease: &LocalLease, max_output_tokens: u32) -> Map<String, Value> {
        let mut extra = lease.sampling.clone();
        extra.insert(
            "chat_template_kwargs".into(),
            json!({"enable_thinking": self.thinking}),
        );
        extra.insert("max_tokens".into(), json!(max_output_tokens));
        // llama-server reuses the cached prefix (system prompt and tools).
        extra.insert("cache_prompt".into(), json!(true));
        extra
    }

    /// The body of a request. Every field that shapes the prompt llama-server
    /// renders (messages, tools, `chat_template_kwargs`) comes from here, for
    /// an answer and for a warm-up alike.
    pub fn request_body(&self, lease: &LocalLease, req: &ChatRequest<'_>) -> Value {
        super::openai_chat::body(&lease.model, req, &self.extra(lease, req.max_output_tokens))
    }

    /// The warm-up's body: [`Self::request_body`] answering one token. The
    /// cached prefix is the prompt's tokens, which `max_tokens` does not
    /// touch; with 0 llama-server still generates one (measured, b12588).
    pub fn warm_body(&self, lease: &LocalLease, req: &ChatRequest<'_>) -> Value {
        let mut b = self.request_body(lease, req);
        b["max_tokens"] = json!(1);
        b
    }

    fn notices(lease: &LocalLease, model: &str, on_event: &(dyn Fn(StreamEvent) + Send + Sync)) {
        if let Some(s) = &lease.memory_warning {
            on_event(StreamEvent::Notice(ProviderEvent::MemoryTight {
                model: s.model.clone(),
                needed_bytes: s.needed_bytes,
                available_bytes: s.available_bytes,
            }));
        }
        if let Some(s) = lease.load_secs {
            on_event(StreamEvent::Notice(ProviderEvent::ModelLoaded {
                model: model.to_string(),
                load_secs: s,
            }));
        }
    }
}

#[async_trait]
impl ChatProvider for LocalProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Local
    }

    fn model(&self) -> &str {
        &self.model_id
    }

    fn context_tokens(&self) -> u32 {
        self.llm.context_tokens()
    }

    async fn complete(
        &self,
        req: &ChatRequest<'_>,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        let model = self.model_id.clone();
        let acquire = self.llm.acquire();
        let lease = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            l = acquire => l?,
        };
        Self::notices(&lease, &model, on_event);
        let body = self.request_body(&lease, req);
        let mut r = super::openai_chat::stream_chat(
            &self.client,
            &lease.base_url,
            Some(&lease.api_key),
            &body,
            &self.policy,
            on_event,
            cancel,
        )
        .await?;
        r.load_secs = lease.load_secs;
        drop(lease);
        Ok(r)
    }

    /// One token over the prompt: llama-server keeps the prompt's tokens
    /// in its slot (`cache_prompt`), and the next request reuses the common
    /// prefix. A request arriving meanwhile queues behind it in the server
    /// (one slot) and finds the prefix read: waiting was measured faster
    /// than cancelling (2026-11-27, Qwen3.5 9B, a request 10 s into a 27 s
    /// warm-up: 17.8 s against 18.3 s), and simpler.
    async fn warm(
        &self,
        req: &ChatRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Option<super::WarmReport>, ProviderError> {
        let lease = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            l = self.llm.acquire_speculative() => l?,
        };
        let body = self.warm_body(&lease, req);
        let t = std::time::Instant::now();
        let r = super::openai_chat::stream_chat(
            &self.client,
            &lease.base_url,
            Some(&lease.api_key),
            &body,
            &self.policy,
            &|_| {},
            cancel,
        )
        .await?;
        Ok(Some(super::WarmReport {
            load_secs: lease.load_secs,
            request_secs: t.elapsed().as_secs_f64(),
            usage: r.usage,
        }))
    }
}

/// A llama-server the caller started itself (the terminal example): no
/// memory rule, no loading.
pub struct FixedServer {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub context_tokens: u32,
    pub sampling: Map<String, Value>,
}

#[async_trait]
impl LocalLlm for FixedServer {
    fn model_id(&self) -> String {
        self.model.clone()
    }

    fn context_tokens(&self) -> u32 {
        self.context_tokens
    }

    async fn acquire(&self) -> Result<LocalLease, ProviderError> {
        Ok(LocalLease {
            base_url: self.base_url.clone(),
            api_key: self.api_key.clone(),
            model: self.model.clone(),
            context_tokens: self.context_tokens,
            sampling: self.sampling.clone(),
            load_secs: None,
            memory_warning: None,
            guard: Box::new(()),
        })
    }
}

/// Sampling fields of a local model, for the request body.
pub fn sampling_json(s: &cs_engine::Sampling) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("temperature".into(), json!(s.temperature));
    m.insert("top_p".into(), json!(s.top_p));
    m.insert("top_k".into(), json!(s.top_k));
    m.insert("min_p".into(), json!(s.min_p));
    if let Some(p) = s.presence_penalty {
        m.insert("presence_penalty".into(), json!(p));
    }
    m
}

/// The app's local model: the engine's managed `llama-server`, under its
/// memory rule (OmniVoice is unloaded while a request runs).
pub struct EngineLlm {
    pub engine: Arc<cs_engine::Engine>,
}

#[async_trait]
impl LocalLlm for EngineLlm {
    fn model_id(&self) -> String {
        self.engine.active_llm_model().id.to_string()
    }

    fn context_tokens(&self) -> u32 {
        self.engine.active_llm_model().context_size
    }

    async fn acquire(&self) -> Result<LocalLease, ProviderError> {
        Ok(lease_of(self.session().await?))
    }

    async fn acquire_speculative(&self) -> Result<LocalLease, ProviderError> {
        Ok(lease_of(self.session().await?.yield_memory()))
    }
}

impl EngineLlm {
    async fn session(&self) -> Result<cs_engine::LlmSession, ProviderError> {
        self.engine.llm_session().await.map_err(|e| match e {
            cs_engine::EngineError::LlmInsufficientMemory(s) => {
                ProviderError::InsufficientMemory(s)
            }
            e => ProviderError::Local(e.to_string()),
        })
    }
}

fn lease_of(session: cs_engine::LlmSession) -> LocalLease {
    {
        let ep = &session.endpoint;
        LocalLease {
            base_url: format!("{}/v1", ep.base_url.trim_end_matches('/')),
            api_key: ep.api_key.clone(),
            model: ep.model_id.to_string(),
            context_tokens: ep.context_size,
            sampling: sampling_json(&ep.sampling),
            load_secs: ep.load_secs,
            memory_warning: session.memory_warning.clone(),
            guard: Box::new(session),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_tight_notice_shape() {
        let n = ProviderEvent::MemoryTight {
            model: "gemma".into(),
            needed_bytes: 9_500_000_000,
            available_bytes: 9_000_000_000,
        };
        assert_eq!(
            serde_json::to_value(n).unwrap(),
            json!({"kind": "memory-tight", "model": "gemma",
                "neededBytes": 9_500_000_000u64, "availableBytes": 9_000_000_000u64})
        );
    }

    struct Tight;

    #[async_trait]
    impl LocalLlm for Tight {
        fn model_id(&self) -> String {
            "m".into()
        }
        fn context_tokens(&self) -> u32 {
            1000
        }
        async fn acquire(&self) -> Result<LocalLease, ProviderError> {
            Err(ProviderError::InsufficientMemory(
                cs_engine::MemoryShortfall {
                    model: "m".into(),
                    needed_bytes: 2,
                    available_bytes: 1,
                },
            ))
        }
    }

    #[tokio::test]
    async fn a_refused_load_is_an_insufficient_memory_error() {
        let p = LocalProvider::new(Arc::new(Tight), false);
        let req = ChatRequest {
            system: "s",
            messages: &[],
            tools: &[],
            max_output_tokens: 10,
            web: false,
        };
        let e = p
            .complete(&req, &|_| {}, &CancellationToken::new())
            .await
            .err()
            .unwrap();
        assert_eq!(e.kind(), "insufficient-memory");
        assert!(!e.retryable());
        assert_eq!(e.memory().unwrap().needed_bytes, 2);
    }
}
