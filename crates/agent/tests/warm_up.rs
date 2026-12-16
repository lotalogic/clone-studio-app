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

//! The prompt cache's warm-up (`Agent::warm_up`) must make llama-server read
//! the very prompt the next turn sends, up to the user's words: one changed
//! byte before them and the cache is lost. Both requests go through the real
//! local provider to a fake llama-server on 127.0.0.1 that records the
//! bodies; everything that shapes the rendered prompt is compared.

use axum::Router;
use axum::extract::State;
use axum::response::Response;
use cs_agent::provider::local::{FixedServer, LocalProvider};
use cs_agent::{
    Agent, ChatProvider, Conversation, Message, PromptLanguage, ToolRegistry, TurnInput,
    TurnOutcome, WARM_PLACEHOLDER,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

type Seen = Arc<Mutex<Vec<Value>>>;

async fn chat(State(seen): State<Seen>, body: String) -> Response {
    seen.lock()
        .unwrap()
        .push(serde_json::from_str(&body).unwrap());
    let sse = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Bonjour.\"}}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":120,\"completion_tokens\":1,",
        "\"prompt_tokens_details\":{\"cached_tokens\":100}}}\n\n",
        "data: [DONE]\n\n"
    );
    Response::builder()
        .header("content-type", "text/event-stream")
        .body(sse.into())
        .unwrap()
}

async fn fake_llama() -> (String, Seen) {
    let seen = Seen::default();
    let app = Router::new()
        .route("/v1/chat/completions", axum::routing::post(chat))
        .with_state(seen.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}/v1"), seen)
}

fn agent(base_url: String, thinking: bool) -> Agent {
    let mut sampling = serde_json::Map::new();
    sampling.insert("temperature".into(), json!(1.0));
    sampling.insert("top_k".into(), json!(64));
    let llm = FixedServer {
        base_url,
        api_key: "k".into(),
        model: "gemma".into(),
        context_tokens: 16_384,
        sampling,
    };
    let provider: Arc<dyn ChatProvider> = Arc::new(LocalProvider::new(Arc::new(llm), thinking));
    // Real tool schemas (the web tools need no network to be listed).
    let tools = ToolRegistry::new().with(Arc::new(cs_agent::web::WebToolBox::standard(
        None,
        "en",
        Arc::default(),
    )));
    Agent::new(provider, tools)
}

fn history() -> Conversation {
    Conversation {
        messages: vec![
            Message::user("Which voices do I have?"),
            Message::Assistant {
                text: "You have one voice.".into(),
                tool_calls: vec![],
                raw: None,
            },
        ],
        ..Default::default()
    }
}

/// The body without what may differ: the user's words (the last message)
/// and the answer's length. Everything else shapes the prompt.
fn prefix_part(body: &Value) -> (Value, Value) {
    let mut b = body.clone();
    let mut messages = b["messages"].as_array().unwrap().clone();
    let last = messages.pop().unwrap();
    b["messages"] = Value::Array(messages);
    b.as_object_mut().unwrap().remove("max_tokens");
    (b, last)
}

#[tokio::test]
async fn the_warm_up_reads_the_turns_prompt_up_to_the_users_words() {
    for thinking in [false, true] {
        let (url, seen) = fake_llama().await;
        let agent = agent(url, thinking);
        let system = "You are the voice assistant.\n\nVoices:\n- a1 « Ma voix », fr, fast";
        let mut conv = history();
        let report = agent
            .warm_up(&conv, system, false, &CancellationToken::new())
            .await
            .unwrap()
            .expect("the local provider warms");
        assert_eq!(report.usage.unwrap().cached_input_tokens, Some(100));
        // The warm-up leaves the conversation alone.
        assert_eq!(conv.messages, history().messages);

        let r = agent
            .run_turn(
                &mut conv,
                TurnInput {
                    user_text: "How many voices do I have?".into(),
                    system_prompt: system.into(),
                    language: PromptLanguage::English,
                    speech: None,
                    web: false,
                    images: vec![],
                    app_state: None,
                },
                Arc::new(|_| {}),
                &CancellationToken::new(),
            )
            .await;
        assert_eq!(r.outcome, TurnOutcome::Complete);

        let bodies = seen.lock().unwrap().clone();
        assert_eq!(bodies.len(), 2);
        let (warm, warm_user) = prefix_part(&bodies[0]);
        let (turn, turn_user) = prefix_part(&bodies[1]);
        assert_eq!(
            warm, turn,
            "everything before the user's words is identical"
        );
        assert_eq!(
            warm_user,
            json!({"role": "user", "content": WARM_PLACEHOLDER})
        );
        assert_eq!(turn_user["content"], "How many voices do I have?");
        // What the prefix holds, so the comparison above means something.
        assert_eq!(
            turn["messages"][0],
            json!({"role": "system", "content": system})
        );
        assert_eq!(turn["messages"].as_array().unwrap().len(), 3);
        assert!(turn["tools"].as_array().unwrap().len() >= 2);
        assert_eq!(turn["chat_template_kwargs"]["enable_thinking"], thinking);
        assert_eq!(turn["cache_prompt"], true);
        assert_eq!(bodies[0]["max_tokens"], 1);
    }
}

/// Only the local provider fills a cache: a hosted one sends nothing.
#[tokio::test]
async fn other_providers_do_not_warm() {
    let cfg = cs_agent::ProviderConfig {
        kind: cs_agent::ProviderKind::Anthropic,
        api_key: Some("sk-test".into()),
        model: "claude-haiku".into(),
        effort: None,
        base_url: None,
        vision: false,
    };
    let provider = cs_agent::build_provider(&cfg, None).unwrap();
    let agent = Agent::new(provider, ToolRegistry::new());
    let r = agent
        .warm_up(&history(), "s", false, &CancellationToken::new())
        .await
        .unwrap();
    assert!(r.is_none());
}
