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
//! Known names kept from models ([`cs_server::pseudonyms`]): wrappers that
//! replace them by pseudonyms in everything a brain reads and restore them
//! in everything it writes, before it is shown, said or run.
//!
//! One guard for every path to a model: the chat providers
//! ([`NameGuard::provider`]), the vendors' command-line agents
//! ([`NameGuard::brain`]; their tool calls go through the private MCP,
//! mapped by `cs_server::HookedTools`), and the interpreter's model
//! ([`NameGuard::backend`]). Whether names are replaced is decided on each
//! request from the user's level and the brain that answers: real names
//! reach the app's own local model only, and only at the level that allows
//! it.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use cs_server::pseudonyms::{PrivacyLevel, Pseudonyms};
use tokio_util::sync::CancellationToken;

use crate::delegated::{DelegatedBrain, DelegatedEvent, DelegatedRequest, DelegatedResponse};
use crate::interpreter::{Backend, BackendError, Prompt};
use crate::message::Message;
use crate::provider::{
    ChatProvider, ChatRequest, ChatResponse, ProviderError, ProviderKind, StreamEvent, WarmReport,
};

/// The session's names and the user's level, read at each request.
#[derive(Clone)]
pub struct NameGuard {
    pub names: Arc<Pseudonyms>,
    pub level: Arc<dyn Fn() -> PrivacyLevel + Send + Sync>,
}

impl NameGuard {
    pub fn new(
        names: Arc<Pseudonyms>,
        level: impl Fn() -> PrivacyLevel + Send + Sync + 'static,
    ) -> Self {
        Self {
            names,
            level: Arc::new(level),
        }
    }

    /// Names are replaced for a brain of that kind now.
    pub fn applies(&self, kind: ProviderKind) -> bool {
        (self.level)().pseudonymise(kind == ProviderKind::Local)
    }

    pub fn provider(&self, inner: Arc<dyn ChatProvider>) -> Arc<dyn ChatProvider> {
        Arc::new(GuardedProvider {
            inner,
            guard: self.clone(),
        })
    }

    pub fn brain<'a>(&self, inner: &'a dyn DelegatedBrain) -> GuardedBrain<'a> {
        GuardedBrain {
            inner,
            guard: self.clone(),
        }
    }

    /// The interpreter's model is a vendor's (never the local one): names
    /// are always replaced.
    pub fn backend<B: Backend>(&self, inner: B) -> GuardedBackend<B> {
        GuardedBackend {
            inner,
            names: self.names.clone(),
        }
    }

    fn message_out(&self, m: &Message) -> Message {
        let n = &self.names;
        match m {
            Message::User {
                text,
                images,
                app_state,
            } => Message::User {
                text: n.outbound(text),
                images: images.clone(),
                app_state: app_state.as_deref().map(|s| n.outbound(s)),
            },
            Message::Assistant {
                text,
                tool_calls,
                raw,
            } => Message::Assistant {
                text: n.outbound(text),
                tool_calls: tool_calls
                    .iter()
                    .map(|c| crate::message::ToolCall {
                        arguments: n.outbound(&c.arguments),
                        ..c.clone()
                    })
                    .collect(),
                // As the provider returned it: what it wrote, pseudonyms
                // included, replayed unchanged.
                raw: raw.clone(),
            },
            Message::Tool {
                call_id,
                name,
                content,
                is_error,
            } => Message::Tool {
                call_id: call_id.clone(),
                name: name.clone(),
                content: n.outbound(content),
                is_error: *is_error,
            },
        }
    }
}

/// Streamed text with names restored; a piece that may end inside a
/// pseudonym (`P`, `D1` before a `2`) is held until the next one.
struct Restorer<'a> {
    names: &'a Pseudonyms,
    held: Mutex<String>,
}

impl<'a> Restorer<'a> {
    fn new(names: &'a Pseudonyms) -> Self {
        Self {
            names,
            held: Mutex::new(String::new()),
        }
    }

    fn piece(&self, text: &str) -> Option<String> {
        let mut h = self.held.lock().unwrap_or_else(|e| e.into_inner());
        h.push_str(text);
        let ready = h.len() - Pseudonyms::pending_tail(&h);
        if ready == 0 {
            return None;
        }
        let out: String = h.drain(..ready).collect();
        Some(self.names.inbound(&out))
    }

    fn rest(&self) -> Option<String> {
        let mut h = self.held.lock().unwrap_or_else(|e| e.into_inner());
        (!h.is_empty()).then(|| self.names.inbound(&std::mem::take(&mut *h)))
    }
}

pub struct GuardedProvider {
    inner: Arc<dyn ChatProvider>,
    guard: NameGuard,
}

impl GuardedProvider {
    fn masked(&self, request: &ChatRequest<'_>) -> (String, Vec<Message>) {
        (
            self.guard.names.outbound(request.system),
            request
                .messages
                .iter()
                .map(|m| self.guard.message_out(m))
                .collect(),
        )
    }
}

#[async_trait]
impl ChatProvider for GuardedProvider {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn context_tokens(&self) -> u32 {
        self.inner.context_tokens()
    }
    fn sees_images(&self) -> bool {
        self.inner.sees_images()
    }

    async fn complete(
        &self,
        request: &ChatRequest<'_>,
        on_event: &(dyn Fn(StreamEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<ChatResponse, ProviderError> {
        if !self.guard.applies(self.inner.kind()) {
            return self.inner.complete(request, on_event, cancel).await;
        }
        let names = &self.guard.names;
        let (system, messages) = self.masked(request);
        let masked = ChatRequest {
            system: &system,
            messages: &messages,
            ..*request
        };
        let restorer = Restorer::new(names);
        let wrapped = |ev: StreamEvent| match ev {
            StreamEvent::Text(t) => {
                if let Some(t) = restorer.piece(&t) {
                    on_event(StreamEvent::Text(t));
                }
            }
            other => on_event(other),
        };
        let r = self.inner.complete(&masked, &wrapped, cancel).await;
        if let Some(t) = restorer.rest() {
            on_event(StreamEvent::Text(t));
        }
        let mut r = r?;
        r.text = names.inbound(&r.text);
        for c in &mut r.tool_calls {
            c.arguments = names.inbound_json_text(&c.arguments);
        }
        Ok(r)
    }

    async fn warm(
        &self,
        request: &ChatRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Option<WarmReport>, ProviderError> {
        if !self.guard.applies(self.inner.kind()) {
            return self.inner.warm(request, cancel).await;
        }
        // The same prefix as the requests that follow, names replaced.
        let (system, messages) = self.masked(request);
        let masked = ChatRequest {
            system: &system,
            messages: &messages,
            ..*request
        };
        self.inner.warm(&masked, cancel).await
    }
}

pub struct GuardedBrain<'a> {
    inner: &'a dyn DelegatedBrain,
    guard: NameGuard,
}

#[async_trait]
impl DelegatedBrain for GuardedBrain<'_> {
    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }
    fn model(&self) -> &str {
        self.inner.model()
    }
    fn sees_images(&self) -> bool {
        self.inner.sees_images()
    }

    async fn run(
        &self,
        req: &DelegatedRequest<'_>,
        on_event: &(dyn Fn(DelegatedEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<DelegatedResponse, ProviderError> {
        if !self.guard.applies(self.inner.kind()) {
            return self.inner.run(req, on_event, cancel).await;
        }
        let names = &self.guard.names;
        let system = names.outbound(req.system);
        let user_text = names.outbound(req.user_text);
        let masked = DelegatedRequest {
            system: &system,
            user_text: &user_text,
            ..*req
        };
        let restorer = Restorer::new(names);
        let wrapped = |ev: DelegatedEvent| match ev {
            DelegatedEvent::Text(t) => {
                if let Some(t) = restorer.piece(&t) {
                    on_event(DelegatedEvent::Text(t));
                }
            }
            other => on_event(other),
        };
        let r = self.inner.run(&masked, &wrapped, cancel).await;
        if let Some(t) = restorer.rest() {
            on_event(DelegatedEvent::Text(t));
        }
        let mut r = r?;
        r.text = names.inbound(&r.text);
        Ok(r)
    }
}

pub struct GuardedBackend<B> {
    inner: B,
    names: Arc<Pseudonyms>,
}

#[async_trait]
impl<B: Backend> Backend for GuardedBackend<B> {
    fn name(&self) -> String {
        self.inner.name()
    }

    async fn interpret(
        &self,
        prompt: &Prompt,
        cancel: &CancellationToken,
    ) -> Result<String, BackendError> {
        let masked = Prompt {
            system: self.names.outbound(&prompt.system),
            user: self.names.outbound(&prompt.user),
        };
        let answer = self.inner.interpret(&masked, cancel).await?;
        Ok(self.names.inbound_json_text(&answer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::ToolCall;
    use crate::provider::StopReason;

    /// A provider that records what it was sent and answers with
    /// pseudonyms, streamed in pieces cut inside one.
    struct Recording {
        kind: ProviderKind,
        sent: Mutex<String>,
    }

    #[async_trait]
    impl ChatProvider for Recording {
        fn kind(&self) -> ProviderKind {
            self.kind
        }
        fn model(&self) -> &str {
            "m"
        }
        fn context_tokens(&self) -> u32 {
            8000
        }
        async fn complete(
            &self,
            request: &ChatRequest<'_>,
            on_event: &(dyn Fn(StreamEvent) + Send + Sync),
            _cancel: &CancellationToken,
        ) -> Result<ChatResponse, ProviderError> {
            *self.sent.lock().unwrap() = format!("{} {:?}", request.system, request.messages);
            for piece in ["Sent to P", "2", ", told P1."] {
                on_event(StreamEvent::Text(piece.into()));
            }
            Ok(ChatResponse {
                text: "Sent to P2, told P1.".into(),
                tool_calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "speak".into(),
                    arguments: r#"{"text":"Hello P1","voice":"P2"}"#.into(),
                }],
                stop: StopReason::EndTurn,
                usage: None,
                raw: None,
                first_token_secs: None,
                load_secs: None,
                sources: Default::default(),
            })
        }
    }

    fn guard(level: PrivacyLevel) -> NameGuard {
        let names = Arc::new(Pseudonyms::default());
        names.person("Alice");
        names.person("Alice Taylor");
        names.discussion("Bob Miller");
        NameGuard::new(names, move || level)
    }

    async fn turn(g: &NameGuard, kind: ProviderKind) -> (String, String, ChatResponse) {
        let inner = Arc::new(Recording {
            kind,
            sent: Mutex::new(String::new()),
        });
        let p = g.provider(inner.clone());
        let messages = vec![
            Message::user_with_state(
                "Send Alice Taylor the note",
                Vec::new(),
                Some("<app_state>{\"voice\":\"Alice\"}</app_state>".into()),
            ),
            Message::Assistant {
                text: "Which voice for alice taylor?".into(),
                tool_calls: vec![ToolCall {
                    id: "c0".into(),
                    name: "list_voices".into(),
                    arguments: "{}".into(),
                }],
                raw: None,
            },
            Message::Tool {
                call_id: "c0".into(),
                name: "list_voices".into(),
                content: "{\"voices\":[\"Alice\"],\"open\":\"Bob Miller\"}".into(),
                is_error: false,
            },
        ];
        let request = ChatRequest {
            system: "The user is talking with Alice.",
            messages: &messages,
            tools: &[],
            max_output_tokens: 100,
            web: false,
        };
        let shown = Mutex::new(String::new());
        let r = p
            .complete(
                &request,
                &|e| {
                    if let StreamEvent::Text(t) = e {
                        shown.lock().unwrap().push_str(&t);
                    }
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let sent = inner.sent.lock().unwrap().clone();
        (sent, shown.into_inner().unwrap(), r)
    }

    #[tokio::test]
    async fn a_hosted_brain_reads_pseudonyms_and_its_answer_gets_the_names_back() {
        for level in PrivacyLevel::ALL {
            let g = guard(level);
            let (sent, shown, r) = turn(&g, ProviderKind::Anthropic).await;
            for name in ["Alice", "alice", "Taylor", "Bob", "Miller"] {
                assert!(!sent.contains(name), "{level:?} {name}: {sent}");
            }
            assert!(
                sent.contains("P2 the note") && sent.contains("D1"),
                "{sent}"
            );
            assert_eq!(shown, "Sent to Alice Taylor, told Alice.");
            assert_eq!(r.text, "Sent to Alice Taylor, told Alice.");
            assert_eq!(
                r.tool_calls[0].arguments,
                r#"{"text":"Hello Alice","voice":"Alice Taylor"}"#
            );
        }
    }

    #[tokio::test]
    async fn real_names_reach_the_local_model_only_at_the_local_level() {
        let (sent, _, _) = turn(&guard(PrivacyLevel::LocalModel), ProviderKind::Local).await;
        assert!(sent.contains("Send Alice Taylor the note"), "{sent}");
        let (sent, _, _) = turn(&guard(PrivacyLevel::Strict), ProviderKind::Local).await;
        assert!(!sent.contains("Alice"), "{sent}");
        // A custom endpoint is not the app's local model, even on loopback.
        let (sent, _, _) = turn(&guard(PrivacyLevel::LocalModel), ProviderKind::Custom).await;
        assert!(!sent.contains("Alice"), "{sent}");
    }

    struct Echo(Mutex<String>);

    #[async_trait]
    impl Backend for Echo {
        fn name(&self) -> String {
            "echo".into()
        }
        async fn interpret(
            &self,
            prompt: &Prompt,
            _cancel: &CancellationToken,
        ) -> Result<String, BackendError> {
            *self.0.lock().unwrap() = format!("{} {}", prompt.system, prompt.user);
            Ok(r#"{"start":"open_discussion","args":{"person":"P2"}}"#.into())
        }
    }

    #[tokio::test]
    async fn the_interpreter_never_reads_a_known_name() {
        // Whatever the level: the interpreter is a vendor's model.
        let g = guard(PrivacyLevel::LocalModel);
        let b = g.backend(Echo(Mutex::new(String::new())));
        let answer = b
            .interpret(
                &Prompt {
                    system: "rules".into(),
                    user: "open the discussion with Alice Taylor".into(),
                },
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert!(!b.inner.0.lock().unwrap().contains("Alice"));
        assert!(answer.contains("\"person\":\"Alice Taylor\""), "{answer}");
    }
}
