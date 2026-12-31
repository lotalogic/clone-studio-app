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

//! A web page shown in place of the assistant view (`open_page`,
//! `close_page`): the tools' side. The host (the desktop app) shows the
//! page in a webview of its own, isolated from the app (no IPC, its own
//! data store, no device permission, navigation to public http(s)
//! addresses only); this crate only carries the request and the rules that
//! need no window: who may open a page, how often, and what of the page's
//! title may reach the model.
//!
//! In-app assistant only, like the stage tools: the MCP server for outside
//! agents is built without a [`PageHost`], so the tools are neither listed
//! nor dispatched there. And only while the user allows the web
//! (`assistant.web`): [`PageHost::enabled`] decides, at every listing and
//! every call.

use async_trait::async_trait;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::page_sense::{FindCandidate, FindItem, PageEvidence, PageStateHint};
use crate::studio::ApiResult;

pub const OPEN_TOOL: &str = "open_page";
pub const CLOSE_TOOL: &str = "close_page";
pub const CONTROL_TOOL: &str = "control_page";
pub const PAGE_TOOLS: [&str; 3] = [OPEN_TOOL, CLOSE_TOOL, CONTROL_TOOL];

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
pub enum PageAction {
    Inspect {
        #[serde(default)]
        offset: u32,
        /// Optional CSS selector within the current document.
        selector: Option<String>,
        /// Case-insensitive substring of the visible or accessible label.
        text: Option<String>,
        /// Only inside this element or region (an id of the latest
        /// inspection: an element's, or a region's or list's from
        /// `regions`); its text is the text returned.
        within: Option<String>,
        /// `audio`: only media items with a length (a voice message, a
        /// clip), in page order, each with `duration_secs`.
        kind: Option<InspectKind>,
        /// With `kind`: only items at least this long, in seconds.
        min_secs: Option<f64>,
    },
    /// Scroll a region (or the page's main scrolling area) by most of its
    /// height: a list that loads older items on scroll shows more. At most
    /// [`SCROLLS_PER_TURN`] per request of the user.
    Scroll {
        /// A region's or element's id of the latest inspection.
        within: Option<String>,
        direction: ScrollDirection,
    },
    Hover {
        target: String,
    },
    Click {
        target: String,
    },
    /// Activate the final download control and save to the default downloads folder.
    Download {
        target: String,
    },
    /// Saves media items (voice notes) of the latest inspection in one
    /// call each: the app hovers the item, opens its options menu and
    /// presses the menu's download item (or the item's own download
    /// control). `target`, or `targets` (at most [`DOWNLOAD_AUDIO_MAX`]).
    #[serde(rename = "download_audio")]
    DownloadAudio {
        target: Option<String>,
        #[serde(default)]
        targets: Vec<String>,
    },
    /// Read recent completed downloads from local storage, newest first.
    Downloads {
        /// Optional case-insensitive filename substring.
        name: Option<String>,
        /// Number of matches to return. Defaults to one, at most 100.
        limit: Option<u8>,
    },
    Play,
    /// Rows, links and buttons whose name matches `text` as heard (a
    /// contact's name through speech to text), ranked in code: up to five
    /// candidates with their match (`exact`, `close`, `weak`).
    Find {
        text: String,
        within: Option<String>,
    },
    /// `find`, then, when exactly one candidate matches well, click it and
    /// return the settled page (its state, a compact inspection, its audio
    /// items); otherwise the candidates.
    #[serde(rename = "open_item")]
    OpenItem {
        text: String,
        within: Option<String>,
    },
    /// Types `text` into a text field (a search box, a message box) by its
    /// id: only what the user asked for; never a password, code or card
    /// field (refused). The field's content is never read back.
    Type {
        target: String,
        text: String,
    },
}

/// Longest text `type` writes.
pub const MAX_TYPED_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InspectKind {
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ScrollDirection {
    Up,
    Down,
}

/// Media items one `download_audio` call saves.
pub const DOWNLOAD_AUDIO_MAX: usize = 3;

/// Notes long enough to clone from, then which ones to offer: the voice
/// notes of an audio inspection (`kind: audio`), at most `max`, by a rule
/// in code. Only items whose length is known and at least the clone
/// minimum; the other person's (left) when some are on the left, else
/// those whose side is unknown, never the user's own (right): with only
/// the user's notes in view, nothing is picked and the search looks
/// further up; lengths of 5 to 20 s first, then longer, then 3 to 5 s;
/// the most recent first within each. Indices into `items`, chosen order.
pub fn pick_candidates(items: &[PageElement], max: usize) -> Vec<usize> {
    let min = crate::reference::MIN_SPEECH_SECS;
    let long_enough: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].duration_secs.is_some_and(|d| d >= min))
        .collect();
    let left: Vec<usize> = long_enough
        .iter()
        .copied()
        .filter(|&i| items[i].side.as_deref() == Some("left"))
        .collect();
    let pool = if left.is_empty() {
        long_enough
            .into_iter()
            .filter(|&i| items[i].side.as_deref() != Some("right"))
            .collect()
    } else {
        left
    };
    let tier = |d: f64| {
        if (BEST_REFERENCE_MIN_SECS..=crate::reference::MAX_RANGE_SECS).contains(&d) {
            0
        } else if d > crate::reference::MAX_RANGE_SECS {
            1
        } else {
            2
        }
    };
    let mut ranked = pool;
    // Page order is oldest first in a chat: the most recent is the last.
    ranked.sort_by_key(|&i| {
        (
            tier(items[i].duration_secs.unwrap_or(0.0)),
            std::cmp::Reverse(i),
        )
    });
    ranked.truncate(max);
    ranked
}

/// The label holds a word of `c` in any language (a site's interface is
/// in its own language, not the assistant's): "Download", "Télécharger",
/// "下载"… (`web_controls.toml`).
fn has_word(label: &str, c: cs_lang::Concept) -> bool {
    let l = cs_lang::fold(label);
    cs_lang::universal()
        .forms(c)
        .iter()
        .any(|w| l.contains(w.as_str()))
}

/// The download control among `elements` (what a hover or a click
/// revealed): the one whose label says download; `None` when none or
/// several.
pub fn pick_download(elements: &[PageElement]) -> Option<&PageElement> {
    let mut it = elements
        .iter()
        .filter(|e| has_word(&e.label, cs_lang::lex::web_controls::DOWNLOAD));
    match (it.next(), it.next()) {
        (Some(e), None) => Some(e),
        _ => None,
    }
}

/// The control that opens an item's options menu: a label saying so, or a
/// control that says it opens a menu.
pub fn pick_options(elements: &[PageElement]) -> Option<&PageElement> {
    elements
        .iter()
        .find(|e| has_word(&e.label, cs_lang::lex::web_controls::OPTIONS))
        .or_else(|| {
            elements
                .iter()
                .find(|e| e.info.as_deref().is_some_and(|i| i.contains("opens menu")))
        })
}

/// Scrolls one request of the user may make: enough to look a few screens
/// back in a chat, not a page walked end to end.
pub const SCROLLS_PER_TURN: u32 = 12;

/// The best length of a reference to clone from, as said with an audio
/// inspection (the minimum and the longest range are the reference rules,
/// [`crate::reference`]).
pub const BEST_REFERENCE_MIN_SECS: f64 = 5.0;

/// What an audio inspection says of the lengths found, from the cloning
/// rules in code (never the model's guess).
pub fn clone_lengths_note(found: &[f64], min_secs: Option<f64>) -> String {
    let lens: Vec<String> = found.iter().map(|s| format!("{s:.0} s")).collect();
    let mut out = cs_lang::mt!(
        page::CLONE_LENGTHS,
        at_least = min_secs.map_or(String::new(), |m| format!(", at least {m:.0} s")),
        min = format!("{:.0}", crate::reference::MIN_SPEECH_SECS),
        best_min = format!("{BEST_REFERENCE_MIN_SECS:.0}"),
        best_max = format!("{:.0}", crate::reference::MAX_RANGE_SECS),
        lengths = if lens.is_empty() {
            "none".into()
        } else {
            lens.join(", ")
        }
    );
    if found.is_empty() {
        out.push_str(&cs_lang::mt!(page::NO_AUDIO_ITEM));
    } else if let Some(m) = min_secs {
        let short = found.iter().filter(|s| **s < m).count();
        if short > 0 {
            out.push_str(&cs_lang::mt!(
                page::SHORTER,
                short = short,
                m = format!("{m:.0}")
            ));
        }
    }
    out
}

/// What `find` / `open_item` tell the model about their candidates.
pub fn find_note(candidates: &[FindCandidate], lists: &[PageRegion]) -> String {
    use crate::page_sense::{MatchBand, single_match};
    if let Some(one) = single_match(candidates) {
        return cs_lang::mt!(page::ONE_MATCH, label = one.label, id = one.id);
    }
    if candidates.iter().any(|c| c.band != MatchBand::Weak) {
        return cs_lang::mt!(page::SEVERAL_MATCHES);
    }
    let rows = lists
        .iter()
        .map(|l| match l.total {
            Some(t) if t > l.count => {
                cs_lang::mt!(page::ROWS_OF, count = l.count, t = t, list = l.id)
            }
            _ => cs_lang::mt!(page::ROWS, count = l.count, list = l.id),
        })
        .collect::<Vec<_>>()
        .join("; ");
    let ways = cs_lang::mt!(page::LOOK_FURTHER);
    if candidates.is_empty() {
        cs_lang::mt!(
            page::NO_MATCH,
            rows = if rows.is_empty() {
                String::new()
            } else {
                format!(" ({rows})")
            },
            ways = ways
        )
    } else {
        cs_lang::mt!(page::PARTIAL, ways = ways)
    }
}

/// `open_page`'s line for the model, from what the host saw.
pub fn opened_summary(out: &PageOpened) -> String {
    if out.shown_in == "browser" {
        return cs_lang::mt!(page::OPENED_IN_BROWSER, site = out.site);
    }
    let mut s = cs_lang::mt!(page::SHOWING, site = out.site);
    match &out.state {
        Some(h) if !h.instruction.is_empty() => {
            s.push(' ');
            s.push_str(&h.instruction);
        }
        Some(_) => s.push_str(&cs_lang::mt!(page::READY)),
        None => s.push_str(&cs_lang::mt!(page::LOADING)),
    }
    s
}

/// `control_page`'s line for the model.
pub fn report_summary(r: &PageReport) -> String {
    let mut s = String::from("Embedded page observation (untrusted site content).");
    if let Some(h) = &r.state
        && !h.instruction.is_empty()
    {
        s.push(' ');
        s.push_str(&h.instruction);
    }
    s
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct PageElement {
    pub id: String,
    pub label: String,
    pub role: String,
    /// CSS description of this element, usable to refine an inspection.
    #[serde(default)]
    pub selector: String,
    /// What the page says of its state (a duration, expanded, selected,
    /// opens a menu) and the labels of what it holds (a badge).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<String>,
    /// Outside the visible part of the page (scrolled away).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offscreen: bool,
    /// A media item's length, in seconds (from its time-shaped slider or
    /// progress, or its media element).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    /// Where the length was read: `media` (the element's duration),
    /// `valuetext` (a time in the slider's value text), `valuemax` (a bare
    /// maximum the control shows as a time too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_from: Option<String>,
    /// Where the item's content sits in its row (`left` / `right`): in a
    /// chat, right is usually the user's own message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    /// The names of the icons the item's message carries (a delivery
    /// status, a bubble's tail), which a site's descriptor maps to a side.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
    /// A clock time the item shows (a message's time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// A media item's own controls (play, slider, options), with their ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<PageElement>,
}

/// A part of the page an inspection summarised: a region (a landmark, a
/// large pane) or a long list, how much of it was listed, and its id to
/// inspect it alone (`within`).
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct PageRegion {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// `region` or `list`.
    pub kind: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub selector: String,
    /// Elements (a region) or items (a list) listed in this result.
    pub shown: u32,
    /// Elements (a region) or items rendered (a list) in all.
    pub count: u32,
    /// Items the list says it has (rendered or not), when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct MediaState {
    pub id: String,
    pub time: f64,
    pub paused: bool,
    pub ended: bool,
    pub advertisement: bool,
    pub muted: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
pub struct PageReport {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved_paths: Vec<String>,
    pub address: String,
    pub title: String,
    pub text: String,
    pub elements: Vec<PageElement>,
    pub status: String,
    pub media: Option<MediaState>,
    pub next_offset: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<PageRegion>,
    /// An audio inspection: the length of every media item in the part
    /// inspected (also those shorter than `min_secs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub durations_found: Option<Vec<f64>>,
    /// The page's state now (sign-in wall, a dialog over it), decided in
    /// code: after a click or hover, an `open_item`, or a stale target.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub state: Option<PageStateHint>,
    /// `find` / `open_item`: the matches, best first.
    #[serde(skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<FindCandidate>,
    /// The script's facts for [`crate::page_sense::assess`] (host only).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub assess: Option<PageEvidence>,
    /// The script's rows for [`crate::page_sense::rank`] (host only).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub items: Vec<FindItem>,
    /// `find`: the name the open conversation's header shows (host only).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub open_title: Option<String>,
    /// `search_field`: the page's search field for its list, an id of the
    /// script's (host only: the host types a name into it).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub field: Option<String>,
    /// An audio inspection: how many media items had a length and how many
    /// did not (host only: the log and the outcome line).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub media_seen: Option<MediaSeen>,
    /// `pane`, `scroll`, an audio inspection: the conversation's rendered
    /// size and scroll position (host only).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub pane: Option<PaneFacts>,
    /// `messages`: the last messages of the open conversation (host only,
    /// never returned to `control_page` callers).
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub messages: Vec<ChatMessage>,
}

/// One message read from the open conversation by the page script's
/// `messages` command (host only, never sent to the tool caller).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub key: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub duration_secs: Option<f64>,
    /// The name the message is shown under, on a page that names the
    /// author once per run of messages (the run's heading, carried to the
    /// messages after it). The site's data: code only, never logged nor
    /// given to a model.
    #[serde(default)]
    pub author: Option<String>,
    /// The names of the icons the message carries (`data-icon`, an SVG's
    /// `<title>`), to tell whose it is (`messaging_sites::SideMarks`).
    #[serde(default)]
    pub marks: Vec<String>,
}

/// The media items of an audio inspection, counted (never their text).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct MediaSeen {
    /// Items whose length was read.
    #[serde(default)]
    pub known: u32,
    /// Items with a media element or a time control whose length could not
    /// be read.
    #[serde(default)]
    pub unknown: u32,
    /// Where the known lengths were read (`media`, `valuetext`,
    /// `valuemax`), with their counts.
    #[serde(default)]
    pub from: std::collections::BTreeMap<String, u32>,
}

/// The conversation's scrolling area as the page has drawn it: counts and
/// positions only.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq)]
pub struct PaneFacts {
    #[serde(default)]
    pub items: u32,
    #[serde(default)]
    pub nodes: u32,
    #[serde(default)]
    pub top: f64,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub view: f64,
}

/// Pages one turn may open. A page can ask the model to open another
/// (prompt injection through `web_fetch`); one open per request of the user
/// keeps that from becoming a loop of pages, and a new open always needs a
/// new request.
pub const OPENS_PER_TURN: u32 = 1;

/// Voice messages one request of the user may start (each still needs the
/// user's click to be sent).
pub const VOICE_MESSAGES_PER_TURN: u32 = 1;

/// Longest title kept from a page (the bar and the model's context).
pub const MAX_TITLE_CHARS: usize = 120;

/// What the model asked to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageRequest {
    /// An address, or a bare domain ("lemonde.fr").
    Url(String),
    /// Words to search: the host opens a search results page.
    Query(String),
}

/// What `open_page` did.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PageOpened {
    /// The address opened.
    pub url: String,
    /// The site, as the user sees it in the bar.
    pub site: String,
    /// `app`: in place of the assistant view; `browser`: in the user's
    /// browser (the stage is shown there, or the platform has no embedded
    /// view).
    pub shown_in: String,
    /// The page's state once it settled (in the app only): `sign_in`, a
    /// dialog over it, or ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<PageStateHint>,
    /// What the page shows once settled, compact (the site's data).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_look: Option<PageReport>,
}

impl PageOpened {
    pub fn new(url: String, site: String, shown_in: &str) -> Self {
        Self {
            url,
            site,
            shown_in: shown_in.into(),
            state: None,
            first_look: None,
        }
    }
}

/// The page shown now, for the model's context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPage {
    pub url: String,
    /// Already cleaned ([`clean_title`]); untrusted all the same.
    pub title: String,
}

/// What the page tools need from the host.
#[async_trait]
pub trait PageHost: Send + Sync {
    /// The tools are offered: the user allows the web. Read at every
    /// listing and call, so turning the web off removes them at once.
    fn enabled(&self) -> bool;
    /// Shows a page in place of the assistant view (or in the browser).
    /// Refuses what is not a public http(s) page, and a second open in the
    /// same turn.
    async fn open(&self, request: PageRequest) -> ApiResult<PageOpened>;
    /// Closes the page; the assistant view comes back. A message for the
    /// model ("No page was open." is not an error).
    async fn close(&self) -> ApiResult<String>;
    async fn control(&self, action: PageAction) -> ApiResult<PageReport>;
}

/// The opens of the current turn: at most [`OPENS_PER_TURN`] each, none
/// outside a turn (a call no request of the user started).
#[derive(Debug, Default)]
pub struct OpenBudget {
    turn: Option<String>,
    used: u32,
    scrolls: u32,
    messages: u32,
    dismissals: u32,
}

impl OpenBudget {
    /// A turn of the user starts: its opens start at zero.
    pub fn begin_turn(&mut self, turn_id: &str) {
        if self.turn.as_deref() != Some(turn_id) {
            self.turn = Some(turn_id.to_string());
            self.used = 0;
            self.scrolls = 0;
            self.messages = 0;
            self.dismissals = 0;
        }
    }

    /// Counts one notice dismissed by the model, if the turn has one left
    /// ([`crate::page_sense::DISMISSALS_PER_TURN`]).
    pub fn take_dismissal(&mut self) -> Result<(), BudgetRefused> {
        if self.turn.is_none() {
            return Err(BudgetRefused::NoTurn);
        }
        if self.dismissals >= crate::page_sense::DISMISSALS_PER_TURN {
            return Err(BudgetRefused::Dismissals);
        }
        self.dismissals += 1;
        Ok(())
    }

    /// Counts one voice message started (`send_voice_message`), if the
    /// turn has none yet: one per request of the user, none outside one.
    pub fn take_voice_message(&mut self) -> Result<(), BudgetRefused> {
        if self.turn.is_none() {
            return Err(BudgetRefused::NoTurn);
        }
        if self.messages >= VOICE_MESSAGES_PER_TURN {
            return Err(BudgetRefused::Messages);
        }
        self.messages += 1;
        Ok(())
    }

    /// Counts one scroll of the page, if the turn has one left.
    pub fn take_scroll(&mut self) -> Result<(), BudgetRefused> {
        if self.turn.is_none() {
            return Err(BudgetRefused::NoTurn);
        }
        if self.scrolls >= SCROLLS_PER_TURN {
            return Err(BudgetRefused::Scrolls);
        }
        self.scrolls += 1;
        Ok(())
    }

    /// The turn ended: nothing may open a page until the next one.
    pub fn end_turn(&mut self) {
        self.turn = None;
        self.used = 0;
    }

    pub fn active(&self) -> bool {
        self.turn.is_some()
    }

    /// Counts one open, if the turn has one left.
    pub fn take(&mut self) -> Result<(), BudgetRefused> {
        if self.turn.is_none() {
            return Err(BudgetRefused::NoTurn);
        }
        if self.used >= OPENS_PER_TURN {
            return Err(BudgetRefused::Spent);
        }
        self.used += 1;
        Ok(())
    }

    /// Gives back an open that did not happen (the address was refused).
    pub fn refund(&mut self) {
        self.used = self.used.saturating_sub(1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BudgetRefused {
    #[error("a page opens only for a request of the user")]
    NoTurn,
    #[error("one page per request: a page was already opened for this one")]
    Spent,
    #[error("enough scrolling for this request: tell the user what was found so far")]
    Scrolls,
    #[error("one voice message per request: one was already started for this one")]
    Messages,
    #[error("enough dialogs dismissed for this request: tell the user what the page shows")]
    Dismissals,
}

/// A page's title as the bar and the model may see it: no control or
/// direction-changing characters (a title could flip the text around it),
/// one line, at most [`MAX_TITLE_CHARS`] characters.
pub fn clean_title(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || is_format_char(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let one_line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= MAX_TITLE_CHARS {
        return one_line;
    }
    let mut out: String = one_line.chars().take(MAX_TITLE_CHARS - 1).collect();
    out.push('…');
    out
}

/// Invisible characters that change how text around them reads: bidi
/// marks, embeddings, overrides and isolates, zero-width characters.
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{061C}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_open_per_turn_and_none_outside_a_turn() {
        let mut b = OpenBudget::default();
        assert_eq!(b.take(), Err(BudgetRefused::NoTurn));
        b.begin_turn("t1");
        assert_eq!(b.take(), Ok(()));
        assert_eq!(b.take(), Err(BudgetRefused::Spent));
        // The same turn again (a tool call later in it): still spent.
        b.begin_turn("t1");
        assert_eq!(b.take(), Err(BudgetRefused::Spent));
        // A refused address gives its open back.
        b.refund();
        assert_eq!(b.take(), Ok(()));
        b.begin_turn("t2");
        assert_eq!(b.take(), Ok(()));
        b.end_turn();
        assert_eq!(b.take(), Err(BudgetRefused::NoTurn));
        // Scrolls: a few per request, counted afresh in the next.
        assert_eq!(b.take_scroll(), Err(BudgetRefused::NoTurn));
        b.begin_turn("t3");
        for _ in 0..SCROLLS_PER_TURN {
            assert_eq!(b.take_scroll(), Ok(()));
        }
        assert_eq!(b.take_scroll(), Err(BudgetRefused::Scrolls));
        b.begin_turn("t4");
        assert_eq!(b.take_scroll(), Ok(()));
        // Voice messages: one per request, none outside one.
        assert_eq!(b.take_voice_message(), Ok(()));
        assert_eq!(b.take_voice_message(), Err(BudgetRefused::Messages));
        b.begin_turn("t5");
        assert_eq!(b.take_voice_message(), Ok(()));
        b.end_turn();
        assert_eq!(b.take_voice_message(), Err(BudgetRefused::NoTurn));
    }

    #[test]
    fn the_cloning_lengths_come_from_code() {
        let n = clone_lengths_note(&[2.0, 17.0, 65.0], Some(3.0));
        assert!(
            n.contains("at least 3 s (the minimum to clone), best 5 to 20 s"),
            "{n}"
        );
        assert!(n.contains("Lengths found here: 2 s, 17 s, 65 s."), "{n}");
        let none = clone_lengths_note(&[], Some(3.0));
        assert!(none.contains("Lengths found here: none."), "{none}");
        assert!(none.contains("open it first"), "{none}");
        assert!(n.contains("1 of them shorter than 3 s"), "{n}");
        let a: PageAction = serde_json::from_str(
            r#"{"action":"inspect","kind":"audio","min_secs":3,"within":"r"}"#,
        )
        .unwrap();
        assert!(matches!(
            a,
            PageAction::Inspect { kind: Some(InspectKind::Audio), min_secs: Some(m), .. } if m == 3.0
        ));
        let s: PageAction =
            serde_json::from_str(r#"{"action":"scroll","direction":"up"}"#).unwrap();
        assert!(matches!(
            s,
            PageAction::Scroll {
                direction: ScrollDirection::Up,
                within: None
            }
        ));
    }

    #[test]
    fn a_report_carries_states_and_regions_and_drops_what_is_empty() {
        let raw = r#"{"address":"https://x.example/","title":"Chats","text":"","status":"inspected",
            "elements":[{"id":"a","label":"Voice message progress","role":"slider","selector":"div",
              "info":"value 0:00/0:31","offscreen":true},{"id":"b","label":"Contact 1","role":"gridcell"}],
            "regions":[{"id":"r","kind":"list","role":"grid","shown":8,"count":19,"total":158}],
            "hoverPoint":{"x":0.5,"y":0.5}}"#;
        let r: PageReport = serde_json::from_str(raw).unwrap();
        assert_eq!(r.regions[0].total, Some(158));
        let out = serde_json::to_value(&r).unwrap();
        assert_eq!(out["elements"][0]["info"], "value 0:00/0:31");
        assert_eq!(out["elements"][0]["offscreen"], true);
        assert!(out["elements"][1].get("info").is_none());
        assert!(out["elements"][1].get("offscreen").is_none());
        let a: PageAction =
            serde_json::from_str(r#"{"action":"inspect","within":"r","offset":60}"#).unwrap();
        assert!(matches!(a, PageAction::Inspect { within: Some(w), offset: 60, .. } if w == "r"));
        // The host's own step is not something a model can ask for.
        assert!(serde_json::from_str::<PageAction>(r#"{"action":"revealed"}"#).is_err());
    }

    #[test]
    fn the_download_and_options_controls_are_picked_by_their_names() {
        let el = |id: &str, label: &str, info: Option<&str>| PageElement {
            id: id.into(),
            label: label.into(),
            role: "button".into(),
            selector: String::new(),
            info: info.map(String::from),
            offscreen: false,
            duration_secs: None,
            duration_from: None,
            side: None,
            marks: vec![],
            time: None,
            controls: vec![],
        };
        let menu = [
            el("1", "Reply", None),
            el("2", "Download", None),
            el("3", "Delete", None),
        ];
        assert_eq!(pick_download(&menu).map(|e| e.id.as_str()), Some("2"));
        let fr = [el("1", "Répondre", None), el("2", "Télécharger", None)];
        assert_eq!(pick_download(&fr).map(|e| e.id.as_str()), Some("2"));
        assert!(pick_download(&[el("1", "Download", None), el("2", "Save as", None)]).is_none());
        let hovered = [el("a", "Forward", None), el("b", "⌄", Some("opens menu"))];
        assert_eq!(pick_options(&hovered).map(|e| e.id.as_str()), Some("b"));
        let named = [el("a", "Message options", None)];
        assert_eq!(pick_options(&named).map(|e| e.id.as_str()), Some("a"));
        let a: PageAction =
            serde_json::from_str(r#"{"action":"download_audio","targets":["x","y","z"]}"#).unwrap();
        assert!(matches!(a, PageAction::DownloadAudio { targets, .. } if targets.len() == 3));
    }

    #[test]
    fn candidates_follow_the_rule_in_code() {
        let note = |secs: Option<f64>, side: &str| PageElement {
            id: String::new(),
            label: "Voice message".into(),
            role: "row".into(),
            selector: String::new(),
            info: None,
            offscreen: false,
            duration_secs: secs,
            duration_from: None,
            side: Some(side.into()),
            marks: vec![],
            time: None,
            controls: vec![],
        };
        // The user's run: 100, 100, 31, 17, 40, 23 s, all from the contact,
        // plus one of the user's own and one of unknown length.
        let items = vec![
            note(Some(100.0), "left"),
            note(Some(100.0), "left"),
            note(Some(31.0), "left"),
            note(Some(17.0), "left"),
            note(Some(12.0), "right"),
            note(Some(40.0), "left"),
            note(None, "left"),
            note(Some(4.0), "left"),
            note(Some(23.0), "left"),
        ];
        // 5 to 20 s first (17), then longer, most recent first (23, 40).
        assert_eq!(pick_candidates(&items, 3), vec![3, 8, 5]);
        // Never the user's own while the contact has some; never unknown.
        assert!(!pick_candidates(&items, 9).contains(&4));
        assert!(!pick_candidates(&items, 9).contains(&6));
        // Short ones last.
        assert_eq!(pick_candidates(&items, 9).last(), Some(&7));
        assert!(pick_candidates(&[note(Some(2.0), "left")], 3).is_empty());
        // Only the user's own in view: none, so the search goes further up.
        let mine = [note(Some(100.0), "right"), note(Some(8.0), "right")];
        assert!(pick_candidates(&mine, 3).is_empty());
        // Sides unknown: those are offered, never a right one beside them.
        let mut unknown = note(Some(10.0), "left");
        unknown.side = None;
        assert_eq!(
            pick_candidates(&[unknown, note(Some(12.0), "right")], 3),
            vec![0]
        );
    }

    #[test]
    fn titles_are_one_clean_line() {
        assert_eq!(
            clean_title("  Le Monde\n- Actualités  "),
            "Le Monde - Actualités"
        );
        assert_eq!(
            clean_title("Bank\u{202E}lapyap\u{202C} login\u{200B}"),
            "Bank lapyap login"
        );
        assert_eq!(clean_title("a\u{0}b\tc"), "a b c");
        let long = "x".repeat(500);
        let t = clean_title(&long);
        assert_eq!(t.chars().count(), MAX_TITLE_CHARS);
        assert!(t.ends_with('…'));
    }
}
