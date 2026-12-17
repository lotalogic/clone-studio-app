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

//! "Stay signed in" for a site (`page.rs`), its host-level sequence over
//! [`SessionHost`], so that `examples/page_session_probe.rs` drives the
//! app's own steps on a real WKWebView: the setting written, the view made
//! again in the site's identified store, its WebCrypto key file made once
//! (0600, folder 0700), and "forget" removing the store, its data and its
//! key. The trusted card's three answers (`yes`, `later`, `never`) go
//! through [`answer`].

use async_trait::async_trait;
use std::path::{Path, PathBuf};

pub use crate::settings::WebSession;

/// The kept sessions and the sites the user said never for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub sessions: Vec<WebSession>,
    pub never: Vec<String>,
}

impl Kept {
    /// An explicit forget must also prevent automatic re-enrolment.
    pub(crate) fn take_forgotten(&mut self, host: Option<&str>) -> Vec<WebSession> {
        let gone: Vec<WebSession> = self
            .sessions
            .iter()
            .filter(|w| host.is_none_or(|x| w.host == x))
            .cloned()
            .collect();
        self.sessions.retain(|w| !gone.iter().any(|g| g.id == w.id));
        for session in &gone {
            if cs_server::messaging_sites::keeps_session_by_default(&session.host)
                && !self.never.contains(&session.host)
            {
                self.never.push(session.host.clone());
            }
        }
        gone
    }
}

/// What the sequence needs of the app.
#[async_trait]
pub trait SessionHost: Send + Sync {
    /// Whether this system keeps a store apart (macOS 14+).
    fn supported(&self) -> bool;
    /// The site of the page shown, if any.
    fn shown_host(&self) -> Option<String>;
    /// The sites whose kept stores the views use now (one per tab that
    /// uses one; the others are private).
    fn using(&self) -> Vec<String>;
    async fn kept(&self) -> Kept;
    async fn save(&self, k: Kept) -> Result<(), String>;
    /// Where the keys live (under the data root).
    fn keys_dir(&self) -> Option<PathBuf>;
    /// The view made again for the page shown, in `store`; `None`: every
    /// view whose store is no longer kept, made private.
    async fn recreate(&self, store: Option<&WebSession>);
    /// The site's persistent store and its data deleted.
    async fn remove_store(&self, s: &WebSession);
    /// "Not this time": not asked again until the app restarts.
    fn later(&self, host: &str);
}

/// The stable WebCrypto key of session `id` under `dir`, made once (0600,
/// the folder 0700).
pub fn session_key_in(
    dir: &Path,
    id: &str,
) -> std::io::Result<[u8; crate::page_webcrypto::KEY_BYTES]> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(std::io::Error::other("bad session id"));
    }
    let path = dir.join(format!("{id}.key"));
    if let Ok(b) = std::fs::read(&path)
        && let Ok(k) = <[u8; crate::page_webcrypto::KEY_BYTES]>::try_from(b.as_slice())
    {
        return Ok(k);
    }
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let hex = cs_server::token::random_hex(crate::page_webcrypto::KEY_BYTES)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut key = [0u8; crate::page_webcrypto::KEY_BYTES];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0);
    }
    std::fs::write(&path, key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(key)
}

/// Keeps `host`'s session: a "never" given earlier is lifted (chosen now),
/// an identifier made once, its key made, and the view made again in its
/// store (the user signs in once more there).
pub async fn keep(h: &dyn SessionHost, host: &str) -> Result<(), String> {
    if !h.supported() {
        log::warn!("page: keep a session refused: this system cannot keep one apart");
        return Err("this system cannot keep a site's session apart".into());
    }
    let mut k = h.kept().await;
    let before = k.clone();
    k.never.retain(|n| n != host);
    if !k.sessions.iter().any(|w| w.host == host) {
        let id = cs_server::token::random_hex(16).map_err(|e| e.to_string())?;
        k.sessions.push(WebSession {
            host: host.to_string(),
            id,
        });
        log::info!("page: a session is kept for a site");
    }
    if k != before {
        h.save(k.clone()).await?;
    }
    let session = k.sessions.iter().find(|w| w.host == host).cloned();
    let key = session
        .as_ref()
        .zip(h.keys_dir())
        .and_then(|(w, d)| session_key_in(&d, &w.id).ok());
    if key.is_some() {
        log::info!("page: the site's key is ready; the view is made again in its store");
    } else {
        log::warn!("page: the site's WebCrypto key could not be made (the view stays private)");
    }
    h.recreate(session.as_ref()).await;
    Ok(())
}

/// Forgets kept sessions (`host`, or all): the setting, then (a view that
/// uses one made again private first) each store and its key. How many.
pub async fn forget(h: &dyn SessionHost, host: Option<&str>) -> Result<usize, String> {
    let mut k = h.kept().await;
    let gone = k.take_forgotten(host);
    if gone.is_empty() {
        return Ok(0);
    }
    h.save(k).await?;
    if h.using()
        .iter()
        .any(|using| gone.iter().any(|g| g.host == *using))
    {
        // Private again first: the store is deleted once no view uses it.
        h.recreate(None).await;
    }
    for g in &gone {
        h.remove_store(g).await;
        if let Some(dir) = h.keys_dir() {
            let _ = std::fs::remove_file(dir.join(format!("{}.key", g.id)));
        }
    }
    log::info!("page: {} site session(s) forgotten", gone.len());
    Ok(gone.len())
}

/// The trusted card's answer for `host`: `yes` keeps its session (if the
/// page still shows that site), `never` is remembered, anything else is
/// "not this time" (until the app restarts).
pub async fn answer(h: &dyn SessionHost, host: &str, answer: &str) -> Result<(), String> {
    log::info!("page: stay signed in? {answer}");
    match answer {
        "yes" => {
            if h.shown_host().as_deref() != Some(host) {
                log::info!("page: stay signed in: the page moved to another site; nothing kept");
                return Ok(());
            }
            keep(h, host).await
        }
        "never" => {
            let mut k = h.kept().await;
            if !k.never.iter().any(|n| n == host) {
                k.never.push(host.to_string());
                h.save(k).await?;
            }
            Ok(())
        }
        _ => {
            h.later(host);
            Ok(())
        }
    }
}
