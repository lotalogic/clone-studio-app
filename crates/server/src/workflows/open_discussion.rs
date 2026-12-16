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

//! `open_discussion`: "go to WhatsApp and open the discussion with Alice",
//! "open the discussion with Alice" while a messaging page is shown. One
//! request, read in code ([`read_request`], `files/<code>/open_discussion.toml`
//! patterns): the site (by the messaging sites' own words, or an address)
//! is opened in place of the assistant view if it is not shown, the page is
//! awaited (loading, signing in), then the host opens the discussion by the
//! name as heard (`page_steps::open_named`, the page's loose ranking). Only
//! a failure asks: several discussions match, none does, a dialog covers
//! the page; the step lists the page's discussions as buttons and takes a
//! name typed or said.
//!
//! No clone task and no send task: the page it opens stays when it ends
//! (kept as the user's, [`super::WorkflowHost::open_site`]), and the
//! discussion open is the context of what comes next (a voice message sent
//! there asks neither the site nor the recipient: `params::OpenChat`).
//!
//! | step | expects | then |
//! |---|---|---|
//! | `od-page` | none: the site opened, the page awaited, the discussion opened (cancellable) | done, or `od-who` with why |
//! | `od-who` | text (a name field): whose discussion; `act-row-N` the page's discussions; `act-retry` | done, or `od-who` with why |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

use super::{Ctx, Discussion, Expect, Input, Next, PageReadiness, Step, Workflow, WorkflowDef};
use crate::stage::protocol::Node;

/// Discussions offered as buttons when the name did not open one.
pub const ROWS: usize = 6;
/// The page awaited this long at most (a sign-in included).
pub const PAGE_WAIT_MAX: Duration = super::clone_voice::PAGE_WAIT_MAX;

/// What [`read_request`] read: the site's host (`None`: the page shown)
/// and the person as said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub site: Option<String>,
    /// `None`: the site alone ("open WhatsApp"): opened, waited for (a
    /// sign-in, a notice closed), nothing asked.
    pub person: Option<String>,
}

/// "Go to WhatsApp and open the discussion with Alice": the site and the
/// person, read in code from the whole utterance (the patterns of
/// `open_discussion.open`; any words before them, such as the assistant's
/// name or "I want to", are allowed). The site must be a messaging site
/// named by its word, or an address; anything else is not this request. A
/// request to clone or to send is never this one.
pub fn read_request(lang: Lang, said: &str) -> Option<Request> {
    use super::route::{Intent, classify};
    if matches!(classify(lang, said), Some(Intent::Clone | Intent::Send)) {
        return None;
    }
    let lex = cs_lang::lexicon(lang);
    let Some(c) = lex.pattern(cs_lang::pat::open_discussion::OPEN, said) else {
        // "Open WhatsApp", "go to Telegram": a messaging site alone (one of
        // the descriptors; an address alone is the brain's).
        let c = lex.pattern(cs_lang::pat::open_discussion::SITE, said)?;
        let site = crate::messaging_sites::host_of(lang, cs_lang::trim_heard(c.get("site")?))?;
        return Some(Request {
            site: Some(site),
            person: None,
        });
    };
    let person = cs_lang::trim_heard(c.get("person")?).to_string();
    if person.is_empty() || person.split_whitespace().count() > 5 {
        return None;
    }
    let site = match c.get("site").map(cs_lang::trim_heard) {
        None => None,
        Some(s) => Some(site_of(lang, s)?),
    };
    Some(Request {
        site,
        person: Some(person),
    })
}

/// A site as said: a messaging site's own word ("WhatsApp"), or an address
/// ("example.org").
fn site_of(lang: Lang, said: &str) -> Option<String> {
    if let Some(h) = super::generated_audio::site_host(lang, said) {
        return Some(h);
    }
    let s = said.trim().to_ascii_lowercase();
    let address = !s.contains(char::is_whitespace)
        && s.contains('.')
        && s.split('.')
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    address.then_some(s)
}

/// The site's name as the user knows it ("WhatsApp"), else its host.
fn site_label(host: &str) -> String {
    crate::messaging_sites::label(host)
}

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "open_discussion"
    }
    fn description(&self) -> String {
        mt!(workflows::open_discussion::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::open_discussion::ARGS)
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Source as S, Ty};
        const P: &[Param] = &[
            // Said (absent: the page shown). Not from the context: a site
            // given is one the user named, so with nobody named the site
            // alone is opened and nothing is asked.
            Param::new("site", Ty::Site, "od-page").from(&[S::Args, S::Request]),
            Param::new("person", Ty::Person, "od-who").from(&[S::Args]),
        ];
        P
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let lang = ctx.lang;
        let site = args
            .get("site")
            .and_then(Value::as_str)
            .and_then(|s| site_of(lang, s));
        if site.is_none() && !ctx.host.page_shown().await {
            return Err(tr!(lang, open_discussion::NO_SITE));
        }
        let person = args
            .get("person")
            .and_then(Value::as_str)
            .map(|p| cs_lang::trim_heard(p).to_string())
            .filter(|p| !p.is_empty());
        let at = if person.is_some() || site.is_some() {
            At::Page
        } else {
            At::Who
        };
        // The site alone ("open WhatsApp"), whoever started it: open it and
        // make it usable, ask nothing. A discussion is asked only when no
        // site was named either (the page shown is the site).
        let site_only = person.is_none() && site.is_some();
        Ok(Box::new(Open {
            lang,
            site_only: site_only.then(|| site.clone()).flatten(),
            site,
            person,
            at,
            rows: Vec::new(),
            notice: None,
            guess: None,
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Page,
    Who,
}

struct Open {
    lang: Lang,
    /// Started for the site alone (its host): done once it is usable.
    site_only: Option<String>,
    /// The site to open (`None`: the page shown).
    site: Option<String>,
    /// Whose discussion, as said (cleaned).
    person: Option<String>,
    at: At,
    /// The page's discussions, offered when the name did not open one.
    rows: Vec<String>,
    /// Why the last try did not open it.
    notice: Option<String>,
    /// A listed discussion near the name heard, asked about (first row).
    guess: Option<String>,
}

impl Open {
    /// Opens the site if it is not shown, waits for the page, then opens
    /// the person's discussion; any failure lands on the question with why.
    async fn run(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        if let Some(site) = self.site.take() {
            let opened = tokio::select! {
                r = tokio::time::timeout(
                    super::voice_message::SITE_OPEN_MAX,
                    ctx.host.open_site(&site),
                ) => r,
                _ = ctx.stop.cancelled() => return Next::Done(json!({"cancelled": true})),
            };
            match opened {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    log::info!("open_discussion: the site did not open: {}", e.message);
                    return Next::Done(json!({"opened": false, "say": e.shown(lang)}));
                }
                Err(_) => {
                    log::info!("open_discussion: the site did not open in time");
                    return Next::Done(
                        json!({"opened": false, "say": tr!(lang, voice_message::SITE_TOO_LONG)}),
                    );
                }
            }
        }
        if let Err(why) = self.wait(ctx).await {
            if ctx.stop.is_cancelled() {
                return Next::Done(json!({"cancelled": true}));
            }
            self.notice = Some(why);
            self.ask_who(ctx).await;
            return Next::Show;
        }
        if let Some(host) = &self.site_only
            && self.person.is_none()
        {
            // Usable now: notices closed by the readiness check, signed in.
            log::info!("open_discussion: the site alone is open and ready");
            return Next::Done(json!({
                "opened": true,
                "say": tr!(lang, open_discussion::SITE_OPEN, site = site_label(host)),
            }));
        }
        let Some(person) = self.person.clone() else {
            self.ask_who(ctx).await;
            return Next::Show;
        };
        self.open_named(ctx, &person).await
    }

    /// The page ready (settled, signed in), the sign-in line said once.
    async fn wait(&mut self, ctx: &Ctx<'_>) -> Result<(), String> {
        let lang = self.lang;
        let start = Instant::now();
        let mut said_sign_in = false;
        let mut last = None;
        loop {
            if ctx.stop.is_cancelled() {
                return Err(String::new());
            }
            let r = ctx.host.page_readiness().await;
            if last.as_ref() != Some(&r) {
                log::info!("open_discussion: the page is {r:?}");
            }
            match &r {
                PageReadiness::Ready => return Ok(()),
                PageReadiness::Blocked(b) => {
                    return Err(tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks()));
                }
                PageReadiness::SignIn if !said_sign_in => {
                    said_sign_in = true;
                    let t = tr!(lang, clone_voice::page_wait::SIGN_IN);
                    ctx.stage.host_update("answer", json!({"label": t}));
                    ctx.host.say(&t).await;
                }
                _ => {}
            }
            last = Some(r);
            if start.elapsed() > PAGE_WAIT_MAX {
                return Err(tr!(lang, clone_voice::discussion::FAILED));
            }
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
    }

    async fn ask_who(&mut self, ctx: &Ctx<'_>) {
        if self.rows.is_empty() {
            self.rows = ctx.host.page_rows(ROWS).await;
        }
        self.at = At::Who;
    }

    async fn open_named(&mut self, ctx: &Ctx<'_>, name: &str) -> Next {
        let r = ctx.host.open_discussion(name).await;
        self.after(ctx, name, r).await
    }

    async fn after(
        &mut self,
        ctx: &Ctx<'_>,
        name: &str,
        r: crate::studio::ApiResult<Discussion>,
    ) -> Next {
        let lang = self.lang;
        self.guess = None;
        let why = match r {
            Ok(Discussion::Near(t)) => {
                self.ask_who(ctx).await;
                self.notice = Some(super::near::offer(lang, &t, &mut self.rows));
                self.person = Some(t.clone());
                self.guess = Some(t);
                return Next::Show;
            }
            Ok(Discussion::Opened) => {
                log::info!("open_discussion: opened");
                // The discussion opened is known from now on: models read
                // its pseudonym, never its name.
                if let Some(names) = ctx.host.known_names() {
                    names.discussion(name);
                }
                return Next::Done(json!({
                    "opened": true,
                    "say": tr!(lang, open_discussion::OPENED, name = name),
                }));
            }
            Ok(Discussion::Several(labels)) => {
                self.rows = labels;
                tr!(lang, clone_voice::discussion::SEVERAL)
            }
            Ok(Discussion::NotFound) => tr!(lang, clone_voice::discussion::NOT_FOUND, name = name),
            Ok(Discussion::Blocked(b)) => {
                tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks())
            }
            Ok(Discussion::Failed(why)) => {
                log::info!("open_discussion: not opened ({why})");
                tr!(lang, clone_voice::discussion::FAILED)
            }
            Err(e) => e.shown(lang),
        };
        self.person = Some(name.to_string());
        self.notice = Some(why);
        self.ask_who(ctx).await;
        Next::Show
    }
}

#[async_trait]
impl Workflow for Open {
    fn step(&self) -> Step {
        let lang = self.lang;
        match self.at {
            At::Page => {
                let mut s = Step::new(
                    "od-page",
                    tr!(lang, open_discussion::TITLE),
                    tr!(lang, clone_voice::page_wait::SAY),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::page_wait::LOADING),
                    },
                );
                s.cancellable = true;
                s.uses_page = true;
                if let Some(h) = &self.site {
                    s.body.push(
                        Node::trusted("od-site", "text")
                            .prop("text", site_label(h))
                            .prop("tone", "muted")
                            .prop("size", "sm"),
                    );
                }
                s
            }
            At::Who => {
                let mut s = Step::new(
                    "od-who",
                    tr!(lang, open_discussion::TITLE),
                    tr!(lang, open_discussion::WHO),
                    Expect::Text {
                        label: tr!(lang, clone_voice::discussion::LABEL),
                        value: self.person.clone().unwrap_or_default(),
                    },
                );
                s.can_back = false;
                s.focus = 1;
                s.uses_page = true;
                s.name_field = true;
                s.notice = self.notice.clone();
                for (i, r) in self.rows.iter().enumerate() {
                    let label: String = r.chars().take(80).collect();
                    let mut b = Node::trusted(format!("act-row-{i}"), "button")
                        .prop("label", label)
                        .prop("icon", "voice");
                    if i == 0 && self.guess.is_some() {
                        b = b.prop("tone", "primary");
                    }
                    s.body.push(b);
                }
                s
            }
        }
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match (self.at, input) {
            (At::Who, Input::Text(t)) => {
                let t = cs_lang::trim_heard(&t).to_string();
                if t.is_empty() {
                    return Err(tr!(lang, open_discussion::WHO));
                }
                Ok(self.open_named(ctx, &t).await)
            }
            (At::Who, Input::Action(a)) if a == super::near::NO => {
                self.guess = None;
                self.person = None;
                self.notice = None;
                Ok(Next::Show)
            }
            (At::Who, Input::Action(a)) if a.starts_with("row-") => {
                let row = a["row-".len()..]
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.rows.get(i).cloned())
                    .ok_or_else(|| tr!(lang, open_discussion::WHO))?;
                let r = ctx.host.open_row(&row).await;
                Ok(self.after(ctx, &row, r).await)
            }
            _ => Err(tr!(lang, open_discussion::WHO)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        if self.at == At::Page {
            return self.run(ctx).await;
        }
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    fn uses_page(&self) -> bool {
        true
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<super::voice::Spoken> {
        // Whose discussion: what is said is the name (a discussion pressed
        // by its label was matched before, as a visible action).
        if self.at == At::Who {
            if let Some(g) = &self.guess
                && let Some(r) = super::near::reply(lang, said, g)
            {
                return Some(super::voice::Spoken::Input(super::near::input(r)));
            }
            let t = cs_lang::trim_heard(said);
            return (!t.is_empty())
                .then(|| super::voice::Spoken::Input(Input::Text(t.to_string())));
        }
        super::voice::match_spoken(step, said, lang)
    }

    fn slots(&self) -> Value {
        // Never the person's name: whether one was given.
        json!({"person": self.person.is_some(), "step": match self.at { At::Page => "page", At::Who => "who" }})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_is_read_in_code() {
        let en = Lang::English;
        let fr = Lang::French;
        let site = |s: &str| Some(s.to_string());
        for (lang, said, want) in [
            (
                en,
                "Go to WhatsApp and open the discussion with Alice Taylor.",
                Some((site("web.whatsapp.com"), "Alice Taylor")),
            ),
            (
                en,
                "open the conversation with Alice on WhatsApp",
                Some((site("web.whatsapp.com"), "Alice")),
            ),
            (en, "open the discussion with Alice", Some((None, "Alice"))),
            (
                fr,
                "Va sur WhatsApp et ouvre la discussion avec Alice.",
                Some((site("web.whatsapp.com"), "Alice")),
            ),
            (
                fr,
                "je veux aller sur WhatsApp et ouvrir la discussion avec Alice Taylor",
                Some((site("web.whatsapp.com"), "Alice Taylor")),
            ),
            (fr, "ouvre la discussion d'Alice", Some((None, "Alice"))),
            (
                fr,
                "ouvre la conversation avec Bob sur example.org",
                Some((site("example.org"), "Bob")),
            ),
            // Not this request: a clone, a send, an unknown site, nothing.
            (
                fr,
                "clone la voix d'Alice et ouvre la discussion avec Alice",
                None,
            ),
            (
                fr,
                "envoie un message vocal et ouvre la discussion avec Bob",
                None,
            ),
            (fr, "va sur foobar et ouvre la discussion avec Alice", None),
            // A service no shipped descriptor describes (never tried).
            (en, "Nova, go to Telegram and open the chat with Bob", None),
            (en, "go to Telegram", None),
            (en, "open a file", None),
            (en, "go to example.org", None),
            (fr, "ouvre la page des réglages", None),
        ] {
            let got = read_request(lang, said).map(|r| (r.site, r.person));
            let want = want.map(|(s, p)| (s, Some(p.to_string())));
            assert_eq!(got, want, "{said}");
        }
        // A messaging site alone: the site, nobody.
        for (lang, said, host) in [
            (fr, "ouvre WhatsApp", "web.whatsapp.com"),
            (fr, "Nova, va sur WhatsApp", "web.whatsapp.com"),
            (en, "open WhatsApp", "web.whatsapp.com"),
        ] {
            let r = read_request(lang, said).expect(said);
            assert_eq!((r.site.as_deref(), r.person), (Some(host), None), "{said}");
        }
    }
}
