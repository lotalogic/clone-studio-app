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

//! The HTTP side: `/mcp` (MCP Streamable HTTP, token required) and
//! `/health` (no token), bound to 127.0.0.1 only.
//!
//! Security, in the order a request meets it:
//! - **Loopback only**: the socket is bound to 127.0.0.1, so other machines
//!   cannot connect at all.
//! - **Host header** must be `127.0.0.1:<port>` or `localhost:<port>`: a page
//!   whose domain an attacker re-pointed at 127.0.0.1 (DNS rebinding) sends
//!   its own domain as Host and is refused. rmcp checks it again on `/mcp`.
//! - **Origin header** must be absent: MCP clients are programs and send
//!   none, while every browser sends one on cross-site requests (CSRF) and on
//!   any POST. No CORS header is ever sent, so browsers cannot read answers.
//! - **Bearer token** on `/mcp`, compared in constant time. It is never
//!   logged; failures log only the reason.
//! - **Body size**: rmcp refuses MCP messages over [`MAX_BODY_BYTES`].
//! - Tool arguments are then validated by the tools (see `tools.rs`).

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use crate::token::{bearer, token_matches};
use crate::tools::Tools;

/// MCP messages are small JSON; the largest is a `speak` text.
pub const MAX_BODY_BYTES: usize = 256 * 1024;

/// What `/health` says: the app and its version, nothing else.
pub const APP_ID: &str = "clone-studio";

/// The current access token, shared with the app so that regenerating it
/// takes effect at once, without restarting the server.
#[derive(Clone, Default)]
pub struct TokenCell(Arc<RwLock<String>>);

impl TokenCell {
    pub fn new(token: impl Into<String>) -> Self {
        Self(Arc::new(RwLock::new(token.into())))
    }

    pub fn set(&self, token: impl Into<String>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = token.into();
    }

    pub(crate) fn matches(&self, given: &str) -> bool {
        token_matches(given, &self.0.read().unwrap_or_else(|e| e.into_inner()))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(
        "Port {0} is already in use by another program. Choose another port for the local API."
    )]
    PortInUse(u16),
    #[error("The local API could not listen on port {port}: {source}")]
    Bind {
        port: u16,
        #[source]
        source: std::io::Error,
    },
}

/// A running server. Dropping it does not stop it: call [`LocalServer::stop`].
pub struct LocalServer {
    addr: SocketAddr,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl LocalServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The MCP endpoint, e.g. `http://127.0.0.1:47615/mcp`.
    pub fn mcp_url(&self) -> String {
        mcp_url(self.addr.port())
    }

    /// False once the server stopped by itself (it only does on an error).
    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }

    /// Stops accepting requests and waits (a few seconds at most) for the
    /// ones in flight.
    pub async fn stop(self) {
        self.cancel.cancel();
        if tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .is_err()
        {
            log::warn!("the local API did not stop in time");
        }
    }
}

pub fn mcp_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/mcp")
}

#[derive(Clone)]
struct Guard {
    port: u16,
    token: TokenCell,
}

fn deny(status: StatusCode, message: &'static str) -> Response {
    let mut r = (status, message).into_response();
    if status == StatusCode::UNAUTHORIZED {
        r.headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    r
}

/// The Host header names this server: a loopback name and our port.
pub(crate) fn host_allowed(headers: &HeaderMap, port: u16) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) else {
        return false;
    };
    let Some((name, p)) = host.rsplit_once(':') else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    (name == "127.0.0.1" || name == "localhost") && p.parse::<u16>() == Ok(port)
}

/// Host and Origin checks, for every route.
async fn check_origin(State(g): State<Guard>, req: Request, next: Next) -> Response {
    if !host_allowed(req.headers(), g.port) {
        log::info!("local API: request refused, Host header not allowed");
        return deny(StatusCode::FORBIDDEN, "Forbidden: Host not allowed");
    }
    if req.headers().contains_key(header::ORIGIN) {
        log::info!("local API: request refused, it came from a web page (Origin header)");
        return deny(
            StatusCode::FORBIDDEN,
            "Forbidden: browser requests are not allowed",
        );
    }
    next.run(req).await
}

/// The bearer token, for `/mcp`.
async fn check_token(State(g): State<Guard>, req: Request, next: Next) -> Response {
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(bearer);
    match given {
        Some(t) if g.token.matches(t) => next.run(req).await,
        Some(_) => {
            log::info!("local API: request refused, wrong token");
            deny(StatusCode::UNAUTHORIZED, "Unauthorized: wrong token")
        }
        None => {
            log::info!("local API: request refused, no token");
            deny(
                StatusCode::UNAUTHORIZED,
                "Unauthorized: missing bearer token",
            )
        }
    }
}

async fn health() -> Response {
    let body = serde_json::json!({"app": APP_ID, "version": env!("CARGO_PKG_VERSION")});
    let mut r = Response::new(Body::from(body.to_string()));
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    r
}

/// The routes, for a server listening on `port`.
pub fn router(tools: Tools, port: u16, token: TokenCell, cancel: &CancellationToken) -> Router {
    router_for(tools, port, token, cancel)
}

/// [`router`] for any MCP handler: the tools as such, or wrapped
/// ([`crate::HookedTools`]). The security checks are the same.
pub fn router_for<H>(handler: H, port: u16, token: TokenCell, cancel: &CancellationToken) -> Router
where
    H: rmcp::ServerHandler + Clone + Send + Sync + 'static,
{
    let config = StreamableHttpServerConfig::default()
        // Stateless, JSON answers: no session to lose when the app restarts.
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_allowed_hosts([format!("127.0.0.1:{port}"), format!("localhost:{port}")])
        .enforce_origin_validation()
        .with_max_request_body_bytes(MAX_BODY_BYTES)
        .with_cancellation_token(cancel.child_token());
    let mcp: StreamableHttpService<H, LocalSessionManager> =
        StreamableHttpService::new(move || Ok(handler.clone()), Default::default(), config);
    let guard = Guard { port, token };
    let mcp = Router::new()
        .nest_service("/mcp", mcp)
        .layer(middleware::from_fn_with_state(guard.clone(), check_token));
    Router::new()
        .route("/health", get(health))
        .merge(mcp)
        .layer(middleware::from_fn_with_state(guard, check_origin))
}

/// Starts the server on 127.0.0.1:`port` (0: any free port, for tests).
pub async fn start(tools: Tools, port: u16, token: TokenCell) -> Result<LocalServer, StartError> {
    start_with(tools, port, token).await
}

/// [`start`] for any MCP handler (see [`router_for`]).
pub async fn start_with<H>(
    handler: H,
    port: u16,
    token: TokenCell,
) -> Result<LocalServer, StartError>
where
    H: rmcp::ServerHandler + Clone + Send + Sync + 'static,
{
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse => StartError::PortInUse(port),
            _ => StartError::Bind { port, source: e },
        })?;
    let addr = listener
        .local_addr()
        .map_err(|e| StartError::Bind { port, source: e })?;
    let cancel = CancellationToken::new();
    let app = router_for(handler, addr.port(), token, &cancel);
    let stop = cancel.clone();
    let task = tokio::spawn(async move {
        let served = axum::serve(listener, app)
            .with_graceful_shutdown(async move { stop.cancelled_owned().await })
            .await;
        if let Err(e) = served {
            log::warn!("the local API stopped: {e}");
        }
    });
    log::info!("local API listening on {}", mcp_url(addr.port()));
    Ok(LocalServer { addr, cancel, task })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_header() {
        let h = |v: &str| {
            let mut m = HeaderMap::new();
            m.insert(header::HOST, HeaderValue::from_str(v).unwrap());
            host_allowed(&m, 4000)
        };
        assert!(h("127.0.0.1:4000"));
        assert!(h("localhost:4000"));
        assert!(h("LocalHost:4000"));
        assert!(!h("127.0.0.1:4001"));
        assert!(!h("127.0.0.1"));
        assert!(!h("evil.example:4000"), "DNS rebinding");
        assert!(!h("localhost.evil.example:4000"));
        assert!(!host_allowed(&HeaderMap::new(), 4000));
    }
}
