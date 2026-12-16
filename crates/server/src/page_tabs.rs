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

//! The page view's tabs: several pages kept at once, one shown, each its
//! own webview (`src-tauri/src/page.rs`). A long-running task that works on
//! a page (a discussion watch, automatic replies, an outreach batch) holds
//! its tab for its life: it acts on that tab whether it is shown or not, and
//! a page opened meanwhile goes to another tab, so the task goes on while
//! the user does something else.
//!
//! The decisions live here, without a webview, so they are tested:
//!
//! - **One tab per site.** A page of a site that already has a tab goes to
//!   that tab. WhatsApp Web allows one active session per browser profile,
//!   and a second tab of the same site in the same store would take the
//!   session from the first ("use here"); the rule holds for every site so
//!   that no descriptor is needed.
//! - **A task's tab is not navigated by anyone else.** A page of that site
//!   asked by the user, the assistant or a workflow shows that tab as it
//!   is ([`OpenAt::Held`]); a page of another site goes to the tab shown if
//!   no task holds it, else to a new tab.
//! - **At most [`MAX_TABS`]**, each a full browser view in memory.

use serde::Serialize;

/// The most tabs open at once (each one a webview with its own renderer
/// process and memory).
pub const MAX_TABS: usize = 6;

/// What a task holding a tab is busy with: the tab's badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabTask {
    /// A discussion watch drafting replies.
    Watching,
    /// A discussion watch sending bounded automatic replies.
    AutoReplying,
    /// An outreach batch sending to a contacts file.
    Outreach,
}

/// The task holding a tab: its key (one per task run) and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owner {
    pub key: u64,
    pub task: TabTask,
}

/// What the set needs to know of a tab's page.
pub trait TabPage {
    /// The site shown (the host, as the bar shows it); `None` before the
    /// first address.
    fn site(&self) -> Option<String>;
}

/// One tab.
#[derive(Debug, Clone)]
pub struct Tab<T> {
    pub id: u64,
    pub owner: Option<Owner>,
    pub page: T,
}

/// Who opens a page or acts on one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    /// The user, the assistant or a workflow: the tab shown.
    Front,
    /// The task of this key: its own tab, shown or not.
    Task(u64),
}

/// Where a page opened now goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenAt {
    /// This tab goes to the page; `claim`: the task opening it takes it.
    Into { id: u64, claim: bool },
    /// Another task holds this site's tab: shown as it is, not navigated.
    Held { id: u64 },
    /// A new tab.
    New,
    /// No room: [`MAX_TABS`] are open and none can take the page.
    Full,
}

/// The tabs, in the strip's order, and the one shown.
#[derive(Debug, Clone)]
pub struct TabSet<T> {
    tabs: Vec<Tab<T>>,
    front: Option<u64>,
    next: u64,
}

impl<T> Default for TabSet<T> {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            front: None,
            next: 1,
        }
    }
}

impl<T: TabPage> TabSet<T> {
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn tabs(&self) -> &[Tab<T>] {
        &self.tabs
    }

    /// The tab shown.
    pub fn front(&self) -> Option<u64> {
        self.front
    }

    pub fn get(&self, id: u64) -> Option<&Tab<T>> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Tab<T>> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// The tab the task of `key` holds.
    pub fn owned_by(&self, key: u64) -> Option<u64> {
        self.tabs
            .iter()
            .find(|t| t.owner.is_some_and(|o| o.key == key))
            .map(|t| t.id)
    }

    /// The tab `actor` acts on: the task's own (never the one shown in its
    /// place: a task whose tab closed acts on nothing), else the one shown.
    pub fn target(&self, actor: Actor) -> Option<u64> {
        match actor {
            Actor::Front => self.front,
            Actor::Task(key) => self.owned_by(key),
        }
    }

    /// The tab of `site`.
    pub fn by_site(&self, site: &str) -> Option<u64> {
        self.tabs
            .iter()
            .find(|t| t.page.site().as_deref() == Some(site))
            .map(|t| t.id)
    }

    fn free(&self, id: u64) -> bool {
        self.get(id).is_some_and(|t| t.owner.is_none())
    }

    /// Where a page of `site` opened by `actor` goes (see the module's
    /// rules).
    pub fn open_at(&self, site: &str, actor: Actor) -> OpenAt {
        let same = self.by_site(site);
        match actor {
            Actor::Front => {
                if let Some(id) = same {
                    return if self.free(id) {
                        OpenAt::Into { id, claim: false }
                    } else {
                        OpenAt::Held { id }
                    };
                }
                if let Some(id) = self.front.filter(|&f| self.free(f)) {
                    return OpenAt::Into { id, claim: false };
                }
                if self.tabs.len() < MAX_TABS {
                    return OpenAt::New;
                }
                // Full, the tab shown held: the first tab no task holds.
                match self.tabs.iter().find(|t| t.owner.is_none()) {
                    Some(t) => OpenAt::Into {
                        id: t.id,
                        claim: false,
                    },
                    None => OpenAt::Full,
                }
            }
            Actor::Task(key) => {
                let own = self.owned_by(key);
                if let Some(id) = same {
                    return if Some(id) == own {
                        OpenAt::Into { id, claim: false }
                    } else if self.free(id) {
                        OpenAt::Into { id, claim: true }
                    } else {
                        OpenAt::Held { id }
                    };
                }
                if let Some(id) = own {
                    return OpenAt::Into { id, claim: false };
                }
                if self.tabs.len() < MAX_TABS {
                    OpenAt::New
                } else {
                    OpenAt::Full
                }
            }
        }
    }

    /// Adds a tab (held by `owner` if given), shown when `show` or when
    /// none is shown. `None` when [`MAX_TABS`] are open.
    pub fn insert(&mut self, page: T, owner: Option<Owner>, show: bool) -> Option<u64> {
        if self.tabs.len() >= MAX_TABS {
            return None;
        }
        let id = self.next;
        self.next += 1;
        self.tabs.push(Tab { id, owner, page });
        if show || self.front.is_none() {
            self.front = Some(id);
        }
        Some(id)
    }

    /// Shows tab `id`; `false` when there is none.
    pub fn show(&mut self, id: u64) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        self.front = Some(id);
        true
    }

    /// Removes tab `id`. When it was shown, the tab before it is shown
    /// (else the one after it, else none).
    pub fn remove(&mut self, id: u64) -> Option<Tab<T>> {
        let at = self.tabs.iter().position(|t| t.id == id)?;
        let tab = self.tabs.remove(at);
        if self.front == Some(id) {
            self.front = if at > 0 {
                self.tabs.get(at - 1).map(|t| t.id)
            } else {
                self.tabs.first().map(|t| t.id)
            };
        }
        Some(tab)
    }

    /// Every tab, removed (the page view closes).
    pub fn drain(&mut self) -> Vec<Tab<T>> {
        self.front = None;
        std::mem::take(&mut self.tabs)
    }

    /// The task `owner` takes tab `id` (a task holds one tab: any other it
    /// held is let go). `Err` with the holder when another task holds it.
    pub fn claim(&mut self, id: u64, owner: Owner) -> Result<(), Owner> {
        match self.get(id) {
            None => return Ok(()),
            Some(t) => {
                if let Some(o) = t.owner.filter(|o| o.key != owner.key) {
                    return Err(o);
                }
            }
        }
        for t in &mut self.tabs {
            if t.id == id {
                t.owner = Some(owner);
            } else if t.owner.is_some_and(|o| o.key == owner.key) {
                t.owner = None;
            }
        }
        Ok(())
    }

    /// The task of `key` ended: its tab returns to the user. The tab it
    /// held, if any.
    pub fn release(&mut self, key: u64) -> Option<u64> {
        let t = self
            .tabs
            .iter_mut()
            .find(|t| t.owner.is_some_and(|o| o.key == key))?;
        t.owner = None;
        Some(t.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone)]
    struct P(&'static str);
    impl TabPage for P {
        fn site(&self) -> Option<String> {
            Some(self.0.to_string())
        }
    }

    const WA: &str = "web.whatsapp.com";
    const NEWS: &str = "news.example.org";
    const WATCH: Owner = Owner {
        key: 7,
        task: TabTask::Watching,
    };

    #[test]
    fn a_page_replaces_the_tab_shown_while_no_task_holds_it() {
        let mut s = TabSet::default();
        assert_eq!(s.open_at(NEWS, Actor::Front), OpenAt::New);
        let a = s.insert(P(NEWS), None, true).unwrap();
        assert_eq!(
            s.open_at("other.example.org", Actor::Front),
            OpenAt::Into {
                id: a,
                claim: false
            }
        );
    }

    #[test]
    fn a_task_tab_is_never_navigated_by_another_page() {
        let mut s = TabSet::default();
        let wa = s.insert(P(WA), None, true).unwrap();
        s.claim(wa, WATCH).unwrap();
        // Another site: a new tab, the watched one untouched.
        assert_eq!(s.open_at(NEWS, Actor::Front), OpenAt::New);
        let news = s.insert(P(NEWS), None, true).unwrap();
        assert_eq!(s.front(), Some(news));
        // The watched site again: its tab shown, not navigated, never a
        // second tab of the same site (one session per profile).
        assert_eq!(s.open_at(WA, Actor::Front), OpenAt::Held { id: wa });
        // The task acts on its own tab, shown or not.
        assert_eq!(s.target(Actor::Task(WATCH.key)), Some(wa));
        assert_eq!(s.target(Actor::Front), Some(news));
        assert_eq!(
            s.open_at(WA, Actor::Task(WATCH.key)),
            OpenAt::Into {
                id: wa,
                claim: false
            }
        );
    }

    #[test]
    fn a_task_takes_a_free_tab_of_its_site_and_never_another_task_s() {
        let mut s = TabSet::default();
        let wa = s.insert(P(WA), None, true).unwrap();
        // Outreach without a tab of its own: the site's free tab.
        assert_eq!(
            s.open_at(WA, Actor::Task(9)),
            OpenAt::Into {
                id: wa,
                claim: true
            }
        );
        s.claim(wa, WATCH).unwrap();
        assert_eq!(s.open_at(WA, Actor::Task(9)), OpenAt::Held { id: wa });
        let out = Owner {
            key: 9,
            task: TabTask::Outreach,
        };
        assert_eq!(s.claim(wa, out), Err(WATCH));
        // A task without a tab never acts on the tab shown.
        assert_eq!(s.target(Actor::Task(9)), None);
    }

    #[test]
    fn a_task_holds_one_tab_and_lets_it_go_when_it_ends() {
        let mut s = TabSet::default();
        let a = s.insert(P(WA), None, true).unwrap();
        let b = s.insert(P(NEWS), None, true).unwrap();
        s.claim(a, WATCH).unwrap();
        s.claim(b, WATCH).unwrap();
        assert!(s.get(a).unwrap().owner.is_none());
        assert_eq!(s.owned_by(WATCH.key), Some(b));
        assert_eq!(s.release(WATCH.key), Some(b));
        assert_eq!(s.release(WATCH.key), None);
        assert!(s.tabs().iter().all(|t| t.owner.is_none()));
    }

    #[test]
    fn closing_the_tab_shown_shows_its_neighbour() {
        let mut s = TabSet::default();
        let a = s.insert(P("a.example.org"), None, true).unwrap();
        let b = s.insert(P("b.example.org"), None, true).unwrap();
        let c = s.insert(P("c.example.org"), None, true).unwrap();
        s.show(b);
        s.remove(b);
        assert_eq!(s.front(), Some(a));
        s.remove(a);
        assert_eq!(s.front(), Some(c));
        s.remove(c);
        assert_eq!(s.front(), None);
        assert!(s.is_empty());
    }

    #[test]
    fn a_hidden_tab_added_by_a_task_does_not_take_the_front() {
        let mut s = TabSet::default();
        let a = s.insert(P(NEWS), None, true).unwrap();
        let t = s.insert(P(WA), Some(WATCH), false).unwrap();
        assert_eq!(s.front(), Some(a));
        assert_eq!(s.owned_by(WATCH.key), Some(t));
        // With nothing shown, the task's new tab is shown.
        let mut e = TabSet::default();
        let t = e.insert(P(WA), Some(WATCH), false).unwrap();
        assert_eq!(e.front(), Some(t));
    }

    #[test]
    fn at_most_max_tabs() {
        let mut s = TabSet::default();
        let sites = [
            "a.example.org",
            "b.example.org",
            "c.example.org",
            "d.example.org",
            "e.example.org",
            "f.example.org",
        ];
        for (i, site) in sites.iter().enumerate() {
            let id = s.insert(P(site), None, true).unwrap();
            s.claim(
                id,
                Owner {
                    key: 100 + i as u64,
                    task: TabTask::Outreach,
                },
            )
            .unwrap();
        }
        assert_eq!(s.len(), MAX_TABS);
        assert!(s.insert(P("g.example.org"), None, true).is_none());
        assert_eq!(s.open_at("g.example.org", Actor::Front), OpenAt::Full);
        assert_eq!(s.open_at("g.example.org", Actor::Task(1)), OpenAt::Full);
        // One let go: a page of another site goes there rather than fail.
        s.release(100);
        let first = s.tabs()[0].id;
        assert_eq!(
            s.open_at("g.example.org", Actor::Front),
            OpenAt::Into {
                id: first,
                claim: false
            }
        );
    }
}
