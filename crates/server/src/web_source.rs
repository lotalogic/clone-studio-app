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

//! A web page an answer used: kept per turn by the host, shown on the stage
//! on demand (`show_sources`), opened in the user's browser only by a real
//! press on it, and only if it is one of the pages the turns used.

use serde::{Deserialize, Serialize};

/// Longest URL kept or opened.
pub const MAX_URL_CHARS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WebSource {
    pub url: String,
    /// The page's title, as the search or the page gave it ('' if none).
    pub title: String,
    /// The host name without `www.`: what is said or shown ("lemonde.fr").
    pub site: String,
}

impl WebSource {
    /// `None` unless `url` is a plain http(s) URL that may be opened: no
    /// credentials, no control characters or spaces, a host.
    pub fn new(url: &str, title: &str) -> Option<Self> {
        let url = url.trim();
        let u = checked_url(url)?;
        let site = u
            .host_str()?
            .trim_start_matches("www.")
            .to_ascii_lowercase();
        let title: String = title
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(200)
            .collect();
        Some(Self {
            url: u.to_string(),
            title,
            site,
        })
    }

    /// What a list shows as the item's title.
    pub fn label(&self) -> &str {
        if self.title.is_empty() {
            &self.site
        } else {
            &self.title
        }
    }
}

/// A URL that may be shown as a link and opened: http or https, a host, no
/// user name or password, at most [`MAX_URL_CHARS`], nothing invisible.
pub fn checked_url(url: &str) -> Option<url::Url> {
    if url.is_empty()
        || url.chars().count() > MAX_URL_CHARS
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let u = url::Url::parse(url).ok()?;
    let ok = matches!(u.scheme(), "http" | "https")
        && u.host_str().is_some_and(|h| !h.is_empty())
        && u.username().is_empty()
        && u.password().is_none();
    ok.then_some(u)
}

/// Adds `more` to `into`, without duplicates (same URL), in order.
pub fn merge(into: &mut Vec<WebSource>, more: impl IntoIterator<Item = WebSource>) {
    for s in more {
        if !into.iter().any(|x| x.url == s.url) {
            into.push(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_web_links() {
        let s = WebSource::new("https://www.Example.org/a?b=1#c", " Le\ntitre ").unwrap();
        assert_eq!(s.site, "example.org");
        assert_eq!(s.title, "Le titre");
        assert_eq!(s.label(), "Le titre");
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "https://user:pw@example.org/",
            "https://example.org/a b",
            "ftp://example.org",
            "",
            "http://",
        ] {
            assert!(WebSource::new(bad, "x").is_none(), "{bad}");
        }
        assert_eq!(
            WebSource::new("http://example.org", "").unwrap().label(),
            "example.org"
        );
        let mut v = vec![s.clone()];
        merge(
            &mut v,
            [s, WebSource::new("https://b.example", "B").unwrap()],
        );
        assert_eq!(v.len(), 2);
    }
}
