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

//! Which pages the app may show in place of the assistant view
//! (`open_page`), and what the bar above them says. Pure: the desktop app
//! applies these rules when the model asks for a page, and again at every
//! navigation inside it (links, redirects, frames, pop-ups).
//!
//! The rule is [`super::ssrf`]'s, the one `web_fetch` follows: public http
//! and https addresses only. A page shown in the app must not be a way to
//! reach the app's own servers on 127.0.0.1 (the stage, the local API, the
//! model servers: they trust loopback callers that hold a token), nor the
//! user's router or printer. Names are judged by what they resolve to
//! ([`resolution_allowed`]), every address of the answer, since the
//! webview may connect to any of them.

use std::net::SocketAddr;

use url::Url;

use super::ssrf::{self, UrlRefused};

/// Longest address shown.
pub const MAX_URL_CHARS: usize = 2000;
/// Longest search query turned into a results page.
pub const MAX_QUERY_CHARS: usize = 300;

/// Why a page is not shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageRefused {
    #[error("no address was given")]
    Empty,
    #[error("the address is too long")]
    TooLong,
    #[error("this is not a web address (for words to search, give a query)")]
    NotAnAddress,
    #[error("only http and https pages can be shown")]
    Scheme,
    #[error("addresses with a user name or password are not opened")]
    Credentials,
    #[error(
        "this address is on this computer or the local network, which a page shown by the app may not reach"
    )]
    Private,
    #[error("the address of this site could not be checked")]
    Unresolved,
}

impl From<UrlRefused> for PageRefused {
    fn from(e: UrlRefused) -> Self {
        match e {
            UrlRefused::Scheme => Self::Scheme,
            UrlRefused::NoHost => Self::NotAnAddress,
            UrlRefused::Credentials => Self::Credentials,
            UrlRefused::Private => Self::Private,
        }
    }
}

impl PageRefused {
    /// A stable code for the UI's wording.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Empty | Self::TooLong | Self::NotAnAddress => "invalid",
            Self::Scheme => "scheme",
            Self::Credentials => "credentials",
            Self::Private => "private",
            Self::Unresolved => "unresolved",
        }
    }
}

/// What the model or the user gave, as the address to open: a full URL, or
/// a bare domain ("lemonde.fr", "fr.wikipedia.org/wiki/Lyon"), which gets
/// `https://`. Anything else (words, `javascript:`, `file:`, `data:`, a
/// custom scheme) is refused.
pub fn normalise_input(raw: &str) -> Result<Url, PageRefused> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(PageRefused::Empty);
    }
    if s.chars().count() > MAX_URL_CHARS {
        return Err(PageRefused::TooLong);
    }
    if s.chars().any(char::is_whitespace) {
        return Err(PageRefused::NotAnAddress);
    }
    let text = if s.contains("://") {
        s.to_string()
    } else if let Some(rest) = s.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        // "lemonde.fr:8443/x" is a host and a port; "javascript:…",
        // "mailto:…", "about:blank" are schemes, judged below.
        let (before, after) = s.split_once(':').unwrap_or((s, ""));
        if !s.contains(':')
            || before.contains('.')
            || after.starts_with(|c: char| c.is_ascii_digit())
        {
            format!("https://{s}")
        } else {
            s.to_string()
        }
    };
    let u = Url::parse(&text).map_err(|_| PageRefused::NotAnAddress)?;
    check_page_url(&u)?;
    Ok(u)
}

/// The address itself, before any name is resolved: http or https, no
/// credentials, not a literal private address (decimal, hex, octal and
/// IPv6 forms are parsed by `url` first), not a local name.
pub fn check_page_url(u: &Url) -> Result<(), PageRefused> {
    if u.as_str().len() > MAX_URL_CHARS * 4 {
        return Err(PageRefused::TooLong);
    }
    ssrf::check_url(u).map_err(PageRefused::from)
}

/// A navigation inside the shown page (a link, a redirect, a frame, a form,
/// a pop-up turned into a navigation): allowed only to what
/// [`check_page_url`] allows, plus the few addresses that load nothing from
/// the network: `about:blank` and `about:srcdoc` (empty and inline frames)
/// and `blob:` URLs of an allowed page (content the page itself made).
/// Never `javascript:`, `data:`, `file:`, the app's own `tauri:` / `ipc:`
/// schemes or another program's (`mailto:`, `vscode:`…).
pub fn navigation_allowed(u: &Url) -> Result<(), PageRefused> {
    match u.scheme() {
        "about" => match u.path() {
            "blank" | "srcdoc" => Ok(()),
            _ => Err(PageRefused::Scheme),
        },
        "blob" => {
            let inner = Url::parse(u.path()).map_err(|_| PageRefused::Scheme)?;
            if matches!(inner.scheme(), "http" | "https") {
                check_page_url(&inner)
            } else {
                Err(PageRefused::Scheme)
            }
        }
        _ => check_page_url(u),
    }
}

/// The host to resolve before a navigation goes ahead, if it is a name
/// (literal addresses were judged by [`check_page_url`]; `about:` and
/// `blob:` load nothing new).
pub fn host_to_resolve(u: &Url) -> Option<String> {
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    match u.host() {
        Some(url::Host::Domain(d)) => Some(d.to_string()),
        _ => None,
    }
}

/// What a name resolved to: allowed only if every address is public. The
/// webview resolves the name itself and may connect to any of them, so one
/// private address (a rebinding answer, a record pointing at 127.0.0.1)
/// refuses the page. An empty answer cannot be checked.
pub fn resolution_allowed(addrs: &[SocketAddr]) -> Result<(), PageRefused> {
    if addrs.is_empty() {
        return Err(PageRefused::Unresolved);
    }
    if addrs.iter().all(|a| ssrf::is_public(a.ip())) {
        Ok(())
    } else {
        Err(PageRefused::Private)
    }
}

/// A search results page for `query`: the user's SearXNG (the same
/// instance `web_search` uses) when it is a public address, else
/// Wikipedia's search in `language`. The query goes to that site, as a
/// search the user asked for.
pub fn search_page(query: &str, searx: Option<&str>, language: &str) -> Result<Url, PageRefused> {
    let q = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if q.is_empty() {
        return Err(PageRefused::Empty);
    }
    if q.chars().count() > MAX_QUERY_CHARS {
        return Err(PageRefused::TooLong);
    }
    if let Some(base) = searx.map(str::trim).filter(|s| !s.is_empty())
        && let Ok(mut u) = Url::parse(base)
        && check_page_url(&u).is_ok()
    {
        let path = format!("{}/search", u.path().trim_end_matches('/'));
        u.set_path(&path);
        u.set_query(None);
        u.set_fragment(None);
        u.query_pairs_mut().append_pair("q", &q);
        return Ok(u);
    }
    let lang =
        if (2..=3).contains(&language.len()) && language.chars().all(|c| c.is_ascii_lowercase()) {
            language
        } else {
            "en"
        };
    let mut u = Url::parse(&format!("https://{lang}.wikipedia.org/w/index.php"))
        .map_err(|_| PageRefused::NotAnAddress)?;
    u.query_pairs_mut().append_pair("search", &q);
    Ok(u)
}

/// What the bar shows of an address: the host, never the path's text (a
/// path can say "paypal.com"), with whether the connection is encrypted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageAddress {
    /// The host as written in Unicode when that is how the site names
    /// itself ("bücher.de"), else as is.
    pub host: String,
    /// The host as the network sees it (`xn--…` for an international name);
    /// shown next to `host` when they differ, so a look-alike ("аpple.com"
    /// in Cyrillic) shows its true, unfamiliar form.
    pub ascii: String,
    /// The host has an international (punycode) label.
    pub idn: bool,
    /// https.
    pub secure: bool,
}

pub fn address(u: &Url) -> PageAddress {
    let ascii = match u.host() {
        Some(url::Host::Domain(d)) => d.to_string(),
        Some(h) => h.to_string(),
        None => String::new(),
    };
    let idn = ascii.split('.').any(|l| l.starts_with("xn--"));
    let host = if idn {
        let (unicode, ok) = idna::domain_to_unicode(&ascii);
        if ok.is_ok() { unicode } else { ascii.clone() }
    } else {
        ascii.clone()
    };
    PageAddress {
        host,
        ascii,
        idn,
        secure: u.scheme() == "https",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Result<String, PageRefused> {
        normalise_input(s).map(|u| u.to_string())
    }

    #[test]
    fn bare_domains_get_https() {
        assert_eq!(n("lemonde.fr").unwrap(), "https://lemonde.fr/");
        assert_eq!(n("  lemonde.fr  ").unwrap(), "https://lemonde.fr/");
        assert_eq!(
            n("fr.wikipedia.org/wiki/Lyon").unwrap(),
            "https://fr.wikipedia.org/wiki/Lyon"
        );
        assert_eq!(
            n("example.org:8443/a").unwrap(),
            "https://example.org:8443/a"
        );
        assert_eq!(n("//example.org/x").unwrap(), "https://example.org/x");
        assert_eq!(n("http://example.org/").unwrap(), "http://example.org/");
        assert_eq!(n("HTTPS://Example.ORG/A").unwrap(), "https://example.org/A");
    }

    #[test]
    fn refusal_table() {
        use PageRefused::*;
        let table: &[(&str, PageRefused)] = &[
            ("", Empty),
            ("   ", Empty),
            ("le monde", NotAnAddress),
            ("lemonde", Private),
            ("javascript:alert(1)", Scheme),
            ("JavaScript:alert(document.cookie)", Scheme),
            ("data:text/html,<script>alert(1)</script>", Scheme),
            ("file:///etc/passwd", Scheme),
            ("tauri://localhost/", Scheme),
            ("ipc://localhost/get_settings", Scheme),
            ("ftp://example.org/", Scheme),
            ("mailto:a@example.org", Scheme),
            ("vscode://file/x", Scheme),
            ("about:config", Scheme),
            ("https://user:pass@example.org/", Credentials),
            ("https://user@example.org/", Credentials),
            ("http://127.0.0.1:47616/stage/", Private),
            ("127.0.0.1:47615/mcp", Private),
            ("http://localhost:1420/", Private),
            ("localhost:8080", Private),
            ("http://tauri.localhost/", Private),
            ("http://[::1]:47616/", Private),
            ("http://[::ffff:127.0.0.1]/", Private),
            ("http://[::ffff:7f00:1]/", Private),
            ("http://[fe80::1]/", Private),
            ("http://[fd00:ec2::254]/", Private),
            ("http://[64:ff9b::7f00:1]/", Private),
            ("http://169.254.169.254/latest/meta-data/", Private),
            ("192.168.1.1", Private),
            ("http://10.0.0.1/", Private),
            ("http://0x7f000001/", Private),
            ("http://2130706433/", Private),
            ("http://0177.0.0.1/", Private),
            ("http://127.1/", Private),
            ("http://0/", Private),
            ("http://printer.local/", Private),
            ("http://router.lan/", Private),
            ("http://nas.home.arpa/", Private),
            ("http://metadata.google.internal/", Private),
        ];
        for (input, want) in table {
            assert_eq!(n(input).as_ref(), Err(want), "{input:?}");
        }
        let long = format!("https://example.org/{}", "a".repeat(MAX_URL_CHARS));
        assert_eq!(n(&long), Err(TooLong));
    }

    #[test]
    fn navigations_inside_the_page() {
        let ok = |s: &str| navigation_allowed(&Url::parse(s).unwrap());
        assert_eq!(ok("https://www.lemonde.fr/article"), Ok(()));
        assert_eq!(ok("about:blank"), Ok(()));
        assert_eq!(ok("about:srcdoc"), Ok(()));
        assert_eq!(ok("blob:https://www.youtube.com/0f4c-11"), Ok(()));
        for refused in [
            "blob:http://127.0.0.1:47616/x",
            "blob:null/x",
            "about:config",
            "data:text/html,hi",
            "javascript:void(0)",
            "file:///Users/me/",
            "tauri://localhost/index.html",
            "http://127.0.0.1:47615/mcp",
            "http://192.168.0.254/admin",
            "http://localhost/",
            "mailto:x@example.org",
            "itms-apps://apps.apple.com/x",
        ] {
            assert!(ok(refused).is_err(), "{refused}");
        }
        // A redirect is a navigation like any other: judged by its target.
        assert_eq!(ok("http://[::1]:47616/stage/"), Err(PageRefused::Private));
    }

    #[test]
    fn names_are_judged_by_every_address_they_resolve_to() {
        let a = |s: &str| -> SocketAddr { s.parse().unwrap() };
        assert_eq!(resolution_allowed(&[a("93.184.215.14:443")]), Ok(()));
        assert_eq!(
            resolution_allowed(&[a("93.184.215.14:443"), a("127.0.0.1:443")]),
            Err(PageRefused::Private)
        );
        assert_eq!(
            resolution_allowed(&[a("[::1]:443")]),
            Err(PageRefused::Private)
        );
        assert_eq!(resolution_allowed(&[]), Err(PageRefused::Unresolved));
        let u = Url::parse("https://www.lemonde.fr/").unwrap();
        assert_eq!(host_to_resolve(&u).as_deref(), Some("www.lemonde.fr"));
        assert_eq!(
            host_to_resolve(&Url::parse("http://93.184.215.14/").unwrap()),
            None
        );
        assert_eq!(host_to_resolve(&Url::parse("about:blank").unwrap()), None);
    }

    #[test]
    fn international_names_show_their_true_form() {
        // Cyrillic letters that look like "apple".
        let u = normalise_input("https://аррӏе.com/").unwrap();
        let a = address(&u);
        assert!(a.idn);
        assert_eq!(a.ascii, "xn--80ak6aa92e.com");
        assert_eq!(a.host, "аррӏе.com");
        assert_ne!(a.host, a.ascii);
        assert!(a.secure);
        let b = address(&normalise_input("bücher.de").unwrap());
        assert_eq!(
            (b.host.as_str(), b.ascii.as_str(), b.idn),
            ("bücher.de", "xn--bcher-kva.de", true)
        );
        let c = address(&normalise_input("http://lemonde.fr/").unwrap());
        assert_eq!(
            (c.host.as_str(), c.idn, c.secure),
            ("lemonde.fr", false, false)
        );
        // The path never shows as the site.
        let d = address(&Url::parse("https://evil.example/paypal.com/login").unwrap());
        assert_eq!(d.host, "evil.example");
        let e = address(&Url::parse("https://93.184.215.14/").unwrap());
        assert_eq!(e.host, "93.184.215.14");
    }

    #[test]
    fn search_pages() {
        let u = search_page("  météo   Lyon ", None, "fr").unwrap();
        assert_eq!(
            u.as_str(),
            "https://fr.wikipedia.org/w/index.php?search=m%C3%A9t%C3%A9o+Lyon"
        );
        assert_eq!(
            search_page("Lyon", Some("https://searx.example.org/"), "fr")
                .unwrap()
                .as_str(),
            "https://searx.example.org/search?q=Lyon"
        );
        // A SearXNG on this machine is fine for web_search, not as a page.
        assert!(
            search_page("Lyon", Some("http://localhost:8888"), "fr")
                .unwrap()
                .as_str()
                .starts_with("https://fr.wikipedia.org/")
        );
        assert!(
            search_page("Lyon", None, "../x")
                .unwrap()
                .as_str()
                .starts_with("https://en.wikipedia.org/")
        );
        assert_eq!(search_page("  ", None, "fr"), Err(PageRefused::Empty));
    }
}
