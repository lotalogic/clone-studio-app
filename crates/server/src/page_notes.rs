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

//! The host's own search for voice notes in the discussion open on a web
//! page (`clone_voice {from_page}`): wait until the conversation has drawn
//! its messages, look at its audio items (again for a while when none is
//! seen yet), and when none is suitable, scroll the conversation up screen
//! by screen (a chat loads older messages as it is scrolled, and a
//! virtualised list renders only what is near the view), saving a suitable
//! note while it is rendered. One implementation for the app and for the
//! real-WebView probe (`page_discussion_probe`), over
//! [`PageDriver`](crate::page_steps::PageDriver) and a [`NoteSaver`].
//!
//! Nothing site-specific: the conversation is found by layout
//! (`page_controls.js` `conversation`), notes by their media element or a
//! time-shaped control. The log says what each look saw, in counts and
//! lengths only, never the page's words.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cs_lang::{Lang, tr, trn};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::page::{PageElement, PaneFacts};
use crate::page_steps::PageDriver;
use crate::reference::MIN_SPEECH_SECS;
use crate::studio::ApiResult;

/// How often the conversation is measured while it settles.
pub const POLL: Duration = Duration::from_millis(100);
/// Unchanged this long: the conversation has drawn what it shows.
pub const STABLE_FOR: Duration = Duration::from_millis(500);
/// The longest wait for a discussion just opened to settle.
pub const SETTLE_MAX: Duration = Duration::from_secs(5);
/// The longest wait for older messages to load after a scroll.
pub const SCROLL_SETTLE_MAX: Duration = Duration::from_secs(3);
/// No audio item with a length seen yet: looked at again this long.
pub const LOOK_AGAIN_FOR: Duration = Duration::from_secs(4);
pub const LOOK_EVERY: Duration = Duration::from_millis(500);
/// Screens scrolled up at most, per search ("Look further up" goes on from
/// where the last one stopped).
pub const SCREENS_UP: u32 = 8;
/// Once a note is found while scrolling, screens looked at for more.
pub const MORE_AFTER_FOUND: u32 = 2;

/// Saves the media items `ids` of the latest look (hover, options,
/// download), while they are rendered; the files saved.
#[async_trait]
pub trait NoteSaver: Send + Sync {
    async fn save(&self, ids: Vec<String>) -> ApiResult<Vec<String>>;
}

/// What the search is doing, for its progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotesPhase {
    Looking,
    Up { screen: u32, of: u32 },
}

/// How a search ended.
#[derive(Debug, Clone, PartialEq)]
pub enum NotesOutcome {
    /// At least one note saved.
    Found,
    /// No audio item at all, after `screens` screens scrolled up.
    NoneSeen { screens: u32, at_top: bool },
    /// Audio items with a length, all under the clone minimum.
    TooShort {
        lengths: Vec<f64>,
        screens: u32,
        at_top: bool,
    },
    /// Audio items whose length could not be read.
    Unreadable {
        count: u32,
        screens: u32,
        at_top: bool,
    },
    /// Suitable notes found, none could be saved.
    NotSaved { found: usize },
    /// The user stopped it.
    Cancelled,
}

impl NotesOutcome {
    /// The start of the discussion was reached: scrolling up again finds
    /// nothing more.
    pub fn at_top(&self) -> bool {
        match self {
            Self::NoneSeen { at_top, .. }
            | Self::TooShort { at_top, .. }
            | Self::Unreadable { at_top, .. } => *at_top,
            _ => false,
        }
    }

    /// Whether looking further up may still find one.
    pub fn may_look_further(&self) -> bool {
        matches!(
            self,
            Self::NoneSeen { .. } | Self::TooShort { .. } | Self::Unreadable { .. }
        ) && !self.at_top()
    }

    /// The outcome in one line for the step, in the user's language.
    pub fn line(&self, lang: Lang) -> String {
        let top = self.at_top();
        match self {
            Self::Found | Self::Cancelled => String::new(),
            Self::NoneSeen { screens: 0, .. } if !top => tr!(lang, clone_voice::notes::NONE_HERE),
            Self::NoneSeen { .. } if top => tr!(lang, clone_voice::notes::NONE_AT_ALL),
            Self::NoneSeen { screens, .. } => trn!(lang, clone_voice::NOTES_NONE_UP, *screens),
            Self::TooShort { lengths, .. } => {
                let mut l = lengths.clone();
                l.sort_by(|a, b| b.total_cmp(a));
                let shown: Vec<String> = l.iter().take(6).map(|s| format!("{s:.0} s")).collect();
                tr!(
                    lang,
                    clone_voice::notes::TOO_SHORT,
                    min = format!("{MIN_SPEECH_SECS:.0}"),
                    lengths = shown.join(", ")
                )
            }
            Self::Unreadable { count, .. } => trn!(lang, clone_voice::NOTES_UNREADABLE, *count),
            Self::NotSaved { .. } => tr!(lang, clone_voice::notes::NOT_SAVED),
        }
    }
}

/// What a search gave: the files saved and how it ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Collected {
    pub paths: Vec<String>,
    pub outcome: NotesOutcome,
}

/// What one look's audio items are, by the rule of
/// [`crate::page::pick_candidates`], explained for the log.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    /// Indices into the items, in the order to save them.
    pub picked: Vec<usize>,
    pub too_short: usize,
    /// Long enough but on the user's own side while the other person's
    /// are there.
    pub own_side: usize,
    /// Suitable, left out by `max`.
    pub beyond: usize,
}

/// The host of a page address ("web.example.org"), lowercase, no port.
fn host_of_address(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.split(':').next().unwrap_or("").to_ascii_lowercase()
}

/// Which of `items` to save (at most `max`) and why the others are not.
pub fn explain(items: &[PageElement], max: usize) -> Kept {
    let picked = crate::page::pick_candidates(items, max);
    let long: Vec<&PageElement> = items
        .iter()
        .filter(|e| e.duration_secs.is_some_and(|d| d >= MIN_SPEECH_SECS))
        .collect();
    let too_short = items
        .iter()
        .filter(|e| e.duration_secs.is_some_and(|d| d < MIN_SPEECH_SECS))
        .count();
    let left = long
        .iter()
        .filter(|e| e.side.as_deref() == Some("left"))
        .count();
    // The notes not offered for their side: all but the left ones when
    // some are on the left, else the user's own (right).
    let own_side = if left > 0 {
        long.len() - left
    } else {
        long.iter()
            .filter(|e| e.side.as_deref() == Some("right"))
            .count()
    };
    let beyond = long.len() - own_side - picked.len();
    Kept {
        picked,
        too_short,
        own_side,
        beyond,
    }
}

/// A note seen before, also when the page drew it again with another id.
fn key(e: &PageElement) -> Option<String> {
    let d = e.duration_secs?;
    let time = e.time.as_deref()?;
    Some(format!("{d:.1}|{time}|{}", e.side.as_deref().unwrap_or("")))
}

#[derive(Default)]
struct Seen {
    ids: HashSet<String>,
    keys: HashSet<String>,
    /// Every length seen once (a note seen on two looks counts once).
    lengths: Vec<f64>,
    counted: HashSet<String>,
    unknown: u32,
    picked: usize,
    looks: u32,
}

impl Seen {
    fn taken(&self, e: &PageElement) -> bool {
        self.ids.contains(&e.id) || key(e).is_some_and(|k| self.keys.contains(&k))
    }
    fn take(&mut self, e: &PageElement) {
        self.ids.insert(e.id.clone());
        if let Some(k) = key(e) {
            self.keys.insert(k);
        }
    }
    fn count(&mut self, e: &PageElement) {
        let Some(d) = e.duration_secs else { return };
        let k = key(e).unwrap_or_else(|| e.id.clone());
        if self.counted.insert(k) {
            self.lengths.push(d);
        }
    }
}

/// Waits until the conversation's rendered content is unchanged for
/// [`STABLE_FOR`], at most `max`: its facts then.
async fn settle(d: &dyn PageDriver, max: Duration, stop: &CancellationToken) -> Option<PaneFacts> {
    let start = Instant::now();
    let (mut last, mut stable, mut waited) =
        (None::<Option<PaneFacts>>, Duration::ZERO, Duration::ZERO);
    loop {
        if stop.is_cancelled() {
            return last.flatten();
        }
        let now = d
            .run(json!({"action": "pane"}))
            .await
            .ok()
            .and_then(|r| r.pane);
        let same = last.as_ref().is_some_and(|l| {
            l.map(|p| (p.items, p.nodes, p.height as i64))
                == now.map(|p| (p.items, p.nodes, p.height as i64))
        });
        if same {
            stable += POLL;
        } else {
            stable = Duration::ZERO;
            last = Some(now);
        }
        if stable >= STABLE_FOR {
            log::info!(
                "collect: the conversation settled ({} ms)",
                start.elapsed().as_millis()
            );
            return now;
        }
        if waited >= max {
            log::info!(
                "collect: the conversation still changes after {} ms: looked at as it is",
                start.elapsed().as_millis()
            );
            return now;
        }
        d.pause(POLL).await;
        waited += POLL;
    }
}

/// One look at the conversation's audio items: those not saved yet are
/// explained and the suitable ones saved at once (while rendered).
async fn look(
    d: &dyn PageDriver,
    saver: &dyn NoteSaver,
    seen: &mut Seen,
    paths: &mut Vec<String>,
    max: usize,
    screen: u32,
    since: Instant,
) -> ApiResult<u32> {
    let r = d
        .run(json!({"action": "inspect", "kind": "audio", "min_secs": 0}))
        .await?;
    seen.looks += 1;
    let mut r = r;
    // The site's icons say whose a note is better than its place on the
    // screen: they win over the geometry, so the user's own notes are
    // never offered as the other person's voice.
    let own = crate::own_messages::OwnReader::for_host(&host_of_address(&r.address));
    let mut by_marks = 0;
    for e in &mut r.elements {
        if let Some(side) = own.side_of_marks(&e.marks) {
            by_marks += 1;
            e.side = Some(side.into());
        }
    }
    if by_marks > 0 {
        log::info!("collect: {by_marks} note(s) sided by the site's icons");
    }
    let fresh: Vec<PageElement> = r
        .elements
        .iter()
        .filter(|e| !seen.taken(e))
        .cloned()
        .collect();
    for e in &r.elements {
        seen.count(e);
    }
    let m = r.media_seen.clone().unwrap_or_default();
    seen.unknown = seen.unknown.max(m.unknown);
    let kept = explain(&fresh, max.saturating_sub(paths.len()));
    let lengths: Vec<String> = r
        .elements
        .iter()
        .filter_map(|e| e.duration_secs)
        .map(|s| format!("{s:.0}"))
        .collect();
    let sides = |s: Option<&str>| r.elements.iter().filter(|e| e.side.as_deref() == s).count();
    let from: Vec<String> = m.from.iter().map(|(k, n)| format!("{k} {n}")).collect();
    let p = r.pane.unwrap_or_default();
    log::info!(
        "collect: look {} (screen {screen}, {} ms after the open): {} audio items, {} with a length ({}), {} without; lengths [{}] s; sides left {}, right {}, unknown {}; kept {} (too short {}, own side {}, beyond the {max} {}, already taken {}); pane {} items, {} nodes, scrolled {:.0} of {:.0} (view {:.0}, measured {})",
        seen.looks,
        since.elapsed().as_millis(),
        m.known + m.unknown,
        m.known,
        if from.is_empty() {
            "-".into()
        } else {
            from.join(", ")
        },
        m.unknown,
        lengths.join(", "),
        sides(Some("left")),
        sides(Some("right")),
        sides(None),
        kept.picked.len(),
        kept.too_short,
        kept.own_side,
        kept.beyond,
        r.elements.len() - fresh.len(),
        p.items,
        p.nodes,
        p.top,
        p.height,
        p.view,
        r.pane.is_some(),
    );
    for &i in &kept.picked {
        let e = &fresh[i];
        log::info!(
            "collect: candidate {:.0} s (from {})",
            e.duration_secs.unwrap_or(0.0),
            e.duration_from.as_deref().unwrap_or("?")
        );
    }
    if !kept.picked.is_empty() {
        let ids = kept.picked.iter().map(|&i| fresh[i].id.clone()).collect();
        for &i in &kept.picked {
            seen.take(&fresh[i]);
        }
        seen.picked += kept.picked.len();
        let saved = saver.save(ids).await?;
        log::info!("collect: {} of {} saved", saved.len(), kept.picked.len());
        for p in saved {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    Ok(m.known)
}

/// Searches the discussion open for up to `max` voice notes long enough
/// to clone from, and saves them. `further_up`: a "Look further up" after
/// an earlier search (the conversation is where it left it; scrolling goes
/// on at once). `opened`: when the discussion was opened (the log).
pub async fn collect(
    d: &dyn PageDriver,
    saver: &dyn NoteSaver,
    max: usize,
    further_up: bool,
    opened: Option<Instant>,
    stop: &CancellationToken,
    progress: &(dyn Fn(NotesPhase) + Send + Sync),
) -> ApiResult<Collected> {
    let since = opened.unwrap_or_else(Instant::now);
    let mut seen = Seen::default();
    let mut paths: Vec<String> = Vec::new();
    progress(NotesPhase::Looking);
    if !further_up {
        settle(d, SETTLE_MAX, stop).await;
        // Nothing with a length yet: the messages may still be drawing.
        let mut waited = Duration::ZERO;
        loop {
            let known = look(d, saver, &mut seen, &mut paths, max, 0, since).await?;
            if !paths.is_empty() || known > 0 || waited >= LOOK_AGAIN_FOR {
                break;
            }
            if stop.is_cancelled() {
                return Ok(Collected {
                    paths,
                    outcome: NotesOutcome::Cancelled,
                });
            }
            d.pause(LOOK_EVERY).await;
            waited += LOOK_EVERY;
        }
        if !paths.is_empty() {
            return Ok(Collected {
                paths,
                outcome: NotesOutcome::Found,
            });
        }
    }
    let (mut screens, mut tops, mut at_top) = (0u32, 0u32, false);
    let mut extra: Option<u32> = None;
    for screen in 1..=SCREENS_UP {
        if stop.is_cancelled() {
            break;
        }
        if paths.len() >= max || extra == Some(0) {
            break;
        }
        progress(NotesPhase::Up {
            screen,
            of: SCREENS_UP,
        });
        let s = d
            .run(json!({"action": "scroll", "direction": "up"}))
            .await?;
        if s.status == "scrolled" {
            screens += 1;
            tops = 0;
        } else {
            tops += 1;
        }
        settle(d, SCROLL_SETTLE_MAX, stop).await;
        let before = paths.len();
        look(d, saver, &mut seen, &mut paths, max, screen, since).await?;
        match extra.as_mut() {
            Some(e) => *e -= 1,
            None if paths.len() > before => extra = Some(MORE_AFTER_FOUND),
            None => {}
        }
        // Twice at the top, the list given time to load in between: the
        // start of the discussion.
        if tops >= 2 {
            at_top = true;
            break;
        }
    }
    let outcome = if !paths.is_empty() {
        NotesOutcome::Found
    } else if stop.is_cancelled() {
        NotesOutcome::Cancelled
    } else if seen.picked > 0 {
        NotesOutcome::NotSaved { found: seen.picked }
    } else if !seen.lengths.is_empty() {
        NotesOutcome::TooShort {
            lengths: seen.lengths.clone(),
            screens,
            at_top,
        }
    } else if seen.unknown > 0 {
        NotesOutcome::Unreadable {
            count: seen.unknown,
            screens,
            at_top,
        }
    } else {
        NotesOutcome::NoneSeen { screens, at_top }
    };
    log::info!(
        "collect: {} note(s) saved after {} look(s) and {screens} screen(s) up (at the top: {at_top}): {}",
        paths.len(),
        seen.looks,
        match &outcome {
            NotesOutcome::Found => "found",
            NotesOutcome::NoneSeen { .. } => "no audio item",
            NotesOutcome::TooShort { .. } => "all too short",
            NotesOutcome::Unreadable { .. } => "lengths unreadable",
            NotesOutcome::NotSaved { .. } => "not saved",
            NotesOutcome::Cancelled => "cancelled",
        }
    );
    Ok(Collected { paths, outcome })
}

#[cfg(test)]
mod tests;
