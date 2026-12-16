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

//! `web_search` for brains without a search of their own (the local model,
//! a custom endpoint). There is no general web search engine that is free,
//! keyless and allowed to be called by a program: the major engines
//! require an API key, and scraping their result pages breaks often and
//! goes against their terms. So:
//!
//! - **SearXNG** (`assistant.webSearchUrl`, set by the user): a metasearch
//!   engine the user runs or trusts, through its JSON API (`/search?q=…&
//!   format=json`; the instance must allow the `json` format). General web
//!   results. The address is the user's, so it may be on this machine.
//! - **Wikipedia** otherwise: the MediaWiki search API, keyless and meant
//!   for programs. Encyclopedia articles only, in the assistant's language;
//!   the tool says so, so the model does not present it as a web search.

use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;

use super::extract;
use super::fetch::{TIMEOUT, USER_AGENT, WebError, public_client};

/// Results kept per search.
pub const MAX_HITS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    pub title: String,
    pub url: String,
    /// The engine's extract, as plain text.
    pub snippet: String,
}

#[async_trait]
pub trait Searcher: Send + Sync {
    /// What it searches, for the tool's result: "the web, through the
    /// SearXNG instance at searx.example.org", "Wikipedia (fr) only".
    fn scope(&self) -> String;
    async fn search(&self, query: &str) -> Result<Vec<SearchHit>, WebError>;
}

fn text_of(html_or_text: &str) -> String {
    extract::html(html_or_text, 400).text.replace('\n', " ")
}

/// A user's SearXNG instance.
pub struct SearxSearcher {
    endpoint: url::Url,
    client: reqwest::Client,
}

impl SearxSearcher {
    /// `endpoint`: the instance's base URL (http or https).
    pub fn new(endpoint: &str) -> Result<Self, WebError> {
        let u = url::Url::parse(endpoint.trim()).map_err(|_| {
            WebError::NotConfigured("the search address in the settings is not a valid URL".into())
        })?;
        if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
            return Err(WebError::NotConfigured(
                "the search address must be an http or https URL".into(),
            ));
        }
        Ok(Self {
            endpoint: u,
            client: reqwest::Client::builder()
                .timeout(TIMEOUT)
                .user_agent(USER_AGENT)
                .redirect(reqwest::redirect::Policy::limited(3))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        })
    }

    /// `<endpoint>/search?q=…&format=json`.
    pub fn request_url(&self, query: &str) -> url::Url {
        let mut u = self.endpoint.clone();
        let path = format!("{}/search", u.path().trim_end_matches('/'));
        u.set_path(&path);
        u.query_pairs_mut()
            .clear()
            .append_pair("q", query)
            .append_pair("format", "json");
        u
    }
}

/// SearXNG's JSON answer: `results: [{url, title, content}]`.
pub fn parse_searx(v: &Value) -> Result<Vec<SearchHit>, WebError> {
    let results = v
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| WebError::Protocol("no results list".into()))?;
    Ok(results
        .iter()
        .filter_map(|r| {
            let url = r.get("url")?.as_str()?;
            cs_server::web_source::checked_url(url)?;
            Some(SearchHit {
                title: text_of(r.get("title").and_then(Value::as_str).unwrap_or("")),
                url: url.to_string(),
                snippet: text_of(r.get("content").and_then(Value::as_str).unwrap_or("")),
            })
        })
        .take(MAX_HITS)
        .collect())
}

#[async_trait]
impl Searcher for SearxSearcher {
    fn scope(&self) -> String {
        format!(
            "the web, through the SearXNG instance at {}",
            self.endpoint.host_str().unwrap_or("?")
        )
    }

    async fn search(&self, query: &str) -> Result<Vec<SearchHit>, WebError> {
        let resp = self
            .client
            .get(self.request_url(query))
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|e| WebError::Network(e.without_url().to_string()))?;
        if !resp.status().is_success() {
            return Err(WebError::Status(resp.status().as_u16()));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| WebError::Protocol(e.without_url().to_string()))?;
        parse_searx(&v)
    }
}

/// Wikipedia's search API, in one language.
pub struct WikipediaSearcher {
    lang: String,
    client: reqwest::Client,
}

impl WikipediaSearcher {
    /// `lang`: an ISO 639-1 code; anything else is English.
    pub fn new(lang: &str) -> Self {
        let l = lang.trim().to_ascii_lowercase();
        let lang = if (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase()) {
            l
        } else {
            "en".into()
        };
        Self {
            lang,
            client: public_client(),
        }
    }

    pub fn request_url(&self, query: &str) -> Result<url::Url, WebError> {
        let mut u = url::Url::parse(&format!("https://{}.wikipedia.org/w/api.php", self.lang))
            .map_err(|_| WebError::BadUrl)?;
        u.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("list", "search")
            .append_pair("srsearch", query)
            .append_pair("srlimit", &MAX_HITS.to_string())
            .append_pair("format", "json")
            .append_pair("utf8", "1");
        Ok(u)
    }

    /// `query.search: [{title, snippet}]`; the article URL from the title.
    pub fn parse(&self, v: &Value) -> Result<Vec<SearchHit>, WebError> {
        let results = v
            .pointer("/query/search")
            .and_then(Value::as_array)
            .ok_or_else(|| WebError::Protocol("no search results".into()))?;
        Ok(results
            .iter()
            .filter_map(|r| {
                let title = r.get("title")?.as_str()?.to_string();
                let mut u =
                    url::Url::parse(&format!("https://{}.wikipedia.org/wiki/", self.lang)).ok()?;
                u.path_segments_mut()
                    .ok()?
                    .pop_if_empty()
                    .push(&title.replace(' ', "_"));
                Some(SearchHit {
                    snippet: text_of(r.get("snippet").and_then(Value::as_str).unwrap_or("")),
                    title,
                    url: u.to_string(),
                })
            })
            .take(MAX_HITS)
            .collect())
    }
}

#[async_trait]
impl Searcher for WikipediaSearcher {
    fn scope(&self) -> String {
        format!(
            "Wikipedia ({}) only: no general web search is set up (the user can add a SearXNG \
             address in the assistant's settings)",
            self.lang
        )
    }

    async fn search(&self, query: &str) -> Result<Vec<SearchHit>, WebError> {
        let resp = self
            .client
            .get(self.request_url(query)?)
            .send()
            .await
            .map_err(|e| WebError::Network(e.without_url().to_string()))?;
        if !resp.status().is_success() {
            return Err(WebError::Status(resp.status().as_u16()));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| WebError::Protocol(e.without_url().to_string()))?;
        self.parse(&v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn searx_requests_and_results() {
        let s = SearxSearcher::new("http://127.0.0.1:8888/searx/").unwrap();
        assert_eq!(
            s.request_url("marée & lune").as_str(),
            "http://127.0.0.1:8888/searx/search?q=mar%C3%A9e+%26+lune&format=json"
        );
        assert!(SearxSearcher::new("ftp://x").is_err());
        let hits = parse_searx(&json!({"results": [
            {"url": "https://a.example/x", "title": "<b>A</b> &amp; B", "content": "Snip <em>pet</em>"},
            {"url": "javascript:alert(1)", "title": "bad"},
            {"title": "no url"}
        ]}))
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "A & B");
        assert_eq!(hits[0].snippet, "Snip pet");
        assert!(parse_searx(&json!({"x": 1})).is_err());
    }

    #[test]
    fn wikipedia_requests_and_results() {
        let w = WikipediaSearcher::new("fr");
        let u = w.request_url("marées lune").unwrap();
        assert!(u.as_str().starts_with(
            "https://fr.wikipedia.org/w/api.php?action=query&list=search&srsearch=mar%C3%A9es+lune"
        ));
        assert_eq!(WikipediaSearcher::new("../evil").lang, "en");
        let hits = w
            .parse(&json!({"query": {"search": [
                {"title": "Marée", "snippet": "La <span class=\"searchmatch\">marée</span> est"},
                {"title": "Lune (astre)", "snippet": ""}
            ]}}))
            .unwrap();
        assert_eq!(hits[0].url, "https://fr.wikipedia.org/wiki/Mar%C3%A9e");
        assert_eq!(hits[0].snippet, "La marée est");
        assert_eq!(hits[1].url, "https://fr.wikipedia.org/wiki/Lune_(astre)");
        assert!(w.scope().contains("Wikipedia (fr) only"));
    }

    /// Live: one Wikipedia search. `cargo test -p cs-agent -- --ignored wikipedia_live`
    #[tokio::test]
    #[ignore]
    async fn wikipedia_live() {
        let hits = WikipediaSearcher::new("en")
            .search("tide moon")
            .await
            .unwrap();
        assert!(!hits.is_empty());
        assert!(hits[0].url.starts_with("https://en.wikipedia.org/wiki/"));
    }
}
