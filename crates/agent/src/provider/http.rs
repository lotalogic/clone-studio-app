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

//! What the HTTP adapters share: the client, retries with backoff for rate
//! limits and overloads (before any output only: an answer half spoken is
//! not restarted), the mapping of error answers to [`ProviderError`], and
//! reading an SSE stream with timeouts and cancellation.

use futures_util::StreamExt;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use super::sse::{SseEvent, SseParser};
use super::{ProviderError, ProviderEvent, StreamEvent};

#[derive(Debug, Clone)]
pub struct HttpPolicy {
    pub connect_timeout: Duration,
    /// From sending to the response headers, and from the headers to the
    /// first chunk (a local model processing a long prompt is slow here).
    pub first_byte_timeout: Duration,
    /// Longest silence between two chunks once the stream has started.
    pub idle_timeout: Duration,
    /// Retries after a retryable failure (so `max_retries + 1` attempts).
    pub max_retries: u32,
    pub base_backoff: Duration,
    /// A `retry-after` longer than this is not waited for: the error is
    /// reported instead (a spend cap, or a very long limit).
    pub max_wait: Duration,
}

impl Default for HttpPolicy {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(15),
            first_byte_timeout: Duration::from_secs(120),
            idle_timeout: Duration::from_secs(90),
            max_retries: 3,
            base_backoff: Duration::from_secs(1),
            max_wait: Duration::from_secs(30),
        }
    }
}

/// A client for one provider. `loopback`: never through a system proxy
/// (the local server's key and the conversation stay on the machine).
pub fn client(policy: &HttpPolicy, loopback: bool) -> reqwest::Client {
    let mut b = reqwest::Client::builder()
        .user_agent(concat!("clone-studio/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(policy.connect_timeout);
    if loopback {
        b = b.no_proxy();
    }
    // Only fails if the TLS backend cannot initialise; the default client
    // has the same settings minus the timeout.
    b.build().unwrap_or_default()
}

/// The useful parts of an error body. Anthropic: `{"type":"error","error":
/// {"type","message"}}`; OpenAI and llama-server: `{"error":{"message",
/// "type","code","param"}}`; anything else: the text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ErrorBody {
    pub message: String,
    pub kind: Option<String>,
    pub code: Option<String>,
    pub param: Option<String>,
}

pub fn parse_error_body(body: &[u8]) -> ErrorBody {
    let text = || {
        String::from_utf8_lossy(body)
            .trim()
            .chars()
            .take(400)
            .collect::<String>()
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return ErrorBody {
            message: text(),
            ..ErrorBody::default()
        };
    };
    let e = v.get("error").unwrap_or(&v);
    let s = |k: &str| e.get(k).and_then(|x| x.as_str()).map(String::from);
    let message = s("message")
        .or_else(|| e.as_str().map(String::from))
        .unwrap_or_else(text);
    ErrorBody {
        message,
        kind: s("type"),
        code: s("code").or_else(|| {
            e.get("code")
                .and_then(|c| c.as_i64())
                .map(|c| c.to_string())
        }),
        param: s("param"),
    }
}

/// Codes that mean the account cannot pay, not that it is going too fast.
fn is_quota(b: &ErrorBody) -> bool {
    let code = b.code.as_deref().unwrap_or("");
    let kind = b.kind.as_deref().unwrap_or("");
    matches!(
        code,
        "insufficient_quota"
            | "credit_balance_exhausted"
            | "organization_spend_limit_exceeded"
            | "project_spend_limit_exceeded"
            | "organization_usage_limit_exceeded"
            | "billing_hard_limit_reached"
    ) || kind == "billing_error"
        || kind == "insufficient_quota"
        // Anthropic answers an empty balance with a plain 400
        // `invalid_request_error`; only its message says what it is
        // (seen on 2026-11-20: "Your credit balance is too low to access
        // the Anthropic API.").
        || b.message.to_ascii_lowercase().contains("credit balance")
}

/// Whether a 400 is about the effort / reasoning setting.
pub fn mentions_effort(b: &ErrorBody) -> bool {
    let param = b.param.as_deref().unwrap_or("").to_ascii_lowercase();
    let msg = b.message.to_ascii_lowercase();
    param.contains("effort")
        || param.contains("reasoning")
        || msg.contains("effort")
        || msg.contains("reasoning_effort")
        || msg.contains("reasoning.effort")
}

/// The provider-neutral mapping of an HTTP error answer.
pub fn classify(status: u16, retry_after_secs: Option<f64>, b: &ErrorBody) -> ProviderError {
    let msg = if b.message.is_empty() {
        format!("HTTP {status}")
    } else {
        b.message.clone()
    };
    match status {
        401 => ProviderError::Auth(msg),
        402 => ProviderError::QuotaExceeded(msg),
        403 => ProviderError::PermissionDenied(msg),
        404 => ProviderError::ModelNotFound(msg),
        408 => ProviderError::Timeout(msg),
        413 => ProviderError::InvalidRequest(format!("the conversation is too large ({msg})")),
        400 | 429 if is_quota(b) => ProviderError::QuotaExceeded(msg),
        429 => ProviderError::RateLimited {
            message: msg,
            retry_after_secs,
        },
        529 | 503 => ProviderError::Overloaded(msg),
        s if s >= 500 => ProviderError::Server(msg),
        _ => ProviderError::InvalidRequest(msg),
    }
}

/// `retry-after` in seconds (the HTTP-date form is not used by these APIs).
fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<f64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
}

fn transport_error(e: &reqwest::Error) -> ProviderError {
    // The error's Display never includes request headers (no key).
    if e.is_timeout() {
        ProviderError::Timeout(e.to_string())
    } else {
        ProviderError::Network(e.to_string())
    }
}

/// Error body cap: an error page can be large.
const MAX_ERROR_BODY: usize = 64 * 1024;

async fn error_body(resp: reqwest::Response) -> Vec<u8> {
    let mut out = Vec::new();
    let mut s = resp.bytes_stream();
    while let Some(Ok(chunk)) = s.next().await {
        out.extend_from_slice(&chunk);
        if out.len() >= MAX_ERROR_BODY {
            break;
        }
    }
    out
}

/// Maps an error answer: status, `retry-after` seconds, body.
pub type ClassifyFn = dyn Fn(u16, Option<f64>, &[u8]) -> ProviderError + Send + Sync;

/// Sends a request built by `make` until it gets a success status, retrying
/// retryable failures with backoff (honouring `retry-after`). `classify_err`
/// maps an error answer (status, retry-after, body). Returns the response
/// and when it was sent.
pub async fn send_with_retry(
    make: &(dyn Fn() -> reqwest::RequestBuilder + Send + Sync),
    policy: &HttpPolicy,
    cancel: &CancellationToken,
    on_event: &(dyn Fn(StreamEvent) + Send + Sync),
    classify_err: &ClassifyFn,
) -> Result<(reqwest::Response, Instant), ProviderError> {
    let mut attempt = 0u32;
    loop {
        if cancel.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let sent = Instant::now();
        let send = tokio::time::timeout(policy.first_byte_timeout, make().send());
        let result = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            r = send => r,
        };
        let err = match result {
            Err(_) => ProviderError::Timeout(format!(
                "no answer within {} s",
                policy.first_byte_timeout.as_secs()
            )),
            Ok(Err(e)) => transport_error(&e),
            Ok(Ok(resp)) if resp.status().is_success() => return Ok((resp, sent)),
            Ok(Ok(resp)) => {
                let status = resp.status().as_u16();
                let after = retry_after(resp.headers());
                let body = error_body(resp).await;
                classify_err(status, after, &body)
            }
        };
        if !err.retryable() || attempt >= policy.max_retries {
            return Err(err);
        }
        let wait = match &err {
            ProviderError::RateLimited {
                retry_after_secs: Some(s),
                ..
            } => {
                let w = Duration::from_secs_f64(*s);
                if w > policy.max_wait {
                    return Err(err);
                }
                w.max(policy.base_backoff)
            }
            _ => (policy.base_backoff * 2u32.pow(attempt.min(5))).min(policy.max_wait),
        };
        attempt += 1;
        log::info!(
            "assistant provider: {} ({}), retry {attempt} in {:.1} s",
            err.kind(),
            err,
            wait.as_secs_f64()
        );
        on_event(StreamEvent::Notice(ProviderEvent::Retrying {
            attempt,
            wait_secs: wait.as_secs_f64(),
            reason: err.kind().to_string(),
        }));
        tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

/// Reads an SSE body, handing each event to `on_sse` until it returns
/// `Ok(true)` (done) or the stream ends. A silence longer than the policy's
/// timeouts, a broken connection or a cancel ends it with an error.
pub async fn read_sse(
    resp: reqwest::Response,
    policy: &HttpPolicy,
    cancel: &CancellationToken,
    on_sse: &mut (dyn FnMut(SseEvent) -> Result<bool, ProviderError> + Send),
) -> Result<(), ProviderError> {
    let mut stream = resp.bytes_stream();
    let mut parser = SseParser::new();
    let mut first = true;
    loop {
        let wait = if first {
            policy.first_byte_timeout
        } else {
            policy.idle_timeout
        };
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            n = tokio::time::timeout(wait, stream.next()) => n,
        };
        let chunk = match next {
            Err(_) => {
                return Err(ProviderError::Interrupted(format!(
                    "no data for {} s",
                    wait.as_secs()
                )));
            }
            Ok(None) => {
                for ev in parser.finish() {
                    if on_sse(ev)? {
                        return Ok(());
                    }
                }
                return Ok(());
            }
            Ok(Some(Err(e))) => return Err(ProviderError::Interrupted(e.to_string())),
            Ok(Some(Ok(c))) => c,
        };
        first = false;
        let events = parser.push(&chunk).map_err(ProviderError::Protocol)?;
        for ev in events {
            if on_sse(ev)? {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_bodies_of_each_api() {
        let a = parse_error_body(
            br#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"},"request_id":"req_1"}"#,
        );
        assert_eq!(a.message, "Overloaded");
        assert_eq!(a.kind.as_deref(), Some("overloaded_error"));
        let o = parse_error_body(
            br#"{"error":{"message":"Unsupported value: 'none'","type":"invalid_request_error","param":"reasoning.effort","code":"unsupported_value"}}"#,
        );
        assert_eq!(o.param.as_deref(), Some("reasoning.effort"));
        assert!(mentions_effort(&o));
        let l = parse_error_body(
            br#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#,
        );
        assert_eq!(l.code.as_deref(), Some("503"));
        assert_eq!(
            parse_error_body(b"<html>Bad gateway</html>").message,
            "<html>Bad gateway</html>"
        );
    }

    #[test]
    fn statuses_map_to_kinds() {
        let b = |code: Option<&str>| ErrorBody {
            message: "m".into(),
            code: code.map(String::from),
            ..ErrorBody::default()
        };
        assert_eq!(classify(401, None, &b(None)).kind(), "auth");
        assert_eq!(classify(429, Some(2.0), &b(None)).kind(), "rate-limited");
        let low = parse_error_body(
            br#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API. Please go to Plans & Billing to upgrade or purchase credits."}}"#,
        );
        assert_eq!(classify(400, None, &low).kind(), "quota-exceeded");
        assert_eq!(
            classify(429, None, &b(Some("insufficient_quota"))).kind(),
            "quota-exceeded"
        );
        assert_eq!(classify(529, None, &b(None)).kind(), "overloaded");
        assert_eq!(classify(503, None, &b(None)).kind(), "overloaded");
        assert_eq!(classify(500, None, &b(None)).kind(), "server");
        assert_eq!(classify(404, None, &b(None)).kind(), "model-not-found");
        assert_eq!(classify(400, None, &b(None)).kind(), "invalid-request");
        assert!(classify(529, None, &b(None)).retryable());
        assert!(!classify(401, None, &b(None)).retryable());
        assert!(!classify(429, None, &b(Some("credit_balance_exhausted"))).retryable());
    }
}
