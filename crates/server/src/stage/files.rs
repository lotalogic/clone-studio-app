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

//! The stage page's files: from a directory in development (`stage/dist`
//! of the repository, or `CLONE_STUDIO_STAGE_DIR`), from the binary in
//! release (feature `embed-stage`, which embeds `stage/dist` at build
//! time), or a small built-in page saying the page is not built.
//!
//! Paths are checked segment by segment: no `..`, no `.`, no hidden files,
//! no backslashes or NULs, no absolute paths; directories are never listed.

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use std::path::{Path, PathBuf};

/// The directory overriding the default one.
pub const DIR_ENV: &str = "CLONE_STUDIO_STAGE_DIR";

/// Where the page's files come from.
#[derive(Debug, Clone)]
pub enum StaticFiles {
    Dir(PathBuf),
    #[cfg(feature = "embed-stage")]
    Embedded,
    Placeholder,
}

#[cfg(feature = "embed-stage")]
static EMBEDDED: include_dir::Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../stage/dist");

const PLACEHOLDER: &str = "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Clone Studio</title>\
<style>body{font:16px system-ui,sans-serif;margin:0;display:grid;place-items:center;min-height:100vh;\
background:#111;color:#eee}main{max-width:32rem;padding:1rem}code{background:#333;padding:0 .3em}</style>\
</head><body><main><h1>The stage page is not built</h1><p>Clone Studio serves the stage from \
<code>stage/dist</code>. Build it (<code>npm run stage:build</code>), or point \
<code>CLONE_STUDIO_STAGE_DIR</code> at a built page, then reload.</p></main></body></html>";

impl StaticFiles {
    /// The configured source: `CLONE_STUDIO_STAGE_DIR`, else the embedded
    /// page, else `stage/dist` of the source tree, else the placeholder.
    pub fn from_env() -> Self {
        if let Some(d) = std::env::var_os(DIR_ENV).map(PathBuf::from) {
            return Self::dir_or_placeholder(d);
        }
        #[cfg(feature = "embed-stage")]
        {
            Self::Embedded
        }
        #[cfg(not(feature = "embed-stage"))]
        Self::dir_or_placeholder(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stage/dist"))
    }

    pub fn dir_or_placeholder(d: PathBuf) -> Self {
        if d.join("index.html").is_file() {
            Self::Dir(d)
        } else {
            log::info!(
                "stage: no built page in {}; serving a placeholder",
                d.display()
            );
            Self::Placeholder
        }
    }

    /// `path` is what follows `/stage/` ("" for the page itself).
    pub fn serve(&self, path: &str) -> Response {
        let path = if path.is_empty() { "index.html" } else { path };
        let Some(clean) = checked(path) else {
            return (StatusCode::NOT_FOUND, "Not found").into_response();
        };
        let (bytes, dev) = match self {
            Self::Dir(d) => {
                let p = d.join(&clean);
                match std::fs::read(&p) {
                    Ok(b) if p.is_file() => (b, true),
                    _ => return (StatusCode::NOT_FOUND, "Not found").into_response(),
                }
            }
            #[cfg(feature = "embed-stage")]
            Self::Embedded => match EMBEDDED.get_file(&clean) {
                Some(f) => (f.contents().to_vec(), false),
                None => return (StatusCode::NOT_FOUND, "Not found").into_response(),
            },
            Self::Placeholder if clean == "index.html" => (PLACEHOLDER.as_bytes().to_vec(), true),
            Self::Placeholder => return (StatusCode::NOT_FOUND, "Not found").into_response(),
        };
        let mut r = Response::new(Body::from(bytes));
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(content_type(&clean)),
        );
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(if dev { "no-store" } else { "no-cache" }),
        );
        r
    }
}

/// A safe relative path, or `None`.
pub fn checked(path: &str) -> Option<String> {
    if path.len() > 512 || path.contains('\\') || path.contains('\0') || path.starts_with('/') {
        return None;
    }
    let segments: Vec<&str> = path.split('/').collect();
    let ok = segments
        .iter()
        .all(|s| !s.is_empty() && !s.starts_with('.') && !s.contains(':') && !s.contains('%'));
    ok.then(|| segments.join("/"))
}

pub fn content_type(path: &str) -> &'static str {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_checked() {
        assert_eq!(checked("index.html").as_deref(), Some("index.html"));
        assert_eq!(
            checked("assets/app-1.js").as_deref(),
            Some("assets/app-1.js")
        );
        for bad in [
            "../secret",
            "assets/../../x",
            "./a",
            ".env",
            "a//b",
            "/etc/passwd",
            "a\\b",
            "a%2e%2e/b",
            "C:x",
            "a/",
            "\0",
        ] {
            assert_eq!(checked(bad), None, "{bad}");
        }
    }

    #[test]
    fn content_types() {
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(content_type("a/b.MJS"), "text/javascript; charset=utf-8");
        assert_eq!(content_type("x.bin"), "application/octet-stream");
    }

    #[test]
    fn a_directory_serves_files_and_nothing_outside() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("dist/assets")).unwrap();
        std::fs::write(d.path().join("dist/index.html"), "<p>stage</p>").unwrap();
        std::fs::write(d.path().join("dist/assets/a.js"), "1").unwrap();
        std::fs::write(d.path().join("secret.txt"), "no").unwrap();
        let f = StaticFiles::dir_or_placeholder(d.path().join("dist"));
        assert!(matches!(f, StaticFiles::Dir(_)));
        let r = f.serve("");
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(
            f.serve("assets/a.js").headers()[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        assert_eq!(f.serve("../secret.txt").status(), StatusCode::NOT_FOUND);
        assert_eq!(
            f.serve("assets").status(),
            StatusCode::NOT_FOUND,
            "no listing"
        );
        let missing = StaticFiles::dir_or_placeholder(d.path().join("nothing"));
        assert!(matches!(missing, StaticFiles::Placeholder));
        assert_eq!(missing.serve("").status(), StatusCode::OK);
        assert_eq!(missing.serve("app.js").status(), StatusCode::NOT_FOUND);
    }
}
