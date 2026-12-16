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

//! `web_fetch`'s HTTP side: one GET, at most [`MAX_REDIRECTS`] redirects
//! followed by hand (each one checked like the first URL), public
//! addresses only ([`super::ssrf`]), no proxy (a proxy would resolve names
//! itself, out of the check's reach), no cookies, a neutral User-Agent,
//! [`TIMEOUT`] for the whole request, [`MAX_BODY_BYTES`] read at most,
//! and only `text/html`, `text/plain` and JSON bodies.

use async_trait::async_trait;
use std::sync::Arc;
use std::time::Duration;

use super::extract::{self, TEXT_BUDGET_CHARS};
use super::ssrf::{PublicResolver, UrlRefused, check_url};

pub const MAX_REDIRECTS: usize = 3;
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(15);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Says what the client is and nothing about the user.
pub const USER_AGENT: &str = "Mozilla/5.0 (compatible; CloneStudioAssistant/0.1)";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WebError {
    #[error("{0}")]
    Refused(#[from] UrlRefused),
    #[error("not a valid web address")]
    BadUrl,
    #[error("the server answered HTTP {0}")]
    Status(u16),
    #[error("the page is {0}, not text, HTML or JSON")]
    ContentType(String),
    #[error("too many redirects (more than {MAX_REDIRECTS})")]
    Redirects,
    #[error("no answer within {} s", TIMEOUT.as_secs())]
    Timeout,
    #[error("could not reach the site: {0}")]
    Network(String),
    #[error("{0}")]
    Limit(String),
    #[error("{0}")]
    NotConfigured(String),
    #[error("the search service answered something unexpected: {0}")]
    Protocol(String),
}

impl WebError {
    /// The tool error code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(_) => "forbidden",
            Self::BadUrl | Self::ContentType(_) => "invalid",
            Self::Limit(_) => "busy",
            Self::NotConfigured(_) => "unavailable",
            _ => "failed",
        }
    }
}

/// A fetched page, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// After redirects.
    pub url: String,
    pub title: String,
    pub text: String,
    pub content_type: String,
    /// Cut to the budget (or the body to [`MAX_BODY_BYTES`]).
    pub truncated: bool,
}

#[async_trait]
pub trait Fetcher: Send + Sync {
    async fn fetch(&self, url: &str) -> Result<Page, WebError>;
}

/// The real fetcher.
pub struct HttpFetcher {
    client: reqwest::Client,
    budget: usize,
}

/// A client that connects only to public addresses.
pub fn public_client() -> reqwest::Client {
    reqwest::Client::builder()
        .dns_resolver(Arc::new(PublicResolver))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(TIMEOUT)
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(USER_AGENT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

impl HttpFetcher {
    pub fn new() -> Self {
        Self {
            client: public_client(),
            budget: TEXT_BUDGET_CHARS,
        }
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether a request failed because the name resolved only to addresses
/// the assistant may not reach.
fn refused_by_resolver(e: &reqwest::Error) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if let Some(io) = err.downcast_ref::<std::io::Error>()
            && io
                .get_ref()
                .is_some_and(|i| i.downcast_ref::<UrlRefused>().is_some())
        {
            return true;
        }
        if err.downcast_ref::<UrlRefused>().is_some() {
            return true;
        }
        cur = err.source();
    }
    false
}

fn network(e: reqwest::Error) -> WebError {
    if refused_by_resolver(&e) {
        WebError::Refused(UrlRefused::Private)
    } else if e.is_timeout() {
        WebError::Timeout
    } else {
        // reqwest's message names the URL, which is the model's own input.
        WebError::Network(e.without_url().to_string())
    }
}

/// The media type of a Content-Type header, lowercased, and its charset.
pub fn media_type(header: &str) -> (String, Option<String>) {
    let mut parts = header.split(';');
    let mt = parts.next().unwrap_or("").trim().to_ascii_lowercase();
    let charset = parts.find_map(|p| {
        let (k, v) = p.split_once('=')?;
        (k.trim().eq_ignore_ascii_case("charset"))
            .then(|| v.trim().trim_matches('"').to_ascii_lowercase())
    });
    (mt, charset)
}

/// HTML, plain text or JSON.
pub fn readable(mt: &str) -> Option<bool> {
    match mt {
        "text/html" | "application/xhtml+xml" => Some(true),
        "text/plain" | "application/json" | "text/json" => Some(false),
        m if m.ends_with("+json") => Some(false),
        _ => None,
    }
}

/// Bytes as text: UTF-8, or Latin-1 / Windows-1252 read as Latin-1.
pub fn decode(bytes: &[u8], charset: Option<&str>) -> String {
    match charset {
        Some("iso-8859-1" | "latin1" | "windows-1252" | "us-ascii") => {
            bytes.iter().map(|&b| b as char).collect()
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Where a redirect leads, checked like any URL the model gives (a public
/// page may redirect to the user's router).
pub fn redirect_target(current: &url::Url, location: &str) -> Result<url::Url, WebError> {
    let next = current
        .join(location.trim())
        .map_err(|_| WebError::BadUrl)?;
    check_url(&next)?;
    Ok(next)
}

/// Text of a body, by its media type.
pub fn page_text(body: &str, is_html: bool, budget: usize) -> extract::Extracted {
    if is_html {
        extract::html(body, budget)
    } else {
        extract::plain(body, budget)
    }
}

#[async_trait]
impl Fetcher for HttpFetcher {
    async fn fetch(&self, raw: &str) -> Result<Page, WebError> {
        let mut url = url::Url::parse(raw.trim()).map_err(|_| WebError::BadUrl)?;
        let mut hops = 0;
        let resp = loop {
            check_url(&url)?;
            let resp = self
                .client
                .get(url.clone())
                .header(
                    reqwest::header::ACCEPT,
                    "text/html, text/plain;q=0.9, application/json;q=0.8",
                )
                .send()
                .await
                .map_err(network)?;
            if resp.status().is_redirection() {
                hops += 1;
                if hops > MAX_REDIRECTS {
                    return Err(WebError::Redirects);
                }
                let loc = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(WebError::Status(resp.status().as_u16()))?;
                url = redirect_target(&url, loc)?;
                continue;
            }
            break resp;
        };
        if !resp.status().is_success() {
            return Err(WebError::Status(resp.status().as_u16()));
        }
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let (mt, charset) = media_type(&ct);
        let Some(is_html) = readable(&mt) else {
            return Err(WebError::ContentType(if mt.is_empty() {
                "of no stated type".into()
            } else {
                mt
            }));
        };
        let final_url = resp.url().to_string();
        let mut resp = resp;
        let mut body: Vec<u8> = Vec::new();
        let mut cut = false;
        while let Some(chunk) = resp.chunk().await.map_err(network)? {
            let room = MAX_BODY_BYTES - body.len();
            if chunk.len() >= room {
                body.extend_from_slice(&chunk[..room]);
                cut = true;
                break;
            }
            body.extend_from_slice(&chunk);
        }
        let text = decode(&body, charset.as_deref());
        let e = page_text(&text, is_html, self.budget);
        Ok(Page {
            url: final_url,
            title: e.title,
            text: e.text,
            content_type: mt,
            truncated: e.truncated || cut,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types() {
        assert_eq!(
            media_type("text/HTML; charset=\"ISO-8859-1\""),
            ("text/html".into(), Some("iso-8859-1".into()))
        );
        assert_eq!(readable("text/html"), Some(true));
        assert_eq!(readable("application/ld+json"), Some(false));
        for no in [
            "application/pdf",
            "image/png",
            "application/octet-stream",
            "",
        ] {
            assert_eq!(readable(no), None, "{no}");
        }
        assert_eq!(
            decode(&[0x63, 0x61, 0x66, 0xe9], Some("iso-8859-1")),
            "café"
        );
        assert_eq!(decode("café".as_bytes(), None), "café");
    }

    #[test]
    fn redirects_are_checked_like_the_first_url() {
        let from = url::Url::parse("https://example.org/a/b").unwrap();
        assert_eq!(
            redirect_target(&from, "../c?d=1").unwrap().as_str(),
            "https://example.org/c?d=1"
        );
        for to in [
            "http://127.0.0.1:47615/mcp",
            "http://[::1]/",
            "http://localhost/",
            "http://169.254.169.254/latest/meta-data/iam/",
            "http://10.0.0.1/admin",
            "http://[fd00:ec2::254]/",
            "//192.168.0.1/",
        ] {
            assert_eq!(
                redirect_target(&from, to).unwrap_err(),
                WebError::Refused(UrlRefused::Private),
                "{to}"
            );
        }
        assert_eq!(
            redirect_target(&from, "file:///etc/passwd").unwrap_err(),
            WebError::Refused(UrlRefused::Scheme)
        );
    }

    /// A local server is on 127.0.0.1, which the fetcher must refuse: the
    /// same request a page could steer the assistant to.
    #[tokio::test]
    async fn loopback_servers_are_never_reached() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        l.set_nonblocking(true).unwrap();
        let f = HttpFetcher::new();
        for u in [
            format!("http://127.0.0.1:{port}/"),
            format!("http://localhost:{port}/"),
            format!("http://[::ffff:127.0.0.1]:{port}/"),
            "http://169.254.169.254/latest/meta-data/".into(),
        ] {
            let e = f.fetch(&u).await.unwrap_err();
            assert_eq!(e, WebError::Refused(UrlRefused::Private), "{u}");
        }
        // Nothing connected.
        assert!(l.accept().is_err());
        assert_eq!(
            f.fetch("file:///etc/passwd").await.unwrap_err().code(),
            "forbidden"
        );
        assert_eq!(f.fetch("not a url").await.unwrap_err(), WebError::BadUrl);
    }

    /// Live: a stable public page. `cargo test -p cs-agent -- --ignored web_fetch_live`
    #[tokio::test]
    #[ignore]
    async fn web_fetch_live_example_org() {
        let p = HttpFetcher::new()
            .fetch("https://example.com/")
            .await
            .unwrap();
        assert!(p.title.contains("Example Domain"), "{p:?}");
        assert!(
            p.text.contains("documentation") || p.text.contains("examples"),
            "{p:?}"
        );
        assert_eq!(p.content_type, "text/html");
    }

    /// Live: a redirect (http to https) is followed and checked.
    #[tokio::test]
    #[ignore]
    async fn web_fetch_live_redirect() {
        let p = HttpFetcher::new()
            .fetch("http://en.wikipedia.org/wiki/Tide")
            .await
            .unwrap();
        assert!(p.url.starts_with("https://en.wikipedia.org/"), "{}", p.url);
        assert!(p.text.to_lowercase().contains("moon"));
        assert!(p.text.chars().count() <= TEXT_BUDGET_CHARS + 100);
    }
}
