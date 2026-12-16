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

//! Which links are accepted, and what yt-dlp is given.
//!
//! A **media link** is any https link yt-dlp may be able to read
//! ([`parse_media_link`]): no credentials, no port but 443, and a host that
//! is not on the user's machine or local network (`net_guard`, checked
//! again with a lookup before yt-dlp runs). A YouTube link is recognised by
//! its id shape ([`parse_youtube_url`]): yt-dlp then gets a URL rebuilt
//! from the id, never the user's string, and no lookup is needed (the host
//! is ours, not the user's). Any other link is handed to yt-dlp as
//! normalised here (fragment and tracking parameters dropped).
//!
//! A downloaded item is known by its [`MediaKey`]: yt-dlp's extractor and
//! the item's id on that site (`youtube:<id>`, `vimeo:123`).

use crate::error::{EngineError, Result};
use sha2::{Digest, Sha256};
use url::{Host, Url};

/// A YouTube video id: exactly 11 characters from `[A-Za-z0-9_-]`. Also safe
/// as a file name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VideoId(String);

impl VideoId {
    pub fn parse(s: &str) -> Option<Self> {
        let ok = s.len() == 11
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| Self(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// What yt-dlp is given.
    pub fn canonical_url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.0)
    }
}

impl std::fmt::Display for VideoId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(PartialEq)]
enum Site {
    /// youtube.com and its subdomains (www, m, music).
    Main,
    /// youtu.be share links.
    Short,
    /// youtube-nocookie.com and www.youtube-nocookie.com: embeds only.
    NoCookie,
}

fn site(host: &str) -> Option<Site> {
    let under = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    if under("youtube.com") {
        Some(Site::Main)
    } else if host == "youtu.be" {
        Some(Site::Short)
    } else if host == "youtube-nocookie.com" || host == "www.youtube-nocookie.com" {
        Some(Site::NoCookie)
    } else {
        None
    }
}

/// Accepts a YouTube watch (`/watch?v=`), share (`youtu.be/<id>`), shorts
/// (`/shorts/<id>`) or embed (`/embed/<id>`) link over https and returns its
/// video id. A link without a scheme is read as https. Everything else, from
/// other hosts and schemes to user info, ports and malformed ids, is refused.
/// Playlist and time parameters are ignored.
pub fn parse_youtube_url(input: &str) -> Result<VideoId> {
    parse(input.trim()).ok_or(EngineError::InvalidVideoUrl)
}

fn parse(input: &str) -> Option<VideoId> {
    if input.is_empty() || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = match Url::parse(input) {
        Ok(u) => u,
        // Pasted without a scheme, e.g. "youtu.be/<id>".
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            Url::parse(&format!("https://{input}")).ok()?
        }
        Err(_) => return None,
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|p| p != 443)
    {
        return None;
    }
    let Some(Host::Domain(host)) = url.host() else {
        return None;
    };
    let site = site(host)?;
    let segments: Vec<&str> = url.path_segments()?.collect();
    // A trailing slash leaves one empty segment at the end.
    let segments = match segments.as_slice() {
        [rest @ .., ""] => rest,
        all => all,
    };
    let id = match (site, segments) {
        (Site::Short, [id]) => *id,
        (Site::Main, ["watch"]) => {
            let v = url.query_pairs().find(|(k, _)| k == "v")?.1;
            return VideoId::parse(&v);
        }
        (Site::Main, ["shorts", id]) | (Site::Main | Site::NoCookie, ["embed", id]) => *id,
        _ => return None,
    };
    VideoId::parse(id)
}

/// The extractor YouTube's ids belong to.
pub const YOUTUBE: &str = "youtube";
/// The longest item id kept (yt-dlp's ids are short; anything longer is
/// not trusted as a key).
const MAX_ID_CHARS: usize = 200;

/// What a downloaded item is known by: yt-dlp's extractor (lower case,
/// `[a-z0-9_]`) and the item's id on that site.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MediaKey {
    extractor: String,
    id: String,
}

impl MediaKey {
    /// A key from yt-dlp's `extractor_key` (or `extractor`) and `id`;
    /// `None` when either is unusable (empty, too long, control
    /// characters, an extractor that is not a plain word).
    pub fn new(extractor: &str, id: &str) -> Option<Self> {
        let extractor = extractor.trim().to_ascii_lowercase();
        let ok_extractor = !extractor.is_empty()
            && extractor.len() <= 40
            && extractor
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_');
        let ok_id = !id.is_empty()
            && id.chars().count() <= MAX_ID_CHARS
            && !id.chars().any(|c| c.is_control() || c.is_whitespace());
        if !(ok_extractor && ok_id) {
            return None;
        }
        if extractor == YOUTUBE {
            // Only the id shape YouTube uses: anything else is not trusted
            // as a file stem.
            return VideoId::parse(id).map(|v| Self::youtube(&v));
        }
        Some(Self {
            extractor,
            id: id.to_string(),
        })
    }

    pub fn youtube(id: &VideoId) -> Self {
        Self {
            extractor: YOUTUBE.into(),
            id: id.as_str().to_string(),
        }
    }

    pub fn extractor(&self) -> &str {
        &self.extractor
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn is_youtube(&self) -> bool {
        self.extractor == YOUTUBE
    }

    /// The YouTube id, when it is one.
    pub fn youtube_id(&self) -> Option<VideoId> {
        self.is_youtube().then(|| VideoId(self.id.clone()))
    }

    /// `extractor:id`: the download memory's key.
    pub fn as_key(&self) -> String {
        format!("{}:{}", self.extractor, self.id)
    }

    /// A key as stored: `extractor:id`, or a bare YouTube id (written
    /// before other sites were accepted).
    pub fn from_stored(s: &str) -> Option<Self> {
        if let Some(v) = VideoId::parse(s) {
            return Some(Self::youtube(&v));
        }
        let (extractor, id) = s.split_once(':')?;
        Self::new(extractor, id)
    }

    /// A safe file name stem for its audio: the YouTube id as before, else
    /// `h` and 24 hex digits of the key's hash (an id may hold any
    /// character).
    pub fn stem(&self) -> String {
        if self.is_youtube() {
            return self.id.clone();
        }
        let h = Sha256::digest(self.as_key().as_bytes());
        let hex: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
        format!("h{hex}")
    }

    /// What the isolation result's id hashes: the bare YouTube id as
    /// before (results stored then are found again), else the key.
    pub fn result_part(&self) -> String {
        if self.is_youtube() {
            self.id.clone()
        } else {
            self.as_key()
        }
    }
}

impl std::fmt::Display for MediaKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.as_key())
    }
}

/// A file stem [`MediaKey::stem`] can produce: a YouTube id, or `h` and 24
/// lower-case hex digits.
pub(crate) fn is_stem(s: &str) -> bool {
    VideoId::parse(s).is_some()
        || (s.len() == 25
            && s.starts_with('h')
            && s[1..]
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// An accepted link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaLink {
    /// A YouTube link: its id is known without asking yt-dlp.
    YouTube(VideoId),
    /// Any other https link, normalised; its key comes from yt-dlp.
    Other(Url),
}

impl MediaLink {
    /// What yt-dlp is given.
    pub fn for_yt_dlp(&self) -> String {
        match self {
            Self::YouTube(id) => id.canonical_url(),
            Self::Other(u) => u.to_string(),
        }
    }

    /// The key known without asking yt-dlp.
    pub fn known_key(&self) -> Option<MediaKey> {
        match self {
            Self::YouTube(id) => Some(MediaKey::youtube(id)),
            Self::Other(_) => None,
        }
    }

    /// The link as remembered (a key for "this link was downloaded").
    pub fn remembered(&self) -> String {
        self.for_yt_dlp()
    }
}

/// Accepts a YouTube link (by its id shape, see [`parse_youtube_url`]) or
/// any other https link: no user info, port 443 only, a public-looking host
/// (no literal private address, no `localhost`, `*.local`… see
/// `net_guard::check_url`); a link without a scheme is read as https. The
/// fragment and tracking parameters are dropped. Whether the name resolves
/// to public addresses only is checked before yt-dlp runs
/// (`net_guard::resolve_public`), not here.
pub fn parse_media_link(input: &str) -> Result<MediaLink> {
    let input = input.trim();
    if let Ok(id) = parse_youtube_url(input) {
        return Ok(MediaLink::YouTube(id));
    }
    if input.is_empty() || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(EngineError::InvalidVideoUrl);
    }
    let mut url = match Url::parse(input) {
        Ok(u) => u,
        Err(url::ParseError::RelativeUrlWithoutBase) if input.contains('.') => {
            Url::parse(&format!("https://{input}")).map_err(|_| EngineError::InvalidVideoUrl)?
        }
        Err(_) => return Err(EngineError::InvalidVideoUrl),
    };
    if url.scheme() != "https" || url.port().is_some_and(|p| p != 443) {
        return Err(EngineError::InvalidVideoUrl);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(EngineError::InvalidVideoUrl);
    }
    match crate::net_guard::check_url(&url) {
        Ok(()) => {}
        Err(crate::net_guard::UrlRefused::Private) => return Err(EngineError::LinkNotPublic),
        Err(_) => return Err(EngineError::InvalidVideoUrl),
    }
    if !matches!(url.host(), Some(Host::Domain(_))) {
        // A public literal address: no site to name, nothing yt-dlp has an
        // extractor for that a name would not reach.
        return Err(EngineError::InvalidVideoUrl);
    }
    let normal =
        crate::downloads::normalise_url(url.as_str()).ok_or(EngineError::InvalidVideoUrl)?;
    url = Url::parse(&normal).map_err(|_| EngineError::InvalidVideoUrl)?;
    Ok(MediaLink::Other(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "aqz-KE-bpKQ";

    fn ok(s: &str) -> String {
        match parse_youtube_url(s) {
            Ok(id) => id.to_string(),
            Err(e) => panic!("{s:?} refused: {e}"),
        }
    }

    #[test]
    fn accepts_the_usual_links() {
        for s in [
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://youtube.com/watch?v=aqz-KE-bpKQ",
            "https://m.youtube.com/watch?v=aqz-KE-bpKQ&feature=share",
            "https://music.youtube.com/watch?v=aqz-KE-bpKQ&list=RDAMVM",
            "https://www.youtube.com/watch?app=desktop&v=aqz-KE-bpKQ&t=42s",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ&list=PL123&index=4",
            "https://www.youtube.com/watch/?v=aqz-KE-bpKQ",
            "https://youtu.be/aqz-KE-bpKQ",
            "https://youtu.be/aqz-KE-bpKQ?si=abcdef&t=10",
            "https://youtu.be/aqz-KE-bpKQ/",
            "https://www.youtube.com/shorts/aqz-KE-bpKQ",
            "https://youtube.com/shorts/aqz-KE-bpKQ?feature=share",
            "https://www.youtube.com/embed/aqz-KE-bpKQ?start=30",
            "https://www.youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "https://youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "https://WWW.YouTube.com/watch?v=aqz-KE-bpKQ",
            "https://www.youtube.com:443/watch?v=aqz-KE-bpKQ",
            "  https://youtu.be/aqz-KE-bpKQ \n",
            "youtu.be/aqz-KE-bpKQ",
            "www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ#t=1m",
        ] {
            assert_eq!(ok(s), ID, "{s}");
        }
        assert_eq!(ok("https://youtu.be/_-0123456Zz"), "_-0123456Zz");
    }

    #[test]
    fn canonical_url_is_rebuilt_from_the_id() {
        let id = parse_youtube_url("https://youtu.be/aqz-KE-bpKQ?list=PLx&t=5").unwrap();
        assert_eq!(
            id.canonical_url(),
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
        );
    }

    #[test]
    fn refuses_everything_else() {
        for s in [
            "",
            "   ",
            "aqz-KE-bpKQ",
            "javascript:alert(1)//youtube.com/watch?v=aqz-KE-bpKQ",
            "http://www.youtube.com/watch?v=aqz-KE-bpKQ",
            "ftp://youtube.com/watch?v=aqz-KE-bpKQ",
            "file:///etc/passwd",
            "data:text/html,youtube.com",
            // Other hosts, look-alikes and user info.
            "https://youtube.com@evil.example/watch?v=aqz-KE-bpKQ",
            "https://evil.example@youtube.com/watch?v=aqz-KE-bpKQ",
            "https://user:pw@www.youtube.com/watch?v=aqz-KE-bpKQ",
            "https://evil.example/watch?v=aqz-KE-bpKQ",
            "https://notyoutube.com/watch?v=aqz-KE-bpKQ",
            "https://youtube.com.evil.example/watch?v=aqz-KE-bpKQ",
            "https://www.youtube.co/watch?v=aqz-KE-bpKQ",
            "https://youtu.be.evil.example/aqz-KE-bpKQ",
            "https://www.youtu.be/aqz-KE-bpKQ",
            "https://evil.example/?u=https://youtu.be/aqz-KE-bpKQ",
            "https://142.250.0.1/watch?v=aqz-KE-bpKQ",
            "https://[::1]/watch?v=aqz-KE-bpKQ",
            "https://www.youtube.com:8443/watch?v=aqz-KE-bpKQ",
            "https://www.youtube.com./watch?v=aqz-KE-bpKQ",
            // Wrong paths.
            "https://www.youtube.com/",
            "https://www.youtube.com/playlist?list=PL123",
            "https://www.youtube.com/channel/UCaqz-KE-bpKQ",
            "https://www.youtube.com/@someone",
            "https://www.youtube.com/v/aqz-KE-bpKQ",
            "https://www.youtube.com/live/aqz-KE-bpKQ",
            "https://www.youtube.com/watch?vv=aqz-KE-bpKQ",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/watch/aqz-KE-bpKQ",
            "https://www.youtube.com/shorts/",
            "https://www.youtube.com/shorts/aqz-KE-bpKQ/extra",
            "https://www.youtube-nocookie.com/watch?v=aqz-KE-bpKQ",
            "https://m.youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "https://evil.youtube-nocookie.com/embed/aqz-KE-bpKQ",
            "https://youtube-nocookie.com.evil.example/embed/aqz-KE-bpKQ",
            "https://youtu.be/",
            "https://youtu.be/watch?v=aqz-KE-bpKQ",
            // Bad ids.
            "https://youtu.be/aqz-KE-bpK",
            "https://youtu.be/aqz-KE-bpKQQ",
            "https://youtu.be/aqz-KE-bp%4BQ",
            "https://youtu.be/aqz+KE-bpKQ",
            "https://youtu.be/aqz.KE-bpKQ",
            "https://youtu.be/..%2F..%2Fetc",
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ%00",
            "https://www.youtube.com/watch?v=../../../../x",
            "https://www.youtube.com/watch?v=-o%20--exec",
            "https://www.youtube.com/watch?v=aqz-KE-bpKé",
            "https://www.youtube.com/watch?v=",
            // Whitespace or control characters inside.
            "https://youtu.be/aqz-KE-bpKQ --exec x",
            "https://youtu.be/aqz-KE\u{0}-bpKQ",
        ] {
            assert!(
                matches!(parse_youtube_url(s), Err(EngineError::InvalidVideoUrl)),
                "{s:?} accepted"
            );
        }
    }

    #[test]
    fn first_v_parameter_wins() {
        assert_eq!(
            ok("https://www.youtube.com/watch?v=aqz-KE-bpKQ&v=xxxxxxxxxxx"),
            ID
        );
        assert!(parse_youtube_url("https://www.youtube.com/watch?v=bad&v=aqz-KE-bpKQ").is_err());
    }
}

/// The first media link in `text` (a dictated or pasted sentence): a word
/// that is a YouTube link, or that starts with `https://` and is accepted
/// by [`parse_media_link`]; trailing punctuation dropped. A bare domain is
/// not taken from a sentence (any word with a dot would be).
pub fn find_link(text: &str) -> Option<String> {
    text.split_whitespace()
        .map(|w| w.trim_end_matches(['.', ',', ';', '!', '?', ')', '"', '\'', '»']))
        .find(|w| {
            parse_youtube_url(w).is_ok()
                || (w.to_ascii_lowercase().starts_with("https://") && parse_media_link(w).is_ok())
        })
        .map(str::to_string)
}

#[cfg(test)]
mod media_link_tests {
    use super::*;

    #[test]
    fn any_public_https_link_is_accepted_and_normalised() {
        let l = parse_media_link("https://media.example.org/watch?v=abc&utm_source=x#t=3").unwrap();
        assert_eq!(
            l,
            MediaLink::Other(Url::parse("https://media.example.org/watch?v=abc").unwrap())
        );
        assert_eq!(l.for_yt_dlp(), "https://media.example.org/watch?v=abc");
        assert!(l.known_key().is_none());
        // Without a scheme: https.
        assert_eq!(
            parse_media_link("media.example.org/a/b")
                .unwrap()
                .for_yt_dlp(),
            "https://media.example.org/a/b"
        );
        // YouTube by its id shape: the canonical link, the key known.
        let y = parse_media_link("youtu.be/aqz-KE-bpKQ?si=x").unwrap();
        assert_eq!(
            y.for_yt_dlp(),
            "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
        );
        assert_eq!(y.known_key().unwrap().as_key(), "youtube:aqz-KE-bpKQ");
    }

    #[test]
    fn local_credentials_and_other_schemes_are_refused() {
        for (s, private) in [
            ("http://media.example.org/a", false),
            ("ftp://media.example.org/a", false),
            ("file:///etc/passwd", false),
            ("https://u:p@media.example.org/a", false),
            ("https://media.example.org:8443/a", false),
            ("https://93.184.215.14/a.mp3", false),
            ("https://media.example.org/a --exec x", false),
            ("", false),
            ("just words", false),
            ("https://127.0.0.1/a.mp3", true),
            ("https://[::1]/a.mp3", true),
            ("https://192.168.1.4/a.mp3", true),
            ("https://localhost/a.mp3", true),
            ("https://nas.local/a.mp3", true),
            ("https://router/a.mp3", true),
            ("https://169.254.169.254/latest/meta-data/", true),
        ] {
            match parse_media_link(s) {
                Err(EngineError::LinkNotPublic) => assert!(private, "{s:?}"),
                Err(EngineError::InvalidVideoUrl) => assert!(!private, "{s:?}"),
                other => panic!("{s:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_link_is_found_in_a_sentence() {
        assert_eq!(
            find_link("prends https://media.example.org/v/1. merci").as_deref(),
            Some("https://media.example.org/v/1")
        );
        assert_eq!(
            find_link("isole youtu.be/aqz-KE-bpKQ").as_deref(),
            Some("youtu.be/aqz-KE-bpKQ")
        );
        assert_eq!(find_link("bonjour.voici rien"), None);
        assert_eq!(find_link("https://192.168.1.2/a"), None);
    }

    #[test]
    fn keys_stems_and_stored_forms() {
        let y = MediaKey::new("Youtube", "aqz-KE-bpKQ").unwrap();
        assert_eq!(y.as_key(), "youtube:aqz-KE-bpKQ");
        assert_eq!(y.stem(), "aqz-KE-bpKQ");
        assert_eq!(y.result_part(), "aqz-KE-bpKQ");
        assert!(MediaKey::new("youtube", "not an id").is_none());
        let v = MediaKey::new("Vimeo", "12345").unwrap();
        assert_eq!(v.as_key(), "vimeo:12345");
        let stem = v.stem();
        assert!(is_stem(&stem) && stem.len() == 25, "{stem}");
        assert!(is_stem("aqz-KE-bpKQ"));
        assert!(!is_stem("../x") && !is_stem("README"));
        // Odd ids never reach a file name.
        let odd = MediaKey::new("generic", "a/b/../c?d").unwrap();
        assert!(is_stem(&odd.stem()));
        assert!(MediaKey::new("gen eric", "a").is_none());
        assert!(MediaKey::new("generic", "a b").is_none());
        assert!(MediaKey::new("generic", "").is_none());
        // Stored keys: written before (a bare YouTube id) and now.
        assert_eq!(MediaKey::from_stored("aqz-KE-bpKQ"), Some(y.clone()));
        assert_eq!(MediaKey::from_stored("youtube:aqz-KE-bpKQ"), Some(y));
        assert_eq!(MediaKey::from_stored("vimeo:12345"), Some(v));
        assert_eq!(MediaKey::from_stored("nonsense"), None);
    }
}
