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

//! The host's own sequence on a web page, for a workflow step (whose
//! discussion to clone a voice from): make the page usable (close a notice
//! over it, stop on a dialog that asks the user), list its discussions,
//! open one by its row or by a name as heard, all through the page's
//! fixed script (`page_controls.js`). One implementation for the app and
//! for the real-WebView probe (`page_discussion_probe`), over
//! [`PageDriver`], so that the real page and the probe run the same code
//! (a dialog left over a page makes every click `target_obscured`).

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::page::PageReport;
use crate::page_sense::{self, DialogKind, FindItem, PageStateKind};
use crate::studio::{ApiError, ApiResult};

/// Runs the page's script with `args` and gives its report.
#[async_trait]
pub trait PageDriver: Send + Sync {
    async fn run(&self, args: Value) -> ApiResult<PageReport>;
    async fn pause(&self, d: Duration);
    /// Types `text` into the field `target` (an id of the script's) as the
    /// page's own typing path does; whether the field took it (its
    /// content is never read back, only whether it grew). By default the
    /// script's editing command; the app tries the input method's path
    /// first.
    async fn type_into(&self, target: &str, text: &str) -> ApiResult<bool> {
        let f = self
            .run(json!({"action": "focus_field", "target": target}))
            .await?;
        if f.status != "focused" {
            return Ok(false);
        }
        self.run(json!({"action": "type_fallback", "text": text}))
            .await?;
        Ok(self.run(json!({"action": "typed_check"})).await?.status == "typed")
    }
}

/// Notices closed before giving up (another may follow one).
pub const MAX_DISMISSALS: usize = 3;
/// After a click on a row: time for the conversation to show.
pub const OPEN_SETTLE: Duration = Duration::from_millis(1500);
/// After a name typed into the page's search: how long its list may take
/// to show the results (polled every [`SEARCH_POLL`]).
pub const SEARCH_SETTLE: Duration = Duration::from_secs(3);
pub const SEARCH_POLL: Duration = Duration::from_millis(300);

/// What stops the host's sequence: a dialog the user must answer (its
/// words: the site's data, shown to the user only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub title: String,
    pub text: String,
}

impl Blocked {
    /// The dialog's words in one line, capped.
    pub fn asks(&self) -> String {
        let text = self.text.trim();
        // The text often starts with the title again.
        let text = text.strip_prefix(self.title.trim()).unwrap_or(text).trim();
        let t = [self.title.trim(), text]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        t.chars().take(160).collect()
    }
}

/// What opening a discussion did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    Opened,
    /// Several match well: their titles.
    Several(Vec<String>),
    NotFound,
    /// None matched, one listed discussion is near the name as heard
    /// (`page_sense::near`): its title, to ask about. Never opened.
    Near(String),
    /// A dialog over the page waits for the user.
    Blocked(Blocked),
    /// Found but the click did not happen (the page's status:
    /// `target_obscured`, `stale_target`…).
    Failed(String),
}

/// The page made usable: notices over it closed (at most
/// [`MAX_DISMISSALS`]); `Err(Blocked)` when a dialog asks the user
/// something (a choice, a consent banner): never answered here.
pub async fn prepare(d: &dyn PageDriver) -> ApiResult<Result<(), Blocked>> {
    for _ in 0..=MAX_DISMISSALS {
        let r = d.run(json!({"action": "assess"})).await?;
        let e = r
            .assess
            .ok_or_else(|| ApiError::failed(cs_lang::mt!(page::NOT_ASSESSED)))?;
        let hint = page_sense::assess(&e);
        if let Some(d) = e.dialog.as_ref().filter(|d| d.leaves_compose_free()) {
            log::info!(
                "page: a layer beside the composer is not in the way ({}, {}% of the view)",
                d.facts.points,
                d.facts.area
            );
        }
        if hint.state != PageStateKind::BlockedByDialog {
            return Ok(Ok(()));
        }
        let Some(dialog) = hint.dialog else {
            return Ok(Ok(()));
        };
        let blocked = Blocked {
            title: dialog.title.clone(),
            text: dialog.text.clone(),
        };
        if dialog.kind != DialogKind::Notice || dialog.consent {
            let d = e.dialog.clone().unwrap_or_default();
            let f = &d.facts;
            log::info!(
                "page: host step stopped: a dialog asks the user (how {}, {} of 5 points, {}% of the view, {} fields, {} buttons, role {:?}, tag {:?}, modal {}, covers composer {:?}, words: {})",
                d.how,
                f.points,
                f.area,
                d.fields,
                d.buttons.len(),
                f.role,
                f.tag,
                f.modal,
                d.covers_compose,
                dialog.matched
            );
            return Ok(Err(blocked));
        }
        let Some(b) = dialog.buttons.iter().find(|b| b.dismiss) else {
            return Ok(Err(blocked));
        };
        let c = d.run(json!({"action": "click", "target": b.id})).await?;
        if c.status != "click_dispatched" {
            log::info!("page: a notice could not be closed ({})", c.status);
            return Ok(Err(blocked));
        }
        log::info!("page: a notice over the page closed in code");
        d.pause(Duration::from_millis(600)).await;
    }
    let r = d.run(json!({"action": "assess"})).await?;
    let still = r
        .assess
        .map(|e| page_sense::assess(&e))
        .and_then(|h| h.dialog)
        .map(|dl| Blocked {
            title: dl.title,
            text: dl.text,
        });
    Ok(match still {
        Some(b) => Err(b),
        None => Ok(()),
    })
}

/// The page's rows of lists (its discussions): every item `find` gives.
async fn items(d: &dyn PageDriver) -> ApiResult<(Vec<FindItem>, Option<String>)> {
    let r = d.run(json!({"action": "find", "within": null})).await?;
    Ok((r.items, r.open_title))
}

fn same(a: &str, b: &str) -> bool {
    page_sense_norm(a) == page_sense_norm(b)
}

fn page_sense_norm(s: &str) -> String {
    cs_lang::fold(&crate::page::clean_title(s))
}

/// The lists whose rows may be discussions: an ordered list holds steps
/// (a login page's "1. Open WhatsApp…"), a table or a log holds data.
const CHAT_LISTS: [&str; 7] = ["grid", "list", "listbox", "tree", "treegrid", "feed", "ul"];
/// Fewer chat-like rows than this in a plain list: no suggestion at all
/// (the user types or says the name). A plain list may be anything; a
/// grid, a listbox or a tree is a list of items to pick, so one row there
/// is offered (an account with one or two discussions).
pub const MIN_ROWS: usize = 3;
/// The lists whose rows are items to pick ([`MIN_ROWS`] does not apply).
const PICK_LISTS: [&str; 4] = ["grid", "listbox", "tree", "treegrid"];

/// A row's title that names a discussion: at least two letters, not a
/// number, an ordinal or punctuation alone.
pub fn names_something(title: &str) -> bool {
    title.chars().filter(|c| c.is_alphabetic()).count() >= 2
}

/// The titles of the discussions in view, first `max`, distinct, offered
/// to the user (the site's data): rows of a list or grid (never an ordered
/// list's steps, headings or text), each named by letters, at least
/// [`MIN_ROWS`] of them; otherwise none.
pub async fn rows(d: &dyn PageDriver, max: usize) -> ApiResult<Vec<String>> {
    rows_for_host(d, None, max).await
}

/// Like [`rows`], excluding any official/system rows declared in `host`'s
/// messaging-site descriptor (`ignore_rows`).
pub async fn rows_for_host(
    d: &dyn PageDriver,
    host: Option<&str>,
    max: usize,
) -> ApiResult<Vec<String>> {
    let (items, _) = items(d).await?;
    Ok(chat_rows_for_host(&items, host, max))
}

/// The title of the discussion open on the page (its header, as the page
/// shows it, cleaned), if one is open.
pub async fn open_title(d: &dyn PageDriver) -> ApiResult<Option<String>> {
    let (_, open) = items(d).await?;
    Ok(open
        .map(|t| crate::page::clean_title(&t))
        .filter(|t| names_something(t)))
}

/// [`rows`] from the items `find` gave.
pub fn chat_rows(items: &[FindItem], max: usize) -> Vec<String> {
    chat_rows_for_host(items, None, max)
}

/// [`rows_for_host`] from the items `find` gave.
pub fn chat_rows_for_host(items: &[FindItem], host: Option<&str>, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut picked_from_pick_list = false;
    for i in items.iter().filter(|i| {
        i.row && !i.offscreen && CHAT_LISTS.contains(&i.list.as_str()) && names_something(&i.title)
    }) {
        let t = crate::page::clean_title(&i.title);
        if t.is_empty() {
            continue;
        }
        if host.is_some_and(|h| crate::messaging_sites::ignores_row_for_host(h, &t)) {
            continue;
        }
        if !out.iter().any(|o| same(o, &t)) {
            picked_from_pick_list |= PICK_LISTS.contains(&i.list.as_str());
            out.push(t);
        }
        if out.len() >= max {
            break;
        }
    }
    if out.len() < MIN_ROWS && !picked_from_pick_list {
        out.clear();
    }
    out
}

async fn click(d: &dyn PageDriver, id: &str) -> ApiResult<Opened> {
    let c = d.run(json!({"action": "click", "target": id})).await?;
    if c.status != "click_dispatched" {
        log::info!("page: the discussion's click: {}", c.status);
        return Ok(Opened::Failed(c.status));
    }
    d.pause(OPEN_SETTLE).await;
    Ok(Opened::Opened)
}

/// The discussion open now (its header) is the one named: nothing to
/// open, and nothing on the page is assessed or touched. Checked before any
/// dialog, so a layer the user does not see as blocking never stops a
/// discussion that is already there.
async fn already_open(d: &dyn PageDriver, name: &str) -> ApiResult<bool> {
    let (items, open) = items(d).await?;
    let Some(open) = open.filter(|o| names_something(o)) else {
        return Ok(false);
    };
    // Every word said is one of the header's ("Alice" for "Alice Taylor"):
    // the open one wins, whatever else on the page is named alike.
    if same(&open, name) || page_sense::fits(name, &crate::page::clean_title(&open)) {
        log::info!("page: the discussion asked is the one open");
        return Ok(true);
    }
    // As heard ("Alis" for "Alice"): the page's own ranking, restricted to
    // the header's title.
    let ranked = page_sense::rank(name, &items);
    let hit = page_sense::single_match(&ranked).is_some_and(|one| same(&one.label, &open));
    if hit {
        log::info!("page: the discussion asked is the one open (as heard)");
    }
    Ok(hit)
}

/// Opens the row titled `title` (one the user pressed among [`rows`]): that
/// row itself, found again by its own title, not a search that could
/// match others.
pub async fn open_row(d: &dyn PageDriver, title: &str) -> ApiResult<Opened> {
    if already_open(d, title).await? {
        return Ok(Opened::Opened);
    }
    if let Err(b) = prepare(d).await? {
        return Ok(Opened::Blocked(b));
    }
    let (items, open) = items(d).await?;
    let rows: Vec<&FindItem> = items
        .iter()
        .filter(|i| i.row && same(&i.title, title))
        .collect();
    match rows.as_slice() {
        [] => Ok(Opened::NotFound),
        [one, ..] if one.selected || open.as_deref().is_some_and(|o| same(o, title)) => {
            Ok(Opened::Opened)
        }
        // The same title twice: the first in the list, as the user saw it.
        [one, ..] => click(d, &one.id).await,
    }
}

/// Opens the discussion named `name` as the user typed or said it, ranked
/// loosely by the page's rule (`page_sense::rank`).
pub async fn open_named(d: &dyn PageDriver, name: &str) -> ApiResult<Opened> {
    // As heard: never the punctuation speech to text put around it.
    let name = cs_lang::trim_heard(name);
    if name.is_empty() {
        return Ok(Opened::NotFound);
    }
    if already_open(d, name).await? {
        return Ok(Opened::Opened);
    }
    if let Err(b) = prepare(d).await? {
        return Ok(Opened::Blocked(b));
    }
    let (items, open) = items(d).await?;
    match pick(d, name, &items, open.as_deref()).await? {
        Opened::NotFound => {}
        other => return Ok(other),
    }
    // Not among the rows rendered (a long list shows a few): the page's
    // own search, as a user would type the name there.
    let found = search(d, name).await?;
    if found != Opened::NotFound {
        return Ok(found);
    }
    // Nothing matched: a listed discussion near the name as heard (a short
    // name heard as a common word), asked about rather than opened.
    Ok(near_row(name, &items))
}

/// The rows' titles near `name` ([`page_sense::near`]): one is asked
/// about, several are offered, none is not found.
fn near_row(name: &str, items: &[FindItem]) -> Opened {
    let titles: Vec<String> = items
        .iter()
        .filter(|i| i.row)
        .map(|i| {
            crate::page::clean_title(if i.title.is_empty() {
                &i.label
            } else {
                &i.title
            })
        })
        .filter(|t| !t.is_empty())
        .collect();
    match page_sense::near(name, &titles) {
        page_sense::Near::One(t) => {
            log::info!("page: no discussion matched the name; one listed is near it");
            Opened::Near(t)
        }
        page_sense::Near::Several(l) => {
            log::info!(
                "page: no discussion matched the name; {} listed are near it",
                l.len()
            );
            Opened::Several(l)
        }
        page_sense::Near::None => Opened::NotFound,
    }
}

/// One good match among `items` clicked (or already open), several
/// offered, else not found.
async fn pick(
    d: &dyn PageDriver,
    name: &str,
    items: &[FindItem],
    open: Option<&str>,
) -> ApiResult<Opened> {
    let ranked = page_sense::rank(name, items);
    if let Some(one) = page_sense::single_match(&ranked) {
        if one.selected || open.is_some_and(|o| same(o, &one.label)) {
            return Ok(Opened::Opened);
        }
        let id = one.id.clone();
        return click(d, &id).await;
    }
    let strong: Vec<String> = ranked
        .iter()
        .filter(|c| c.band != page_sense::MatchBand::Weak)
        .map(|c| crate::page::clean_title(&c.label))
        .take(5)
        .collect();
    Ok(if strong.len() >= 2 {
        Opened::Several(strong)
    } else {
        Opened::NotFound
    })
}

/// What to type into the search, in order: the name as heard, then its
/// longest distinctive word (three letters at least) when it has several.
pub fn search_queries(name: &str) -> Vec<String> {
    let name = cs_lang::trim_heard(name).trim().to_string();
    if name.is_empty() {
        return Vec::new();
    }
    let mut out = vec![name.clone()];
    let mut words: Vec<&str> = name
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 3)
        .collect();
    // The longest first; the earliest among equals.
    words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    if name.split_whitespace().count() > 1
        && let Some(w) = words.first()
    {
        out.push((*w).to_string());
    }
    out.dedup();
    out
}

/// The name typed into the page's search field for its list, the results
/// ranked by the same rule; one good match opened, several offered, none
/// not found. The field is emptied again whatever happens.
async fn search(d: &dyn PageDriver, name: &str) -> ApiResult<Opened> {
    let found = d.run(json!({"action": "search_field"})).await?;
    let Some(field) = found.field.filter(|_| found.status == "search_field") else {
        log::info!(
            "page: the discussion is not among the rows shown and the page has no search field"
        );
        return Ok(Opened::NotFound);
    };
    let mut out = Opened::NotFound;
    for (n, q) in search_queries(name).iter().enumerate() {
        if n > 0 {
            clear(d, &field).await?;
        }
        let (before, _) = items(d).await?;
        if !d.type_into(&field, q).await? {
            log::info!("page: the search field did not take the name");
            break;
        }
        let items = settled(d, &before).await?;
        let rows = items.iter().filter(|i| i.row).count();
        let r = pick(d, name, &items, None).await?;
        log::info!(
            "page: searched the page's list (query {}): {rows} rows, {}",
            n + 1,
            match &r {
                Opened::Opened => "opened".to_string(),
                Opened::Several(l) => format!("{} matches", l.len()),
                Opened::NotFound => "no match".into(),
                Opened::Near(_) => "one near".into(),
                Opened::Blocked(_) => "a dialog".into(),
                Opened::Failed(s) => s.clone(),
            }
        );
        out = r;
        if out != Opened::NotFound {
            break;
        }
    }
    clear(d, &field).await?;
    Ok(out)
}

/// The search field emptied again (logged when it would not be).
async fn clear(d: &dyn PageDriver, field: &str) -> ApiResult<()> {
    let c = d
        .run(json!({"action": "clear_field", "target": field}))
        .await?;
    if c.status != "cleared" {
        log::info!("page: the search field could not be emptied ({})", c.status);
    }
    Ok(())
}

/// The list's rows once a search changed them and they stop changing
/// (two readings alike), at most [`SEARCH_SETTLE`] (a page that filters
/// late, or not at all, is read as it is then).
async fn settled(d: &dyn PageDriver, before: &[FindItem]) -> ApiResult<Vec<FindItem>> {
    let titles = |v: &[FindItem]| {
        v.iter()
            .filter(|i| i.row)
            .map(|i| i.title.clone())
            .collect::<Vec<_>>()
    };
    let before = titles(before);
    let mut last: Option<Vec<FindItem>> = None;
    let mut waited = Duration::ZERO;
    while waited < SEARCH_SETTLE {
        d.pause(SEARCH_POLL).await;
        waited += SEARCH_POLL;
        let (now, _) = items(d).await?;
        let t = titles(&now);
        let stable = last.as_ref().is_some_and(|l| titles(l) == t);
        let changed = t != before;
        last = Some(now);
        if changed && stable {
            break;
        }
    }
    Ok(last.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A page whose script answers from a list of canned reports, recording
    /// what was asked.
    struct Canned {
        replies: Mutex<Vec<Value>>,
        asked: Mutex<Vec<Value>>,
    }

    #[async_trait]
    impl PageDriver for Canned {
        async fn run(&self, args: Value) -> ApiResult<PageReport> {
            self.asked.lock().unwrap().push(args);
            let v = self.replies.lock().unwrap().remove(0);
            Ok(serde_json::from_value(v).unwrap())
        }
        async fn pause(&self, _: Duration) {}
    }

    fn report(extra: Value) -> Value {
        let mut v = json!({"address": "https://chat.example/", "title": "Chats", "text": "",
            "elements": [], "status": "ok", "media": null, "next_offset": null});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    }

    fn ready() -> Value {
        report(json!({"assess": {}}))
    }

    fn row(id: &str, title: &str) -> Value {
        json!({"id": id, "title": title, "label": format!("{title} 12:00"), "role": "row",
            "offscreen": false, "row": true, "selected": false, "list": "grid"})
    }

    fn items(v: Vec<Value>) -> Vec<FindItem> {
        v.into_iter()
            .map(|x| serde_json::from_value(x).unwrap())
            .collect()
    }

    /// The run of 2026-11-27: "1", "2", "3" (a login page's numbered
    /// steps) offered as discussions. Only rows of a list named by
    /// letters: at least three in a plain list, one in a grid.
    #[test]
    fn only_chat_like_rows_are_offered() {
        let steps = items(
            ["1", "2", "3"]
                .iter()
                .map(|t| json!({"id": t, "title": t, "label": t, "role": "li", "row": true, "list": "ol"}))
                .collect(),
        );
        assert!(chat_rows(&steps, 6).is_empty());
        let numbered = items(
            ["1", "2", "3"]
                .iter()
                .map(|t| json!({"id": t, "title": t, "label": t, "role": "row", "row": true, "list": "grid"}))
                .collect(),
        );
        assert!(chat_rows(&numbered, 6).is_empty());
        // A grid is a list of items to pick: one or two discussions are
        // offered (an account with few of them).
        let two = items(vec![row("a", "Alice"), row("b", "Paul")]);
        assert_eq!(chat_rows(&two, 6), ["Alice", "Paul"]);
        let one = items(vec![row("a", "Alice")]);
        assert_eq!(chat_rows(&one, 6), ["Alice"]);
        // A plain list may be anything: two rows are too little evidence.
        let plain = items(
            ["Alice", "Paul"]
                .iter()
                .map(|t| json!({"id": t, "title": t, "label": t, "role": "listitem", "row": true, "list": "list"}))
                .collect(),
        );
        assert!(chat_rows(&plain, 6).is_empty(), "too little evidence");
        let chats = items(vec![
            row("a", "Alice"),
            row("b", "Paul"),
            row("b2", "Paul"),
            row("c", "Claire"),
            json!({"id": "h", "title": "Chats", "label": "Chats", "role": "heading", "row": false, "list": ""}),
        ]);
        assert_eq!(chat_rows(&chats, 6), ["Alice", "Paul", "Claire"]);
        let with_official = items(vec![
            row("a", "Alice"),
            row("w1", "WhatsApp"),
            row("w2", "WhatsApp Business"),
            row("b", "Bob"),
        ]);
        assert_eq!(
            chat_rows_for_host(&with_official, Some("web.whatsapp.com"), 6),
            ["Alice", "Bob"]
        );
    }

    #[tokio::test]
    async fn a_pressed_row_is_clicked_by_its_own_id() {
        let d = Canned {
            replies: Mutex::new(vec![
                report(json!({"items": []})),
                ready(),
                report(json!({"items": [row("e1", "Alice"), row("e2", "Alice Dupont")]})),
                report(json!({"status": "click_dispatched"})),
            ]),
            asked: Mutex::new(Vec::new()),
        };
        assert_eq!(open_row(&d, "Alice").await.unwrap(), Opened::Opened);
        assert_eq!(d.asked.lock().unwrap()[3]["target"], "e1");
    }

    #[tokio::test]
    async fn an_obscured_click_is_said() {
        let d = Canned {
            replies: Mutex::new(vec![
                report(json!({"items": []})),
                ready(),
                report(json!({"items": [row("e1", "Alice")]})),
                report(json!({"status": "target_obscured"})),
            ]),
            asked: Mutex::new(Vec::new()),
        };
        assert_eq!(
            open_row(&d, "Alice").await.unwrap(),
            Opened::Failed("target_obscured".into())
        );
    }

    /// The discussion asked is the one open (its header names it, as
    /// heard): opened at once, the page never assessed, so a layer over the
    /// page cannot stop it.
    #[tokio::test]
    async fn the_discussion_already_open_is_not_opened_again() {
        for said in ["Alice Taylor", "Alice Tayler."] {
            let d = Canned {
                replies: Mutex::new(vec![report(json!({
                    "items": [row("e1", "Alice Taylor"), row("e2", "Bob")],
                    "open_title": "Alice Taylor"
                }))]),
                asked: Mutex::new(Vec::new()),
            };
            assert_eq!(
                open_named(&d, said).await.unwrap(),
                Opened::Opened,
                "{said}"
            );
            let asked = d.asked.lock().unwrap();
            assert_eq!(asked.len(), 1, "{asked:?}");
            assert_eq!(asked[0]["action"], "find");
        }
    }

    /// "Alice" fits the open "Alice Taylor" and a group named with it too:
    /// the one open is taken, nothing searched nor asked.
    #[tokio::test]
    async fn the_open_discussion_wins_over_others_named_alike() {
        for said in ["Alice", "Alyce", "alice."] {
            let d = Canned {
                replies: Mutex::new(vec![report(json!({
                    "items": [row("e1", "Alice Taylor"), row("e2", "Alice and Bob"), row("e3", "Bob")],
                    "open_title": "Alice Taylor"
                }))]),
                asked: Mutex::new(Vec::new()),
            };
            assert_eq!(
                open_named(&d, said).await.unwrap(),
                Opened::Opened,
                "{said}"
            );
            assert_eq!(d.asked.lock().unwrap().len(), 1);
        }
        // Not open: both named alike are offered.
        let d = Canned {
            replies: Mutex::new(vec![
                report(json!({"items": [row("e1", "Alice Taylor"), row("e2", "Alice and Bob")]})),
                ready(),
                report(json!({"items": [row("e1", "Alice Taylor"), row("e2", "Alice and Bob")]})),
            ]),
            asked: Mutex::new(Vec::new()),
        };
        assert_eq!(
            open_named(&d, "Alice").await.unwrap(),
            Opened::Several(vec!["Alice Taylor".into(), "Alice and Bob".into()])
        );
    }

    /// A long list of which a few rows are rendered, and a search field
    /// that filters it a few readings after a name is typed (a page's
    /// debounce): what the host's sequence meets on a real messaging site.
    struct LongList {
        all: Vec<String>,
        shown: usize,
        query: Mutex<String>,
        /// Readings of the list before a typed query takes effect.
        lag: Mutex<u32>,
        clicked: Mutex<Vec<String>>,
        has_search: bool,
    }

    impl LongList {
        fn new(all: Vec<String>, shown: usize) -> Self {
            Self {
                all,
                shown,
                query: Mutex::new(String::new()),
                lag: Mutex::new(0),
                clicked: Mutex::new(Vec::new()),
                has_search: true,
            }
        }
        fn rows(&self) -> Vec<Value> {
            let q = cs_lang::fold(&self.query.lock().unwrap());
            let lagging = {
                let mut l = self.lag.lock().unwrap();
                let was = *l > 0;
                *l = l.saturating_sub(1);
                was
            };
            let list: Vec<&String> = if q.is_empty() || lagging {
                self.all.iter().take(self.shown).collect()
            } else {
                self.all
                    .iter()
                    .filter(|t| cs_lang::fold(t).contains(&q))
                    .take(self.shown)
                    .collect()
            };
            list.iter()
                .enumerate()
                .map(|(i, t)| row(&format!("r-{i}-{t}"), t))
                .collect()
        }
    }

    #[async_trait]
    impl PageDriver for LongList {
        async fn run(&self, args: Value) -> ApiResult<PageReport> {
            let v = match args["action"].as_str().unwrap() {
                "find" => report(json!({"items": self.rows()})),
                "assess" => ready(),
                "search_field" if self.has_search => {
                    report(json!({"status": "search_field", "field": "s1"}))
                }
                "search_field" => report(json!({"status": "no_search"})),
                "focus_field" => report(json!({"status": "focused"})),
                "type_fallback" => {
                    self.query
                        .lock()
                        .unwrap()
                        .push_str(args["text"].as_str().unwrap());
                    *self.lag.lock().unwrap() = 2;
                    report(json!({"status": "typed"}))
                }
                "typed_check" => report(json!({"status": "typed"})),
                "clear_field" => {
                    self.query.lock().unwrap().clear();
                    report(json!({"status": "cleared"}))
                }
                "click" => {
                    let id = args["target"].as_str().unwrap().to_string();
                    self.clicked.lock().unwrap().push(id);
                    report(json!({"status": "click_dispatched"}))
                }
                a => panic!("unexpected action {a}"),
            };
            Ok(serde_json::from_value(v).unwrap())
        }
        async fn pause(&self, _: Duration) {}
    }

    fn many(extra: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = (0..150).map(|i| format!("Contact {i}")).collect();
        v.extend(extra.iter().map(|s| s.to_string()));
        v
    }

    /// A discussion whose name has three words, not among the 5 rows of
    /// 158 rendered: opened through the page's search, the field emptied
    /// again after.
    #[tokio::test]
    async fn a_discussion_not_rendered_is_opened_through_the_search() {
        let d = LongList::new(many(&["Alice Taylor Miller", "Bob Miller"]), 5);
        assert_eq!(
            open_named(&d, "Alice Taylor Miller.").await.unwrap(),
            Opened::Opened
        );
        let clicked = d.clicked.lock().unwrap().clone();
        assert_eq!(clicked.len(), 1);
        assert!(clicked[0].ends_with("Alice Taylor Miller"), "{clicked:?}");
        assert!(d.query.lock().unwrap().is_empty(), "the field is emptied");
    }

    /// The full name finds nothing (the page searches word by word, or
    /// the name was heard differently): its longest word is tried next.
    #[tokio::test]
    async fn the_longest_word_is_tried_when_the_full_name_finds_nothing() {
        // The page's search takes the text as written: "bob taylor" is not
        // in "Taylor, Bob", "taylor" is.
        let d = LongList::new(many(&["Taylor, Bob"]), 5);
        assert_eq!(open_named(&d, "Bob Taylor").await.unwrap(), Opened::Opened);
        assert_eq!(d.clicked.lock().unwrap().len(), 1);
        assert!(d.query.lock().unwrap().is_empty());
        assert_eq!(
            search_queries("Alice Taylor Miller"),
            ["Alice Taylor Miller", "Taylor"]
        );
        assert_eq!(search_queries("Bob"), ["Bob"]);
    }

    /// Nothing found by the search either, or several: said, and the field
    /// emptied; no search field at all: not found, nothing typed.
    #[tokio::test]
    async fn a_search_without_one_match_leaves_the_field_empty() {
        let d = LongList::new(many(&[]), 5);
        assert_eq!(
            open_named(&d, "Carol Smith").await.unwrap(),
            Opened::NotFound
        );
        assert!(d.query.lock().unwrap().is_empty());
        assert!(d.clicked.lock().unwrap().is_empty());
        let d = LongList::new(many(&["Alice Taylor", "Alice Taylor (work)"]), 5);
        assert!(matches!(
            open_named(&d, "Alice Taylor").await.unwrap(),
            Opened::Several(_)
        ));
        assert!(d.query.lock().unwrap().is_empty());
        let mut d = LongList::new(many(&["Alice Taylor"]), 5);
        d.has_search = false;
        assert_eq!(
            open_named(&d, "Alice Taylor").await.unwrap(),
            Opened::NotFound
        );
    }
}
