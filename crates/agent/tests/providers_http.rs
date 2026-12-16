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

//! The provider adapters over real HTTP, against a scripted server on
//! 127.0.0.1 that replays recorded-style answers: retries, errors, streams
//! cut in the middle, model listing. No real service is contacted.

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use cs_agent::provider::anthropic::AnthropicProvider;
use cs_agent::provider::catalog::{self, CustomProvider};
use cs_agent::provider::openai_responses::OpenAiProvider;
use cs_agent::provider::{ChatRequest, ProviderEvent, StopReason, StreamEvent};
use cs_agent::{ChatProvider, Message, ProviderConfig, ProviderKind};
use futures_util::StreamExt;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    /// Sent one by one with a short pause, so the client sees them split.
    chunks: Vec<String>,
    /// Abort the connection after the chunks.
    cut: bool,
}

fn ok_sse(body: &str, chunk: usize) -> Reply {
    let bytes = body.as_bytes();
    Reply {
        status: 200,
        headers: vec![("content-type", "text/event-stream")],
        chunks: bytes
            .chunks(chunk)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect(),
        cut: false,
    }
}

fn err(status: u16, body: &str, headers: Vec<(&'static str, &'static str)>) -> Reply {
    Reply {
        status,
        headers,
        chunks: vec![body.to_string()],
        cut: false,
    }
}

/// Each request: URI, headers, body.
type Seen = Arc<Mutex<Vec<(String, Vec<(String, String)>, String)>>>;

#[derive(Clone, Default)]
struct Script {
    replies: Arc<Mutex<VecDeque<Reply>>>,
    seen: Seen,
}

async fn handle(State(s): State<Script>, req: Request) -> Response {
    let uri = req.uri().to_string();
    let headers: Vec<(String, String)> = req
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let body = axum::body::to_bytes(req.into_body(), 1 << 20)
        .await
        .unwrap();
    s.seen
        .lock()
        .unwrap()
        .push((uri, headers, String::from_utf8_lossy(&body).into_owned()));
    let r = s
        .replies
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| err(500, "no more replies", vec![]));
    let cut = r.cut;
    let stream = futures_util::stream::iter(r.chunks.into_iter().map(Ok::<_, std::io::Error>))
        .then(|c| async move {
            tokio::time::sleep(Duration::from_millis(2)).await;
            c
        })
        .chain(futures_util::stream::iter(
            cut.then(|| Err(std::io::Error::other("cut"))),
        ));
    let mut resp = Response::new(Body::from_stream(stream));
    *resp.status_mut() = StatusCode::from_u16(r.status).unwrap();
    for (k, v) in r.headers {
        resp.headers_mut().insert(k, v.parse().unwrap());
    }
    resp
}

async fn serve(replies: Vec<Reply>) -> (String, Script) {
    let s = Script::default();
    s.replies.lock().unwrap().extend(replies);
    let app = Router::new().fallback(handle).with_state(s.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), s)
}

fn header(seen: &[(String, String)], k: &str) -> Option<String> {
    seen.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone())
}

type Events = Arc<Mutex<Vec<StreamEvent>>>;

fn recorder() -> (Events, impl Fn(StreamEvent) + Send + Sync) {
    let e: Events = Arc::default();
    let e2 = e.clone();
    (e, move |ev| e2.lock().unwrap().push(ev))
}

const ANTHROPIC_STREAM: &str = concat!(
    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"usage\":{\"input_tokens\":30,\"output_tokens\":1}}}\n\n",
    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "event: ping\ndata: {\"type\": \"ping\"}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Bonjour, \"}}\n\n",
    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"élève !\"}}\n\n",
    "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":7}}\n\n",
    "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
);

fn msgs() -> Vec<Message> {
    vec![Message::user("Salut")]
}

#[tokio::test]
async fn anthropic_streams_retries_overload_and_sends_the_right_headers() {
    let (base, s) = serve(vec![
        err(
            529,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            vec![],
        ),
        ok_sse(ANTHROPIC_STREAM, 7),
    ])
    .await;
    let mut p = AnthropicProvider::new(
        "sk-ant-test".into(),
        "claude-opus-5-5".into(),
        Some("low".into()),
    )
    .with_base_url(&base);
    p.policy.base_backoff = Duration::from_millis(10);
    let (ev, cb) = recorder();
    let m = msgs();
    let tools = cs_server::tool_specs();
    let req = ChatRequest {
        system: "S",
        messages: &m,
        tools: &tools,
        max_output_tokens: 1024,
        web: false,
    };
    let r = p
        .complete(&req, &cb, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(r.text, "Bonjour, élève !");
    assert_eq!(r.stop, StopReason::EndTurn);
    assert_eq!(r.usage.unwrap().output_tokens, 7);
    let ev = ev.lock().unwrap();
    assert!(matches!(
        ev[0],
        StreamEvent::Notice(ProviderEvent::Retrying { attempt: 1, .. })
    ));
    let text: String = ev
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Text(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Bonjour, élève !");
    let seen = s.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    let (uri, h, body) = &seen[1];
    assert_eq!(uri, "/v1/messages");
    assert_eq!(header(h, "x-api-key").as_deref(), Some("sk-ant-test"));
    assert_eq!(
        header(h, "anthropic-version").as_deref(),
        Some("2026-10-21")
    );
    assert!(header(h, "authorization").is_none());
    let b: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(b["output_config"]["effort"], "low");
    assert_eq!(b["stream"], true);
}

#[tokio::test]
async fn rate_limits_auth_and_cut_streams() {
    // A long retry-after is not waited for.
    let (base, s) = serve(vec![err(
        429,
        r#"{"type":"error","error":{"type":"rate_limit_error","message":"Too many requests"}}"#,
        vec![("retry-after", "120")],
    )])
    .await;
    let p = AnthropicProvider::new("k".into(), "m".into(), None).with_base_url(&base);
    let m = msgs();
    let req = ChatRequest {
        system: "S",
        messages: &m,
        tools: &[],
        max_output_tokens: 10,
        web: false,
    };
    let e = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e.kind(), "rate-limited");
    assert_eq!(s.seen.lock().unwrap().len(), 1);

    let (base, s) = serve(vec![err(
        401,
        r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        vec![],
    )])
    .await;
    let p = AnthropicProvider::new("bad".into(), "m".into(), None).with_base_url(&base);
    let e = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e.kind(), "auth");
    assert_eq!(
        s.seen.lock().unwrap().len(),
        1,
        "auth errors are not retried"
    );

    // The connection drops after the first text: interrupted, not retried.
    let mut cut = ok_sse(&ANTHROPIC_STREAM[..400], 50);
    cut.cut = true;
    let (base, s) = serve(vec![cut]).await;
    let p = AnthropicProvider::new("k".into(), "m".into(), None).with_base_url(&base);
    let e = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e.kind(), "interrupted");
    assert_eq!(s.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn openai_responses_tool_call_and_effort_errors() {
    let stream = concat!(
        "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_1\",\"name\":\"list_voices\",\"arguments\":\"\"}}\n\n",
        "event: response.function_call_arguments.delta\ndata: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":0,\"delta\":\"{}\"}\n\n",
        "event: response.output_item.done\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_1\",\"name\":\"list_voices\",\"arguments\":\"{}\"}}\n\n",
        "event: response.completed\ndata: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_1\",\"name\":\"list_voices\",\"arguments\":\"{}\"}],\"usage\":{\"input_tokens\":12,\"output_tokens\":5}}}\n\n",
    );
    let (base, s) = serve(vec![
        ok_sse(stream, 13),
        err(
            400,
            r#"{"error":{"message":"Unsupported value: 'none' is not supported with this model.","type":"invalid_request_error","param":"reasoning.effort","code":"unsupported_value"}}"#,
            vec![],
        ),
    ])
    .await;
    let p = OpenAiProvider::new(
        "sk-proj-x".into(),
        "gpt-6.2-astra".into(),
        Some("medium".into()),
    )
    .with_base_url(&base);
    let m = msgs();
    let tools = cs_server::tool_specs();
    let req = ChatRequest {
        system: "S",
        messages: &m,
        tools: &tools,
        max_output_tokens: 100,
        web: false,
    };
    let r = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(r.stop, StopReason::ToolUse);
    assert_eq!(r.tool_calls[0].id, "call_1");
    {
        let seen = s.seen.lock().unwrap();
        let (uri, h, body) = &seen[0];
        assert_eq!(uri, "/responses");
        assert_eq!(
            header(h, "authorization").as_deref(),
            Some("Bearer sk-proj-x")
        );
        let b: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(b["reasoning"]["effort"], "medium");
        assert_eq!(b["store"], false);
    }
    let p = OpenAiProvider::new("k".into(), "gpt-6.2-astra".into(), Some("none".into()))
        .with_base_url(&base);
    let e = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    match e {
        cs_agent::ProviderError::UnsupportedEffort { effort, model, .. } => {
            assert_eq!((effort.as_str(), model.as_str()), ("none", "gpt-6.2-astra"))
        }
        e => panic!("{e:?}"),
    }
}

#[tokio::test]
async fn custom_endpoint_chat_completions() {
    let stream = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Oui\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );
    let (base, s) = serve(vec![ok_sse(stream, 5)]).await;
    let p = CustomProvider::new(format!("{base}/v1"), Some("sek".into()), "llama3".into());
    let m = msgs();
    let req = ChatRequest {
        system: "S",
        messages: &m,
        tools: &[],
        max_output_tokens: 100,
        web: false,
    };
    let r = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(r.text, "Oui");
    let seen = s.seen.lock().unwrap();
    assert_eq!(seen[0].0, "/v1/chat/completions");
    assert_eq!(
        header(&seen[0].1, "authorization").as_deref(),
        Some("Bearer sek")
    );
}

#[tokio::test]
async fn cancel_stops_a_slow_request() {
    let mut slow = ok_sse(ANTHROPIC_STREAM, 3);
    // Many tiny chunks with pauses: long enough to cancel in the middle.
    slow.chunks = slow
        .chunks
        .into_iter()
        .flat_map(|c| vec![c, String::new()])
        .collect();
    let (base, _) = serve(vec![slow]).await;
    let p = AnthropicProvider::new("k".into(), "m".into(), None).with_base_url(&base);
    let m = msgs();
    let req = ChatRequest {
        system: "S",
        messages: &m,
        tools: &[],
        max_output_tokens: 10,
        web: false,
    };
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        c2.cancel();
    });
    let e = p.complete(&req, &|_| {}, &cancel).await.unwrap_err();
    assert_eq!(e.kind(), "cancelled");
}

#[tokio::test]
async fn model_lists_and_connection_tests() {
    let page1 = r#"{"data":[{"type":"model","id":"claude-opus-5-5","display_name":"Claude Opus 5.5","max_input_tokens":1000000,"capabilities":{"effort":{"supported":true,"low":{"supported":true},"medium":{"supported":true},"high":{"supported":true},"xhigh":{"supported":true},"max":{"supported":true}}}}],"has_more":true,"first_id":"claude-opus-5-5","last_id":"claude-opus-5-5"}"#;
    let page2 = r#"{"data":[{"type":"model","id":"claude-haiku-4-5","display_name":"Claude Haiku 4.5","capabilities":{"effort":{"supported":false}}}],"has_more":false,"first_id":"claude-haiku-4-5","last_id":"claude-haiku-4-5"}"#;
    let (base, s) = serve(vec![
        err(200, page1, vec![("content-type", "application/json")]),
        err(200, page2, vec![("content-type", "application/json")]),
        err(401, r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#, vec![]),
    ])
    .await;
    let c = CancellationToken::new();
    let models = catalog::list_models_at(ProviderKind::Anthropic, &base, Some("k"), &c)
        .await
        .unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].efforts.as_ref().unwrap().len(), 5);
    assert_eq!(models[1].efforts.as_deref(), Some(&[][..]));
    assert!(
        s.seen.lock().unwrap()[1]
            .0
            .contains("after_id=claude-opus-5-5")
    );
    let cfg = ProviderConfig {
        kind: ProviderKind::Anthropic,
        model: "claude-opus-5-5".into(),
        effort: None,
        api_key: Some("bad".into()),
        base_url: None,
        vision: false,
    };
    let t = catalog::test_connection_at(&cfg, &base, &c).await;
    assert!(!t.ok);
    assert_eq!(t.error_kind.as_deref(), Some("auth"));

    let (base, _) = serve(vec![err(
        200,
        r#"{"object":"list","data":[{"id":"gpt-6.2-astra","object":"model","created":1,"owned_by":"openai"},{"id":"gpt-5.5","object":"model","created":1,"owned_by":"openai"}]}"#,
        vec![("content-type", "application/json")],
    )])
    .await;
    let cfg = ProviderConfig {
        kind: ProviderKind::Openai,
        ..cfg
    };
    let t = catalog::test_connection_at(
        &ProviderConfig {
            api_key: Some("k".into()),
            ..cfg
        },
        &base,
        &c,
    )
    .await;
    assert!(t.ok, "{t:?}");
    assert_eq!(t.model_count, Some(2));
}

/// A server that streams one SSE event every 20 ms, forever, and reports
/// when the client went away (a write failed): what a cancelled turn must
/// cause, so the provider stops generating (and billing) at once.
async fn endless_stream(event: &'static str) -> (String, tokio::sync::oneshot::Receiver<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let (gone_tx, gone_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut sock, _) = l.accept().await.unwrap();
        // The request: headers, then a body of `content-length` bytes.
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = sock.read(&mut chunk).await.unwrap();
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf).to_lowercase();
            if let Some(end) = text.find("\r\n\r\n") {
                let len = text
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() >= end + 4 + len {
                    break;
                }
            }
            if n == 0 {
                return;
            }
        }
        sock.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n",
        )
        .await
        .unwrap();
        loop {
            let frame = format!("{:x}\r\n{event}\r\n", event.len());
            if sock.write_all(frame.as_bytes()).await.is_err() || sock.flush().await.is_err() {
                let _ = gone_tx.send(());
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    (format!("http://{addr}"), gone_rx)
}

#[tokio::test]
async fn a_cancelled_turn_closes_the_providers_connection() {
    let anthropic = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"bla \"}}\n\n";
    let chat = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"bla \"}}]}\n\n";
    let responses = "event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"bla \"}\n\n";
    for (name, event) in [
        ("anthropic", anthropic),
        ("custom", chat),
        ("openai", responses),
    ] {
        let (base, gone) = endless_stream(event).await;
        let p: Box<dyn ChatProvider> = match name {
            "anthropic" => {
                Box::new(AnthropicProvider::new("k".into(), "m".into(), None).with_base_url(&base))
            }
            "custom" => Box::new(CustomProvider::new(
                format!("{base}/v1"),
                None,
                "llama".into(),
            )),
            _ => Box::new(OpenAiProvider::new("k".into(), "m".into(), None).with_base_url(&base)),
        };
        let m = msgs();
        let req = ChatRequest {
            system: "S",
            messages: &m,
            tools: &[],
            max_output_tokens: 10,
            web: false,
        };
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        let (_texts, rec) = recorder();
        tokio::spawn(async move {
            // Mid-generation: the stream has been flowing for a while.
            tokio::time::sleep(Duration::from_millis(150)).await;
            c2.cancel();
        });
        let e = tokio::time::timeout(Duration::from_secs(5), p.complete(&req, &rec, &cancel))
            .await
            .unwrap_or_else(|_| panic!("{name}: the request did not stop"))
            .unwrap_err();
        assert_eq!(e.kind(), "cancelled", "{name}");
        drop(p);
        tokio::time::timeout(Duration::from_secs(2), gone)
            .await
            .unwrap_or_else(|_| panic!("{name}: the connection stayed open after the cancel"))
            .unwrap();
    }
}

/// Google (Gemini): the key in `x-goog-api-key` only (never in the URL),
/// the streamed answer read, a quota error typed with Google's retry time.
#[tokio::test]
async fn google_gemini_streams_with_the_key_in_a_header() {
    let stream = concat!(
        "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"Bon\"}]}}]}\n\n",
        "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"jour\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":5,\"candidatesTokenCount\":2}}\n\n",
    );
    let quota = r#"{"error":{"code":429,"message":"You exceeded your current quota.","status":"RESOURCE_EXHAUSTED","details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay":"30s"}]}}"#;
    let (base, s) = serve(vec![
        ok_sse(stream, 7),
        err(429, quota, vec![]),
        err(429, quota, vec![]),
        err(429, quota, vec![]),
        err(429, quota, vec![]),
    ])
    .await;
    let p = cs_agent::provider::google::GoogleProvider::new(
        "AIzaTEST-key".into(),
        "gemini-3.8-flash".into(),
        Some("low".into()),
    )
    .with_base_url(&base);
    let m = msgs();
    let tools = cs_server::tool_specs();
    let req = ChatRequest {
        system: "S",
        messages: &m,
        tools: &tools,
        max_output_tokens: 100,
        web: true,
    };
    let r = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(r.text, "Bonjour");
    {
        let seen = s.seen.lock().unwrap();
        let (uri, h, body) = &seen[0];
        assert_eq!(
            uri,
            "/models/gemini-3.8-flash:streamGenerateContent?alt=sse"
        );
        assert!(!uri.contains("key"), "never the key in the URL");
        assert_eq!(header(h, "x-goog-api-key").as_deref(), Some("AIzaTEST-key"));
        assert_eq!(header(h, "authorization"), None);
        let b: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(
            b["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "LOW"
        );
        assert!(
            b["tools"][0]["functionDeclarations"]
                .as_array()
                .unwrap()
                .len()
                > 10
        );
    }
    let e = p
        .complete(&req, &|_| {}, &CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(e.kind(), "quota-exceeded", "{e:?}");
    assert!(e.to_string().contains("30 s"));
}
