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

//! Sound a page of the page view plays (a voice message, a video): while
//! any tab plays, the hands-free listener hears nothing as speech, so what
//! the loudspeakers give back of it never becomes an utterance.
//!
//! The signal is the engine's own where it has one (WebView2's
//! `IsDocumentPlayingAudio`, every kind of page audio, nothing the page can
//! fake); elsewhere a fixed script of ours watches the page's media
//! elements and the host asks it ([`PAGE_MEDIA_SCRIPT`]). The listener
//! keeps its usual echo tail after the last tab stops
//! (`cs_agent::handsfree::ECHO_TAIL`).

use std::collections::BTreeSet;
use std::sync::Mutex;

/// The tabs whose page plays sound now. Managed by the app.
#[derive(Debug, Default)]
pub struct MediaGate {
    playing: Mutex<BTreeSet<u64>>,
}

/// What a report changed, for the log line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The first tab started: the listener goes deaf.
    Closed,
    /// The last tab stopped: the listener hears again (after the tail).
    Opened,
}

impl MediaGate {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeSet<u64>> {
        self.playing.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tab `tab` plays sound (`true`) or stopped. The change of the whole
    /// gate, if this report made one.
    pub fn report(&self, tab: u64, playing: bool) -> Option<Change> {
        let mut set = self.lock();
        let before = !set.is_empty();
        if playing {
            set.insert(tab);
        } else {
            set.remove(&tab);
        }
        let after = !set.is_empty();
        let change = match (before, after) {
            (false, true) => Some(Change::Closed),
            (true, false) => Some(Change::Opened),
            _ => None,
        };
        if let Some(c) = change {
            // Tab ids only: never a site or a title.
            log::info!(
                "media gate: {} (tab {tab})",
                match c {
                    Change::Closed => "a page plays sound, speech is not heard",
                    Change::Opened => "no page plays sound, speech is heard again",
                }
            );
        }
        change
    }

    /// A tab closed: its sound stops with it.
    pub fn forget(&self, tab: u64) {
        self.report(tab, false);
    }

    /// Whether any page plays sound now.
    pub fn playing(&self) -> bool {
        !self.lock().is_empty()
    }
}

/// Main frame, at document start (`initialization_script`): which media
/// elements play, attached to the document or not (a page often plays a
/// voice message through an `Audio` it never attaches). Read by the host
/// with `window.__csMediaPlaying()`; defined once, not writable. A page
/// can lie to it, which only makes the assistant deaf to the room while
/// that page is open, the same as a page that really plays. Empty where
/// the engine reports the page's sound itself (WebView2): the page is then
/// left as it is.
pub const PAGE_MEDIA_SCRIPT: &str = if cfg!(windows) { "" } else { PAGE_MEDIA_WATCH };

const PAGE_MEDIA_WATCH: &str = r#"(() => {
  if (window.__csMediaPlaying) return;
  const live = new Set();
  const hooked = new WeakSet();
  const stop = e => live.delete(e.currentTarget || e.target);
  const hook = el => {
    if (hooked.has(el)) return;
    hooked.add(el);
    for (const t of ['pause', 'ended', 'emptied']) el.addEventListener(t, stop);
  };
  document.addEventListener('playing', e => {
    if (e.target instanceof HTMLMediaElement) { hook(e.target); live.add(e.target); }
  }, true);
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    hook(this);
    this.addEventListener('playing', () => live.add(this), {once: true});
    return play.apply(this, arguments);
  };
  Object.defineProperty(window, '__csMediaPlaying', {
    value: () => [...live].some(m => !m.paused && !m.ended && !m.muted && m.volume > 0),
  });
})();"#;

/// The host's question to [`PAGE_MEDIA_SCRIPT`].
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const PAGE_MEDIA_QUERY: &str = "!!(window.__csMediaPlaying && window.__csMediaPlaying())";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_closes_with_the_first_tab_and_opens_with_the_last() {
        let g = MediaGate::default();
        assert!(!g.playing());
        assert_eq!(g.report(1, true), Some(Change::Closed));
        assert_eq!(g.report(2, true), None);
        assert_eq!(g.report(1, false), None);
        assert!(g.playing());
        assert_eq!(g.report(2, false), Some(Change::Opened));
        assert!(!g.playing());
    }

    #[test]
    fn repeated_reports_and_closed_tabs_change_nothing_twice() {
        let g = MediaGate::default();
        assert_eq!(g.report(3, true), Some(Change::Closed));
        assert_eq!(g.report(3, true), None);
        g.forget(3);
        assert!(!g.playing());
        assert_eq!(g.report(3, false), None);
        g.forget(9);
        assert!(!g.playing());
    }
}
