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

//! The stage's HTTP server: the page (`/stage/` and its assets) and the
//! WebSocket (`/stage/ws`), on 127.0.0.1 only, on a port of its own.
//!
//! It is a separate axum instance from the MCP local API on purpose: the
//! two have different lives (the stage is on by default and starts with
//! the app; the local API is off until the user enables it), different
//! callers (a browser page we serve, against programs) and opposite Origin
//! rules (the stage requires its own origin; the local API refuses any),
//! and separate tokens, so a leak of one grants nothing on the other.
//!
//! Checks, in order:
//! - bound to 127.0.0.1;
//! - `Host` must be `127.0.0.1:<port>` or `localhost:<port>` (DNS
//!   rebinding);
//! - `Origin`, when present, must be the stage's own
//!   (`http://127.0.0.1:<port>` or `http://localhost:<port>`); the
//!   WebSocket upgrade requires it;
//! - the WebSocket's first message must be `hello` with the stage token,
//!   within 5 s, compared in constant time; otherwise the socket closes
//!   with code 4401 (wrong or missing token), 4400 (not a hello, wrong
//!   protocol) or 4408 (too late);
//! - incoming messages are at most 64 KiB; a page silent for 60 s (pings
//!   every 20 s unanswered) is closed;
//! - responses forbid sniffing and referrers, and framing by any page but
//!   the origins the host names ([`Framing`]: the app's own webview, which
//!   shows the stage in its Assistant tab); with none named, framing is
//!   refused altogether (`frame-ancestors 'none'` and `X-Frame-Options:
//!   DENY`).

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use super::files::StaticFiles;
use super::protocol::{ClientMsg, Hello, PROTOCOL};
use super::session::Stage;
use crate::http::TokenCell;

/// Longest message a page may send.
pub const MAX_CLIENT_MESSAGE: usize = 64 * 1024;
/// The `hello` must come within this.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(20);
const SILENCE_LIMIT: Duration = Duration::from_secs(60);

/// Close codes.
pub const CLOSE_BAD_HELLO: u16 = 4400;
pub const CLOSE_UNAUTHORIZED: u16 = 4401;
pub const CLOSE_TOO_LATE: u16 = 4408;

#[derive(Debug, thiserror::Error)]
pub enum StageStartError {
    #[error("Port {0} is already in use by another program. Choose another port for the stage.")]
    PortInUse(u16),
    #[error("The stage could not listen on port {port}: {source}")]
    Bind {
        port: u16,
        #[source]
        source: std::io::Error,
    },
}

/// A running stage server. Call [`StageServer::stop`] to stop it.
pub struct StageServer {
    addr: SocketAddr,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl StageServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn is_running(&self) -> bool {
        !self.task.is_finished()
    }

    /// The page's URL with the token in the fragment (never sent in an HTTP
    /// request line, so never in a log).
    pub fn page_url(&self, token: &str) -> String {
        page_url(self.addr.port(), token)
    }

    pub async fn stop(self) {
        self.cancel.cancel();
        if tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .is_err()
        {
            log::warn!("the stage did not stop in time");
        }
    }
}

pub fn page_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/stage/#token={token}")
}

/// Which pages may show the stage in a frame (`frame-ancestors`). The page
/// inside a frame is still the stage's own origin, so the WebSocket's
/// Origin rule and the token are unchanged: framing only decides where the
/// page may appear, which matters for clickjacking (an approval card or a
/// consent box under someone else's page).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Framing {
    ancestors: Vec<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("not an origin a frame may come from: {0:?}")]
pub struct BadAncestor(pub String);

impl Framing {
    /// No page may frame the stage.
    pub fn none() -> Self {
        Self::default()
    }

    /// Only these origins (`scheme://host[:port]`, exact: no wildcard, no
    /// path, no keyword) may frame the stage.
    pub fn only<I, S>(origins: I) -> Result<Self, BadAncestor>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut ancestors = Vec::new();
        for o in origins {
            let o: String = o.into();
            if !is_exact_origin(&o) {
                return Err(BadAncestor(o));
            }
            if !ancestors.contains(&o) {
                ancestors.push(o);
            }
        }
        Ok(Self { ancestors })
    }

    pub fn ancestors(&self) -> &[String] {
        &self.ancestors
    }

    /// The `Content-Security-Policy` value.
    pub fn policy(&self) -> String {
        if self.ancestors.is_empty() {
            "frame-ancestors 'none'".into()
        } else {
            format!("frame-ancestors {}", self.ancestors.join(" "))
        }
    }
}

/// `scheme://host[:port]` in lower case, the host a name or an IPv4
/// address: what a CSP source expression matches as one origin.
fn is_exact_origin(o: &str) -> bool {
    let Some((scheme, rest)) = o.split_once("://") else {
        return false;
    };
    let scheme_ok = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase())
        && scheme
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c));
    let (host, port) = match rest.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    let host_ok = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-".contains(c));
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.parse::<u16>().is_ok());
    scheme_ok && host_ok && port_ok
}

#[derive(Clone)]
struct Ctx {
    stage: Arc<Stage>,
    token: TokenCell,
    port: u16,
    files: Arc<StaticFiles>,
    cancel: CancellationToken,
    /// `Content-Security-Policy`, and whether `X-Frame-Options: DENY` goes
    /// with it (only when no page may frame: the header has no allow-list,
    /// and where both are understood `frame-ancestors` wins anyway).
    frame_policy: HeaderValue,
    deny_frames: bool,
}

fn deny(status: StatusCode, message: &'static str) -> Response {
    (status, message).into_response()
}

pub(crate) fn origin_is_ours(headers: &HeaderMap, port: u16) -> Option<bool> {
    let origin = headers.get(header::ORIGIN)?;
    let o = origin.to_str().ok().map(str::to_ascii_lowercase);
    Some(
        o.as_deref() == Some(&format!("http://127.0.0.1:{port}"))
            || o.as_deref() == Some(&format!("http://localhost:{port}")),
    )
}

async fn guard(State(c): State<Ctx>, req: Request, next: Next) -> Response {
    if !crate::http::host_allowed(req.headers(), c.port) {
        log::info!("stage: request refused, Host header not allowed");
        return deny(StatusCode::FORBIDDEN, "Forbidden: Host not allowed");
    }
    if origin_is_ours(req.headers(), c.port) == Some(false) {
        log::info!("stage: request refused, it came from another site (Origin)");
        return deny(StatusCode::FORBIDDEN, "Forbidden: Origin not allowed");
    }
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, c.frame_policy.clone());
    if c.deny_frames {
        h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    r
}

async fn ws(State(c): State<Ctx>, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    if origin_is_ours(&headers, c.port) != Some(true) {
        log::info!("stage: WebSocket refused, no Origin of the stage");
        return deny(
            StatusCode::FORBIDDEN,
            "Forbidden: the stage's own page only",
        );
    }
    up.max_message_size(MAX_CLIENT_MESSAGE)
        .max_frame_size(MAX_CLIENT_MESSAGE)
        .on_upgrade(move |socket| page(socket, c))
}

async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await;
}

/// The life of one page's socket.
async fn page(mut socket: WebSocket, c: Ctx) {
    let first = tokio::time::timeout(HELLO_TIMEOUT, socket.recv()).await;
    let text = match first {
        Err(_) => {
            log::info!("stage: a page sent no hello in time");
            return close(&mut socket, CLOSE_TOO_LATE, "hello expected").await;
        }
        Ok(Some(Ok(Message::Text(t)))) => t,
        Ok(_) => return close(&mut socket, CLOSE_BAD_HELLO, "hello expected").await,
    };
    let (embedded, dev) = match serde_json::from_str::<ClientMsg>(&text) {
        Ok(ClientMsg::Hello {
            protocol,
            token,
            embedded,
            dev,
            ..
        }) if protocol == PROTOCOL => {
            if !c.token.matches(&token) {
                log::info!("stage: a page was refused, wrong token");
                return close(&mut socket, CLOSE_UNAUTHORIZED, "wrong token").await;
            }
            (embedded, dev)
        }
        Ok(m @ ClientMsg::Hello { .. }) => {
            log::info!("stage: unsupported protocol in {:?}", Hello(&m));
            return close(&mut socket, CLOSE_BAD_HELLO, "unsupported protocol").await;
        }
        _ => return close(&mut socket, CLOSE_BAD_HELLO, "hello expected").await,
    };
    // A developer driver counts as no page (debug builds only; a release
    // build ignores the flag).
    #[cfg(debug_assertions)]
    let (first, mut rx, _guard) = if dev {
        c.stage.connect_dev()
    } else {
        c.stage.connect_page(embedded)
    };
    #[cfg(not(debug_assertions))]
    let (first, mut rx, _guard) = {
        let _ = dev;
        c.stage.connect_page(embedded)
    };
    log::info!(
        "stage: a {} connected{} ({} now)",
        if dev && cfg!(debug_assertions) {
            "developer driver"
        } else {
            "page"
        },
        if embedded { " in the app" } else { "" },
        c.stage.pages()
    );
    let (mut tx, mut incoming) = socket.split();
    for m in first {
        if tx.send(Message::Text(m.into())).await.is_err() {
            return;
        }
    }
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut last_heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = c.cancel.cancelled() => {
                let _ = tx.send(Message::Text(super::protocol::ServerMsg::Bye { reason: "stopping".into() }.to_json().into())).await;
                break;
            }
            _ = ping.tick() => {
                if last_heard.elapsed() > SILENCE_LIMIT {
                    log::info!("stage: a page went silent; closed");
                    break;
                }
                if tx.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            out = rx.recv() => match out {
                Ok(m) => {
                    if tx.send(Message::Text(m.to_string().into())).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(n)) => {
                    log::info!("stage: a page lagged {n} message(s); resync");
                    for m in c.stage.resync() {
                        if tx.send(Message::Text(m.into())).await.is_err() {
                            break;
                        }
                    }
                }
                Err(RecvError::Closed) => break,
            },
            msg = incoming.next() => {
                last_heard = tokio::time::Instant::now();
                match msg {
                    Some(Ok(Message::Text(t))) => match serde_json::from_str::<ClientMsg>(&t) {
                        Ok(m) => {
                            for reply in c.stage.on_client(m) {
                                if tx.send(Message::Text(reply.into())).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Err(e) => log::info!("stage: a page message was not understood: {e}"),
                    },
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        log::info!("stage: a page's socket failed: {e}");
                        break;
                    }
                }
            }
        }
    }
    drop(_guard);
    log::info!("stage: a page left ({} now)", c.stage.pages());
}

/// The stage token in `Authorization: Bearer …`, compared in constant
/// time.
fn bearer_ok(headers: &HeaderMap, token: &TokenCell) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| token.matches(t.trim()))
}

/// `POST /stage/paste`: the page uploads what the user pasted or dropped
/// (a text or an image), before it says `paste {id}` on the socket. The
/// token, the stage's own Origin (required: a page posting cross-site
/// sends one), the type and the bytes are checked ([`super::paste`]).
async fn upload_paste(State(c): State<Ctx>, headers: HeaderMap, body: Bytes) -> Response {
    if origin_is_ours(&headers, c.port) != Some(true) {
        log::info!("stage: a paste was refused, no Origin of the stage");
        return deny(
            StatusCode::FORBIDDEN,
            "Forbidden: the stage's own page only",
        );
    }
    if !bearer_ok(&headers, &c.token) {
        log::info!("stage: a paste was refused, wrong token");
        return deny(StatusCode::UNAUTHORIZED, "Unauthorized");
    }
    let Some(store) = c.stage.paste_store() else {
        return deny(
            StatusCode::SERVICE_UNAVAILABLE,
            "Pasting is not available here.",
        );
    };
    let kind = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let stored = tokio::task::spawn_blocking(move || store.store(&kind, &body)).await;
    use super::paste::PasteError as E;
    match stored {
        Ok(Ok(p)) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            serde_json::json!({"id": p.id}).to_string(),
        )
            .into_response(),
        Ok(Err(e)) => {
            log::info!("stage: a paste was refused: {e}");
            let status = match e {
                E::UnsupportedType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                E::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
                E::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
                _ => StatusCode::BAD_REQUEST,
            };
            (status, e.to_string()).into_response()
        }
        Err(_) => deny(StatusCode::INTERNAL_SERVER_ERROR, "The paste failed."),
    }
}

/// `GET /stage/paste/<id>`: a pasted image, for the `image` block (with
/// the token: the page fetches it and shows a `blob:` URL).
async fn pasted_image(
    State(c): State<Ctx>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !bearer_ok(&headers, &c.token) {
        return deny(StatusCode::UNAUTHORIZED, "Unauthorized");
    }
    let image = c
        .stage
        .paste_store()
        .and_then(|s| s.get(&id))
        .and_then(|p| match &p.content {
            super::paste::PastedContent::Image(i) => Some((i.path.clone(), i.format)),
            _ => None,
        });
    let Some((path, format)) = image else {
        return deny(StatusCode::NOT_FOUND, "Not found");
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, format.media_type()),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => deny(StatusCode::NOT_FOUND, "Not found"),
    }
}

/// The developer driver's guard: its host set, and the token
/// (`super::dev`; the Host and Origin checks are the router's own).
#[cfg(debug_assertions)]
fn dev_host(c: &Ctx, headers: &HeaderMap) -> Result<Arc<dyn super::dev::DevHost>, StatusCode> {
    let Some(host) = c.stage.dev_host() else {
        return Err(StatusCode::NOT_FOUND);
    };
    if !bearer_ok(headers, &c.token) {
        log::info!("stage: a developer request was refused, wrong token");
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(host)
}

#[cfg(debug_assertions)]
fn dev_refused(status: StatusCode) -> Response {
    match status {
        StatusCode::UNAUTHORIZED => deny(status, "Unauthorized"),
        _ => deny(StatusCode::NOT_FOUND, "Not found"),
    }
}

/// `POST /stage/dev/heard` `{text}` (debug builds only).
#[cfg(debug_assertions)]
async fn dev_heard(State(c): State<Ctx>, headers: HeaderMap, body: Bytes) -> Response {
    let host = match dev_host(&c, &headers) {
        Ok(h) => h,
        Err(status) => return dev_refused(status),
    };
    let text = match super::dev::heard_text(&body) {
        Ok(t) => t,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    log::info!("dev: heard {} chars", text.chars().count());
    let seq = host.heard(text).await;
    (
        StatusCode::ACCEPTED,
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::json!({"queued": true, "seq": seq}).to_string(),
    )
        .into_response()
}

/// `GET /stage/dev/scene` (debug builds only): the scene and the cards,
/// flattened, with their visible texts.
#[cfg(debug_assertions)]
async fn dev_scene(State(c): State<Ctx>, headers: HeaderMap) -> Response {
    if let Err(status) = dev_host(&c, &headers) {
        return dev_refused(status);
    }
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        c.stage.dev_scene().to_string(),
    )
        .into_response()
}

/// `POST /stage/dev/mic` `{on}` (debug builds only): the header's Pause /
/// Resume listening button.
#[cfg(debug_assertions)]
async fn dev_mic(State(c): State<Ctx>, headers: HeaderMap, body: Bytes) -> Response {
    let host = match dev_host(&c, &headers) {
        Ok(h) => h,
        Err(status) => return dev_refused(status),
    };
    let on = match super::dev::mic_on(&body) {
        Ok(on) => on,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    log::info!("dev: microphone {}", if on { "resumed" } else { "paused" });
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        host.mic(on).await.to_string(),
    )
        .into_response()
}

/// `GET /stage/dev/state` (debug builds only).
#[cfg(debug_assertions)]
async fn dev_state(State(c): State<Ctx>, headers: HeaderMap) -> Response {
    let host = match dev_host(&c, &headers) {
        Ok(h) => h,
        Err(status) => return dev_refused(status),
    };
    let mut v = host.state().await;
    if !v.is_object() {
        v = serde_json::json!({});
    }
    v["stage"] = c.stage.dev_view();
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        v.to_string(),
    )
        .into_response()
}

/// `GET /stage/dev/page` (debug builds only): the page shown, its host and
/// state, and counts only (rows rendered, audio items); never its text.
#[cfg(debug_assertions)]
async fn dev_page(State(c): State<Ctx>, headers: HeaderMap) -> Response {
    let host = match dev_host(&c, &headers) {
        Ok(h) => h,
        Err(status) => return dev_refused(status),
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        host.page().await.to_string(),
    )
        .into_response()
}

async fn serve_file(State(c): State<Ctx>, req: Request) -> Response {
    let path = req.uri().path().strip_prefix("/stage/").unwrap_or("");
    c.files.serve(path)
}

pub fn router(
    stage: Arc<Stage>,
    port: u16,
    token: TokenCell,
    files: StaticFiles,
    framing: &Framing,
    cancel: CancellationToken,
) -> Router {
    // Origins were checked to be plain ASCII without separators.
    let frame_policy = HeaderValue::from_str(&framing.policy())
        .unwrap_or_else(|_| HeaderValue::from_static("frame-ancestors 'none'"));
    let c = Ctx {
        stage,
        token,
        port,
        files: Arc::new(files),
        cancel,
        deny_frames: framing.ancestors().is_empty(),
        frame_policy,
    };
    let r = Router::new();
    // The developer driver: compiled out of release builds, where these
    // paths fall to the stage's files (404).
    #[cfg(debug_assertions)]
    let r = r
        .route(
            "/stage/dev/heard",
            post(dev_heard).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/stage/dev/state", get(dev_state))
        .route("/stage/dev/page", get(dev_page))
        .route("/stage/dev/scene", get(dev_scene))
        .route(
            "/stage/dev/mic",
            post(dev_mic).layer(DefaultBodyLimit::max(1024)),
        );
    #[cfg(not(debug_assertions))]
    let r = r.route(
        "/stage/dev/{*rest}",
        axum::routing::any(|| async { deny(StatusCode::NOT_FOUND, "Not found") }),
    );
    r.route("/", get(|| async { Redirect::temporary("/stage/") }))
        .route("/stage", get(|| async { Redirect::temporary("/stage/") }))
        .route("/stage/ws", get(ws))
        .route(
            "/stage/paste",
            post(upload_paste).layer(DefaultBodyLimit::max(
                super::paste::MAX_IMAGE_BYTES + 64 * 1024,
            )),
        )
        .route("/stage/paste/{id}", get(pasted_image))
        .route("/stage/", get(serve_file))
        .route("/stage/{*path}", get(serve_file))
        .fallback(|| async { deny(StatusCode::NOT_FOUND, "Not found") })
        .layer(middleware::from_fn_with_state(c.clone(), guard))
        .with_state(c)
}

/// Starts the stage on 127.0.0.1:`port` (0: any free port, for tests).
pub async fn start(
    stage: Arc<Stage>,
    port: u16,
    token: TokenCell,
    files: StaticFiles,
    framing: Framing,
) -> Result<StageServer, StageStartError> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse => StageStartError::PortInUse(port),
            _ => StageStartError::Bind { port, source: e },
        })?;
    let addr = listener
        .local_addr()
        .map_err(|e| StageStartError::Bind { port, source: e })?;
    let cancel = CancellationToken::new();
    let app = router(stage, addr.port(), token, files, &framing, cancel.clone());
    let stop = cancel.clone();
    let task = tokio::spawn(async move {
        let served = axum::serve(listener, app)
            .with_graceful_shutdown(async move { stop.cancelled_owned().await })
            .await;
        if let Err(e) = served {
            log::warn!("the stage stopped: {e}");
        }
    });
    log::info!("stage listening on http://127.0.0.1:{}/stage/", addr.port());
    Ok(StageServer { addr, cancel, task })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framing_takes_exact_origins_only() {
        assert_eq!(Framing::none().policy(), "frame-ancestors 'none'");
        let f = Framing::only([
            "tauri://localhost",
            "http://tauri.localhost",
            "http://localhost:1420",
            "tauri://localhost",
        ])
        .unwrap();
        assert_eq!(
            f.policy(),
            "frame-ancestors tauri://localhost http://tauri.localhost http://localhost:1420"
        );
        assert_eq!(
            Framing::only(Vec::<String>::new()).unwrap(),
            Framing::none()
        );
        for bad in [
            "*",
            "'none'",
            "'self'",
            "http://*.example",
            "http://localhost:*",
            "https://evil.example/path",
            "http://a b",
            "http://a;script-src *",
            "HTTP://LOCALHOST",
            "localhost",
            "http://",
            "http://host:99999",
            "http://host:",
            "ftp://.x",
        ] {
            assert_eq!(
                Framing::only([bad]),
                Err(BadAncestor(bad.into())),
                "{bad} accepted"
            );
        }
    }
}
