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

//! `delete_sent_message`: deletes, for everyone, the user's own last
//! message (a voice note, or any) in the discussion open on a messaging
//! site shown in place of the assistant view. In-app only.
//!
//! The target is read in code from the page (`page_controls.js`
//! `messages`): the last message on the user's side (`right`) of the
//! kind asked, among the last ones the page shows. A page that draws no
//! sides is read by its site's own-message marker
//! ([`crate::own_messages`]: hovering, no press) when the descriptor
//! declares one. Deleting for everyone
//! cannot be undone and is seen by the other people of the discussion, so
//! only a click on a trusted confirm, its box ticked, deletes: the card
//! states the discussion, the kind of the message, its length and the time
//! the site shows on it. Neither a model nor a spoken "yes" approves.
//!
//! The gestures are generic, the site's labels are data of its messaging
//! descriptor ([`crate::messaging_sites::DeleteGestures`]): hover the
//! message's row, press the control its `menu` labels name among what the
//! hover revealed, choose the `item` of the menu that opened, then the
//! `everyone` button of the confirmation (never the one that deletes for
//! the user alone; without it, the confirmation is closed by its `cancel`
//! button and nothing is deleted). Before the first gesture the page is
//! read again: another discussion open, or another message now last,
//! brings the card back for a new click. A site without gestures (none
//! tried there) refuses by name.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `dm-read` | none: the discussion read, the message found | `dm-confirm`, or done (why not) |
//! | `dm-confirm` | confirm (click only): delete it for everyone | `dm-deleting` |
//! | `dm-deleting` | none: the gestures on the page (cancellable) | done, or `dm-confirm` with why |

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::{Ctx, Expect, Input, Next, Step, Workflow, WorkflowDef};
use crate::messaging_sites::{DeleteGestures, label_key};
use crate::own_messages::OwnReader;
use crate::page::{ChatMessage, PageElement, PageReport};
use crate::page_steps::PageDriver;
use crate::stage::Consent;
use crate::stage::protocol::Node;

pub const NAME: &str = "delete_sent_message";

/// Messages read from the end of the open discussion.
pub const READ_LAST: usize = 40;
/// On a page without sides: messages hovered, from the last one back, to
/// tell the user's own ([`crate::own_messages`]).
pub const OWN_HOVERS: usize = 10;
/// After a hover: time for the page to draw the controls it reveals.
const HOVER_SETTLE: Duration = Duration::from_millis(400);
/// After a press: time for a menu or a confirmation to open.
const PRESS_SETTLE: Duration = Duration::from_millis(600);
/// After the deletion: time for the discussion to draw it.
const DELETE_SETTLE: Duration = Duration::from_millis(1500);
/// Characters of the user's own text shown on the confirm card.
const TEXT_SHOWN: usize = 120;

/// Which of the user's messages: a voice note, or any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    VoiceMessage,
    Any,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VoiceMessage => "voice_message",
            Self::Any => "any",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "voice_message" => Some(Self::VoiceMessage),
            "any" => Some(Self::Any),
            _ => None,
        }
    }
    fn fits(self, m: &ChatMessage) -> bool {
        match self {
            Self::VoiceMessage => m.kind == "audio",
            Self::Any => true,
        }
    }
}

/// "Delete the last voice message", "supprime le dernier vocal": a verb of
/// deleting, a message (a voice note or any), and the last one or the one
/// sent, read in code (`delete_message` lexicon). The app's own generated
/// audio (`generated_audio`) is never this request.
pub fn read_request(lang: Lang, said: &str) -> Option<Kind> {
    use cs_lang::lex::delete_message as w;
    let lex = cs_lang::lexicon(lang);
    let has = |c| lex.has(c, said);
    if !has(w::DELETE) || has(w::GENERATED) || !(has(w::LAST) || has(w::SENT)) {
        return None;
    }
    if has(w::VOICE) {
        Some(Kind::VoiceMessage)
    } else if has(w::MESSAGE) {
        Some(Kind::Any)
    } else {
        None
    }
}

/// Why no message of the user's can be the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoTarget {
    /// The page shows no side for its messages: the user's own cannot be
    /// told from the others'.
    NoSides,
    /// No message of the kind on the user's side among those read.
    None,
}

/// The message to delete: the last one on the user's side (`right`) of
/// `kind`, with an id of the page's script to reach it.
pub fn target(messages: &[ChatMessage], kind: Kind) -> Result<&ChatMessage, NoTarget> {
    let sides = messages
        .iter()
        .any(|m| matches!(m.side.as_deref(), Some("left" | "right")));
    if !sides {
        return Err(NoTarget::NoSides);
    }
    messages
        .iter()
        .rev()
        .find(|m| m.side.as_deref() == Some("right") && kind.fits(m) && m.id.is_some())
        .ok_or(NoTarget::None)
}

/// The control among `elements` whose label is one of `labels` (already
/// [`label_key`]'s), whole; else the only one whose label holds one of
/// them as whole words. `None` when none or several fit loosely.
pub fn pick_labelled<'a>(
    elements: &'a [PageElement],
    labels: &[String],
) -> Option<&'a PageElement> {
    let keyed: Vec<(String, &PageElement)> =
        elements.iter().map(|e| (label_key(&e.label), e)).collect();
    if let Some(e) = labels
        .iter()
        .find_map(|l| keyed.iter().find(|(k, _)| k == l).map(|(_, e)| *e))
    {
        return Some(e);
    }
    let mut loose = keyed.iter().filter(|(k, _)| {
        let padded = format!(" {k} ");
        labels.iter().any(|l| padded.contains(&format!(" {l} ")))
    });
    match (loose.next(), loose.next()) {
        (Some((_, e)), None) => Some(e),
        _ => None,
    }
}

/// The discussion's name as compared before deleting: exactly the one the
/// card stated (no loose fit: the act cannot be undone).
fn same_title(a: &str, b: &str) -> bool {
    let a = cs_lang::fold(&crate::page::clean_title(a));
    !a.is_empty() && a == cs_lang::fold(&crate::page::clean_title(b))
}

/// The same message as `was`: its key, and still what it was (a deleted
/// one is drawn again as a notice of another kind or text).
fn same_message(m: &ChatMessage, was: &ChatMessage) -> bool {
    m.key == was.key && m.kind == was.kind && m.text == was.text
}

/// What the gestures did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deleted {
    /// The message is no longer shown as it was.
    Verified,
    /// Pressed; the message is still drawn as it was.
    Unverified,
}

/// Why nothing was deleted.
#[derive(Debug, Clone, PartialEq)]
pub enum NotDeleted {
    /// Another discussion is open, or another message is now the last one:
    /// the discussion's name and the message now, for a new click.
    Changed(Option<Box<(String, ChatMessage)>>),
    NoMenu,
    NoItem,
    /// The confirmation offers no deletion for everyone (closed again).
    NoEveryone,
    /// The page did not answer or refused a gesture (its status).
    Page(String),
    Stopped,
}

async fn run(d: &dyn PageDriver, args: Value) -> Result<PageReport, NotDeleted> {
    d.run(args).await.map_err(|e| NotDeleted::Page(e.message))
}

async fn press(d: &dyn PageDriver, id: &str) -> Result<(), NotDeleted> {
    let r = run(d, json!({"action": "click", "target": id})).await?;
    if r.status == "click_dispatched" {
        Ok(())
    } else {
        Err(NotDeleted::Page(r.status))
    }
}

/// The discussion open and its last messages, with sides where `own` can
/// tell them on a page that draws none.
pub async fn read(d: &dyn PageDriver, own: &OwnReader) -> crate::studio::ApiResult<PageReport> {
    let mut r = d
        .run(json!({"action": "messages", "limit": READ_LAST}))
        .await?;
    own.assign(d, &mut r.messages, OWN_HOVERS, &|_| true).await;
    Ok(r)
}

/// Deletes `was` for everyone in the discussion `title`, with the site's
/// `gestures`. Takes the user's click ([`Consent`]): one click, one
/// deletion. Reads the page again first (the same discussion, the same
/// message still the last of `kind`); stops between gestures when `stop`
/// is cancelled, closing a confirmation left open.
#[allow(clippy::too_many_arguments)]
pub async fn delete_on_page(
    d: &dyn PageDriver,
    gestures: &DeleteGestures,
    own: &OwnReader,
    title: &str,
    was: &ChatMessage,
    kind: Kind,
    _consent: &Consent,
    stop: &CancellationToken,
) -> Result<Deleted, NotDeleted> {
    let now = read(d, own)
        .await
        .map_err(|e| NotDeleted::Page(e.message))?;
    let open = now.open_title.clone().unwrap_or_default();
    let fresh = target(&now.messages, kind).ok().cloned();
    let still = same_title(title, &open) && fresh.as_ref().is_some_and(|m| same_message(m, was));
    let Some(m) = fresh.clone().filter(|_| still) else {
        let again = fresh
            .filter(|_| !crate::page::clean_title(&open).is_empty())
            .map(|m| Box::new((crate::page::clean_title(&open), m)));
        log::info!("delete_sent_message: the discussion changed since the card; nothing pressed");
        return Err(NotDeleted::Changed(again));
    };
    let Some(id) = m.id.clone() else {
        return Err(NotDeleted::NoMenu);
    };
    if stop.is_cancelled() {
        return Err(NotDeleted::Stopped);
    }
    let h = run(d, json!({"action": "hover", "target": id})).await?;
    if !matches!(
        h.status.as_str(),
        "hover_events_dispatched" | "hover_dispatched" | "hover_requested"
    ) {
        log::info!(
            "delete_sent_message: the message was not hovered ({})",
            h.status
        );
        return Err(NotDeleted::NoMenu);
    }
    d.pause(HOVER_SETTLE).await;
    let shown = run(d, json!({"action": "revealed"})).await?;
    let Some(menu) = pick_labelled(&shown.elements, &gestures.menu).map(|e| e.id.clone()) else {
        log::info!(
            "delete_sent_message: no menu control among {} revealed",
            shown.elements.len()
        );
        return Err(NotDeleted::NoMenu);
    };
    if stop.is_cancelled() {
        return Err(NotDeleted::Stopped);
    }
    press(d, &menu).await?;
    d.pause(PRESS_SETTLE).await;
    let items = run(d, json!({"action": "revealed"})).await?;
    let Some(item) = pick_labelled(&items.elements, &gestures.item).map(|e| e.id.clone()) else {
        log::info!(
            "delete_sent_message: no delete item among {} in the menu",
            items.elements.len()
        );
        return Err(NotDeleted::NoItem);
    };
    if stop.is_cancelled() {
        return Err(NotDeleted::Stopped);
    }
    press(d, &item).await?;
    d.pause(PRESS_SETTLE).await;
    let dialog = run(d, json!({"action": "revealed"})).await?;
    let everyone = pick_labelled(&dialog.elements, &gestures.everyone).map(|e| e.id.clone());
    let cancel = pick_labelled(&dialog.elements, &gestures.cancel).map(|e| e.id.clone());
    let everyone = match everyone {
        Some(e) if !stop.is_cancelled() => e,
        found => {
            // Nothing for everyone (only for the user, or nothing known),
            // or stopped: the confirmation is closed, nothing deleted.
            if let Some(c) = cancel {
                let _ = press(d, &c).await;
            }
            if found.is_none() {
                log::info!(
                    "delete_sent_message: no deletion for everyone among {} offered",
                    dialog.elements.len()
                );
                return Err(NotDeleted::NoEveryone);
            }
            return Err(NotDeleted::Stopped);
        }
    };
    press(d, &everyone).await?;
    d.pause(DELETE_SETTLE).await;
    let after = read(d, own)
        .await
        .map_err(|e| NotDeleted::Page(e.message))?;
    let gone = !after.messages.iter().any(|x| same_message(x, &m));
    log::info!("delete_sent_message: deleted for everyone (seen to go: {gone})");
    Ok(if gone {
        Deleted::Verified
    } else {
        Deleted::Unverified
    })
}

pub struct Def {
    /// The page shown, through its fixed script.
    pub page: Arc<dyn PageDriver>,
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::delete_sent_message::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::delete_sent_message::ARGS)
    }
    fn intents(&self) -> &'static [super::route::Intent] {
        &[super::route::Intent::DeleteSent]
    }
    fn params(&self) -> &'static [super::params::Param] {
        use super::params::{Param, Source as S, Ty};
        const P: &[Param] = &[
            Param::new("kind", Ty::MessageKind, "dm-read")
                .options(&["voice_message", "any"])
                .from(&[S::Request, S::Args]),
            Param::new("act", Ty::ActRef, "dm-read").from(&[S::Request, S::Args]),
        ];
        P
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let lang = ctx.lang;
        let mut kind = args
            .get("kind")
            .and_then(Value::as_str)
            .and_then(Kind::parse)
            .unwrap_or(Kind::Any);
        let act = match args.get("act").and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(crate::action_history::parse_ref))
        }) {
            Some(seq) => {
                let id = format!("#{seq}");
                let Some((change, title)) = ctx.host.recorded_act(seq) else {
                    return Err(tr!(lang, delete_message::NO_ACT, id = id));
                };
                if !matches!(
                    change.event,
                    crate::StateChangeKind::MessageSent | crate::StateChangeKind::AutoReplySent
                ) {
                    return Err(tr!(lang, delete_message::NOT_SENT, id = id));
                }
                // The act says what was sent: a voice note is looked for
                // among the voice notes, whatever kind was asked.
                kind = if change.detail.as_deref() == Some("voice_message") {
                    Kind::VoiceMessage
                } else {
                    Kind::Any
                };
                Some(Act {
                    secs: change.secs,
                    title,
                })
            }
            None => None,
        };
        let site = match ctx.host.shown_site().await {
            Some(host) => crate::messaging_sites::by_host(&host).map(|s| (host, s)),
            None => None,
        };
        let Some((host, site)) = site else {
            return Err(tr!(lang, delete_message::NO_DISCUSSION));
        };
        let Some(gestures) = site.delete().cloned() else {
            log::info!("delete_sent_message: {} does not delete", site.id);
            return Err(tr!(lang, delete_message::UNSUPPORTED, site = site.name));
        };
        Ok(Box::new(Delete {
            lang,
            page: self.page.clone(),
            host,
            gestures,
            own: OwnReader::new(site.own().cloned()).with_marks(site.sides().cloned()),
            kind,
            act,
            at: At::Read,
            title: String::new(),
            message: None,
            consent: None,
            notice: None,
        }))
    }
}

/// A sent message named by its id in the action history: what code
/// checks the page against.
#[derive(Debug, Clone)]
struct Act {
    /// Its length, when it was audio.
    secs: Option<u32>,
    /// The discussion it was sent in (code only).
    title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Read,
    Confirm,
    Deleting,
}

struct Delete {
    lang: Lang,
    page: Arc<dyn PageDriver>,
    /// The site's host (the page shown when it started).
    host: String,
    gestures: DeleteGestures,
    /// What is known of whose messages are whose, on a page without sides.
    own: OwnReader,
    kind: Kind,
    act: Option<Act>,
    at: At,
    /// The discussion open, as its header names it (the site's data, on
    /// the card only).
    title: String,
    /// The message the card states.
    message: Option<ChatMessage>,
    /// The user's click, taken by the deletion once.
    consent: Option<Consent>,
    notice: Option<String>,
}

impl Delete {
    /// Reads the discussion and finds the message; `Err`: why not, said.
    async fn find(&mut self) -> Result<(), String> {
        let lang = self.lang;
        let r = read(self.page.as_ref(), &self.own).await.map_err(|e| {
            log::info!("delete_sent_message: the page was not read: {}", e.message);
            tr!(lang, delete_message::FAILED)
        })?;
        let title = r
            .open_title
            .as_deref()
            .map(crate::page::clean_title)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| tr!(lang, delete_message::NO_DISCUSSION))?;
        if let Some(want) = self.act.as_ref().and_then(|a| a.title.as_deref())
            && label_key(want) != label_key(&title)
        {
            return Err(tr!(lang, delete_message::OTHER_DISCUSSION));
        }
        // Read by hovering: a message of the kind left untold may be the
        // user's, so none found is not "none of yours".
        let untold = self.own.declared()
            && r.messages
                .iter()
                .any(|m| m.side.is_none() && self.kind.fits(m));
        let m = target(&r.messages, self.kind).map_err(|why| match (why, self.kind) {
            (NoTarget::None, _) if untold => tr!(lang, delete_message::NO_SIDES),
            (NoTarget::NoSides, _) => tr!(lang, delete_message::NO_SIDES),
            (NoTarget::None, Kind::VoiceMessage) => tr!(lang, delete_message::NONE_VOICE),
            (NoTarget::None, Kind::Any) => tr!(lang, delete_message::NONE_ANY),
        })?;
        // The act named must still be the last one of its kind: a length
        // that differs by more than the sites' rounding is another message.
        if let (Some(want), Some(have)) = (
            self.act.as_ref().and_then(|a| a.secs),
            m.duration_secs.filter(|s| *s > 0.0),
        ) && (f64::from(want) - have).abs() > 1.5
        {
            return Err(tr!(lang, delete_message::NOT_LAST));
        }
        log::info!(
            "delete_sent_message: a {} message of the user's found among {}",
            m.kind,
            r.messages.len()
        );
        self.message = Some(m.clone());
        self.title = title;
        Ok(())
    }

    fn facts(&self) -> Node {
        let lang = self.lang;
        let mut card = Node::trusted("dm-facts", "card").prop("title", self.title.clone());
        card = card.child(Node::trusted("dm-fact-discussion", "text").prop(
            "text",
            tr!(
                lang,
                delete_message::DISCUSSION,
                name = self.title.chars().take(120).collect::<String>(),
                site = crate::messaging_sites::label(&self.host)
            ),
        ));
        if let Some(m) = &self.message {
            let what = if m.kind == "audio" {
                match m.duration_secs.filter(|s| *s > 0.0) {
                    Some(s) => tr!(
                        lang,
                        delete_message::KIND_VOICE_SECS,
                        secs = s.round() as u64
                    ),
                    None => tr!(lang, delete_message::KIND_VOICE),
                }
            } else {
                let text: String = m.text.chars().take(TEXT_SHOWN).collect();
                tr!(lang, delete_message::KIND_TEXT, text = text)
            };
            card = card.child(Node::trusted("dm-fact-kind", "text").prop("text", what));
            if let Some(t) = m.time.as_deref().filter(|t| !t.trim().is_empty()) {
                card = card.child(
                    Node::trusted("dm-fact-time", "text")
                        .prop("text", tr!(lang, delete_message::SHOWN_AT, time = t))
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
            }
        }
        card
    }

    async fn delete(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        let (Some(consent), Some(was)) = (self.consent.take(), self.message.clone()) else {
            self.at = At::Confirm;
            return Next::Show;
        };
        let r = delete_on_page(
            self.page.as_ref(),
            &self.gestures,
            &self.own,
            &self.title,
            &was,
            self.kind,
            &consent,
            &ctx.stop,
        )
        .await;
        let why = match r {
            Ok(done) => {
                let kind = if was.kind == "audio" {
                    "voice_message"
                } else {
                    "text"
                };
                let verified = done == Deleted::Verified;
                if verified {
                    // Told to the assistant's next turn: the site, the kind,
                    // the times and the length, never the discussion's name.
                    ctx.host.record_change(
                        crate::StateChange::message_deleted(
                            &self.host,
                            kind,
                            was.time.as_deref(),
                            was.duration_secs,
                        )
                        .titled(Some(&self.title)),
                    );
                }
                let say = if verified {
                    tr!(lang, delete_message::DELETED)
                } else {
                    tr!(lang, delete_message::UNVERIFIED)
                };
                return Next::Done(json!({
                    "deleted": true,
                    "verified": verified,
                    "kind": kind,
                    "say": say,
                }));
            }
            Err(NotDeleted::Stopped) => return Next::Done(json!({"cancelled": true})),
            Err(NotDeleted::Changed(again)) => {
                // Another discussion or another message: the card again,
                // stating it, for a new click (or nothing left to delete).
                let Some((title, m)) = again.map(|b| *b) else {
                    return Next::Done(json!({
                        "deleted": false,
                        "say": tr!(lang, delete_message::CHANGED_NONE),
                    }));
                };
                self.title = title;
                self.message = Some(m);
                tr!(lang, delete_message::CHANGED)
            }
            Err(NotDeleted::NoMenu) => tr!(lang, delete_message::NO_MENU),
            Err(NotDeleted::NoItem) => tr!(lang, delete_message::NO_ITEM),
            Err(NotDeleted::NoEveryone) => tr!(lang, delete_message::NO_EVERYONE),
            Err(NotDeleted::Page(status)) => {
                log::info!("delete_sent_message: a gesture failed ({status})");
                tr!(lang, delete_message::FAILED)
            }
        };
        self.notice = Some(why);
        self.at = At::Confirm;
        Next::Show
    }
}

#[async_trait]
impl Workflow for Delete {
    fn step(&self) -> Step {
        let lang = self.lang;
        match self.at {
            At::Read | At::Deleting => {
                let (id, label) = if self.at == At::Read {
                    ("dm-read", tr!(lang, delete_message::READING))
                } else {
                    ("dm-deleting", tr!(lang, delete_message::DELETING))
                };
                let mut s = Step::new(
                    id,
                    tr!(lang, delete_message::TITLE),
                    label.clone(),
                    Expect::Progress { label },
                );
                s.cancellable = true;
                s.uses_page = true;
                s.can_back = false;
                s
            }
            At::Confirm => {
                let mut s = Step::new(
                    "dm-confirm",
                    tr!(lang, delete_message::CONFIRM_TITLE),
                    tr!(lang, delete_message::CONFIRM_SAY),
                    Expect::Confirm {
                        title: tr!(lang, delete_message::CONFIRM_TITLE),
                        check: tr!(lang, delete_message::CHECK),
                        confirm: tr!(lang, delete_message::CONFIRM),
                        cancel: tr!(lang, delete_message::KEEP),
                        decline: false,
                        alt: None,
                    },
                );
                s.can_back = false;
                s.uses_page = true;
                s.notice = self.notice.clone();
                s.body.push(self.facts());
                s
            }
        }
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        match (self.at, input) {
            (At::Confirm, Input::Confirm(Some(consent))) => {
                self.consent = Some(consent);
                self.notice = None;
                self.at = At::Deleting;
                Ok(Next::Show)
            }
            (At::Confirm, Input::Confirm(None)) => Err(tr!(lang, delete_message::TICK)),
            _ => Err(tr!(lang, delete_message::CONFIRM_SAY)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        match self.at {
            At::Read => {
                let stop = ctx.stop.clone();
                let found = tokio::select! {
                    r = self.find() => r,
                    _ = stop.cancelled() => return Next::Done(json!({"cancelled": true})),
                };
                match found {
                    Ok(()) => {
                        self.at = At::Confirm;
                        Next::Show
                    }
                    Err(why) => Next::Done(json!({"deleted": false, "say": why})),
                }
            }
            At::Deleting => self.delete(ctx).await,
            At::Confirm => Next::Show,
        }
    }

    fn back(&mut self) -> bool {
        false
    }

    fn uses_page(&self) -> bool {
        true
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {
        self.consent = None;
    }

    fn slots(&self) -> Value {
        // Never the discussion's name nor the message: its kind and step.
        let step = match self.at {
            At::Read => "read",
            At::Confirm => "confirm",
            At::Deleting => "deleting",
        };
        json!({"kind": self.kind.as_str(), "found": self.message.is_some(), "step": step})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    fn msg(key: &str, kind: &str, side: Option<&str>, id: Option<&str>) -> ChatMessage {
        ChatMessage {
            key: key.into(),
            kind: kind.into(),
            side: side.map(String::from),
            text: if kind == "text" {
                key.into()
            } else {
                String::new()
            },
            time: Some("14:10".into()),
            id: id.map(String::from),
            duration_secs: (kind == "audio").then_some(7.0),
            author: None,
            marks: Vec::new(),
        }
    }

    #[test]
    fn the_target_is_the_last_own_message_of_the_kind() {
        let list = vec![
            msg("a1", "audio", Some("right"), Some("e1")),
            msg("t1", "text", Some("right"), Some("e2")),
            msg("a2", "audio", Some("left"), Some("e3")),
            msg("t2", "text", Some("left"), Some("e4")),
        ];
        assert_eq!(target(&list, Kind::VoiceMessage).unwrap().key, "a1");
        assert_eq!(target(&list, Kind::Any).unwrap().key, "t1");
        // Only the other person's: none of the user's.
        let theirs = vec![msg("a2", "audio", Some("left"), Some("e3"))];
        assert_eq!(target(&theirs, Kind::Any), Err(NoTarget::None));
        // No sides at all: the user's own cannot be told.
        let flat = vec![msg("a1", "audio", None, Some("e1"))];
        assert_eq!(target(&flat, Kind::Any), Err(NoTarget::NoSides));
        // A message the script gave no id cannot be reached.
        let no_id = vec![
            msg("a0", "audio", Some("right"), Some("e0")),
            msg("a1", "audio", Some("right"), None),
        ];
        assert_eq!(target(&no_id, Kind::VoiceMessage).unwrap().key, "a0");
    }

    fn el(id: &str, label: &str) -> PageElement {
        serde_json::from_value(json!({"id": id, "label": label, "role": "button"})).unwrap()
    }

    fn gestures() -> DeleteGestures {
        let k = |v: &[&str]| v.iter().map(|s| label_key(s)).collect::<Vec<_>>();
        DeleteGestures {
            menu: k(&["Message menu"]),
            item: k(&["Remove"]),
            everyone: k(&["Remove for everyone"]),
            cancel: k(&["Cancel"]),
        }
    }

    #[test]
    fn labels_match_whole_and_never_the_other_deletion() {
        let g = gestures();
        let dialog = [
            el("x1", "Remove for me"),
            el("x2", "REMOVE  for everyone"),
            el("x3", "Cancel"),
        ];
        assert_eq!(pick_labelled(&dialog, &g.everyone).unwrap().id, "x2");
        // Only "for me" offered: nothing for everyone.
        assert!(pick_labelled(&dialog[..1], &g.everyone).is_none());
        let menu = [el("m1", "Reply"), el("m2", "Remove"), el("m3", "Forward")];
        assert_eq!(pick_labelled(&menu, &g.item).unwrap().id, "m2");
        // Loose only when one fits.
        let loose = [el("c1", "Open the message menu here")];
        assert_eq!(pick_labelled(&loose, &g.menu).unwrap().id, "c1");
        let two = [el("c1", "message menu a"), el("c2", "message menu b")];
        assert!(pick_labelled(&two, &g.menu).is_none());
    }

    /// A page answering each action with the next report scripted for it
    /// (the last one kept), recording the gestures.
    #[derive(Default)]
    struct Page {
        script: Mutex<HashMap<String, VecDeque<PageReport>>>,
        calls: Mutex<Vec<String>>,
    }

    impl Page {
        fn on(&self, action: &str, r: PageReport) {
            self.script
                .lock()
                .unwrap()
                .entry(action.into())
                .or_default()
                .push_back(r);
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl PageDriver for Page {
        async fn run(&self, args: Value) -> crate::studio::ApiResult<PageReport> {
            let action = args["action"].as_str().unwrap_or_default().to_string();
            let target = args["target"].as_str().unwrap_or_default();
            self.calls
                .lock()
                .unwrap()
                .push(format!("{action} {target}").trim().to_string());
            let mut s = self.script.lock().unwrap();
            let q = s.entry(action.clone()).or_default();
            let mut r = if q.len() > 1 {
                q.pop_front().unwrap()
            } else {
                q.front().cloned().unwrap_or_default()
            };
            if r.status.is_empty() {
                r.status = match action.as_str() {
                    "click" => "click_dispatched".into(),
                    "hover" => "hover_events_dispatched".into(),
                    _ => "ok".into(),
                };
            }
            Ok(r)
        }
        async fn pause(&self, _d: Duration) {}
    }

    fn messages(title: &str, list: Vec<ChatMessage>) -> PageReport {
        PageReport {
            open_title: Some(title.into()),
            messages: list,
            ..PageReport::default()
        }
    }

    fn revealed(els: Vec<PageElement>) -> PageReport {
        PageReport {
            elements: els,
            ..PageReport::default()
        }
    }

    fn own_note() -> ChatMessage {
        msg("a1", "audio", Some("right"), Some("row1"))
    }

    fn page_with(after: Vec<ChatMessage>, dialog: Vec<PageElement>) -> Page {
        let p = Page::default();
        p.on("messages", messages("Alice", vec![own_note()]));
        p.on("messages", messages("Alice", after));
        p.on("revealed", revealed(vec![el("menu1", "Message menu")]));
        p.on(
            "revealed",
            revealed(vec![el("i1", "Reply"), el("i2", "Remove")]),
        );
        p.on("revealed", revealed(dialog));
        p
    }

    #[tokio::test]
    async fn the_gestures_delete_for_everyone_and_check_it_went() {
        let p = page_with(
            vec![msg("gone", "text", Some("right"), Some("row9"))],
            vec![
                el("d1", "Remove for me"),
                el("d2", "Remove for everyone"),
                el("d3", "Cancel"),
            ],
        );
        let consent = Consent::from_card_gesture();
        let r = delete_on_page(
            &p,
            &gestures(),
            &OwnReader::new(None),
            "Alice",
            &own_note(),
            Kind::VoiceMessage,
            &consent,
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(r, Ok(Deleted::Verified));
        assert_eq!(
            p.calls(),
            [
                "messages",
                "hover row1",
                "revealed",
                "click menu1",
                "revealed",
                "click i2",
                "revealed",
                "click d2",
                "messages"
            ]
        );
    }

    #[tokio::test]
    async fn without_a_deletion_for_everyone_the_confirmation_is_closed() {
        let p = page_with(
            vec![own_note()],
            vec![el("d1", "Remove for me"), el("d3", "Cancel")],
        );
        let consent = Consent::from_card_gesture();
        let r = delete_on_page(
            &p,
            &gestures(),
            &OwnReader::new(None),
            "Alice",
            &own_note(),
            Kind::VoiceMessage,
            &consent,
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(r, Err(NotDeleted::NoEveryone));
        let calls = p.calls();
        assert_eq!(calls.last().map(String::as_str), Some("click d3"));
        assert!(!calls.iter().any(|c| c == "click d1"), "{calls:?}");
    }

    #[tokio::test]
    async fn another_discussion_or_message_brings_the_card_back() {
        let consent = Consent::from_card_gesture();
        let stop = CancellationToken::new();
        // Another discussion open since the card.
        let p = Page::default();
        p.on("messages", messages("Bob", vec![own_note()]));
        let r = delete_on_page(
            &p,
            &gestures(),
            &OwnReader::new(None),
            "Alice",
            &own_note(),
            Kind::Any,
            &consent,
            &stop,
        )
        .await;
        assert!(
            matches!(&r, Err(NotDeleted::Changed(Some(b))) if b.0 == "Bob"),
            "{r:?}"
        );
        // A newer message of the user's is now the last one.
        let p = Page::default();
        let newer = msg("a2", "audio", Some("right"), Some("row2"));
        p.on("messages", messages("Alice", vec![own_note(), newer]));
        let r = delete_on_page(
            &p,
            &gestures(),
            &OwnReader::new(None),
            "Alice",
            &own_note(),
            Kind::VoiceMessage,
            &consent,
            &stop,
        )
        .await;
        assert!(
            matches!(&r, Err(NotDeleted::Changed(Some(b))) if b.1.key == "a2"),
            "{r:?}"
        );
        assert_eq!(p.calls(), ["messages"], "no gesture");
    }

    #[tokio::test]
    async fn a_stop_deletes_nothing() {
        let p = page_with(
            vec![own_note()],
            vec![el("d2", "Remove for everyone"), el("d3", "Cancel")],
        );
        let stop = CancellationToken::new();
        stop.cancel();
        let consent = Consent::from_card_gesture();
        let r = delete_on_page(
            &p,
            &gestures(),
            &OwnReader::new(None),
            "Alice",
            &own_note(),
            Kind::VoiceMessage,
            &consent,
            &stop,
        )
        .await;
        assert_eq!(r, Err(NotDeleted::Stopped));
        assert!(!p.calls().iter().any(|c| c.starts_with("click")));
    }

    #[test]
    fn the_request_is_read_in_code() {
        let fr = Lang::French;
        let en = Lang::English;
        for (lang, said, want) in [
            (fr, "supprime le dernier vocal", Some(Kind::VoiceMessage)),
            (
                fr,
                "Supprime le dernier message vocal que j'ai envoyé.",
                Some(Kind::VoiceMessage),
            ),
            (fr, "efface le dernier message", Some(Kind::Any)),
            (
                en,
                "delete the last voice message",
                Some(Kind::VoiceMessage),
            ),
            (en, "delete the last message I sent", Some(Kind::Any)),
            // The app's own generated audio, a voice, nothing of the kind.
            (fr, "supprime le dernier audio généré", None),
            (en, "delete the last generated voice message", None),
            (fr, "supprime la voix d'Alice", None),
            (en, "delete the voice Alice", None),
            (fr, "envoie le dernier message vocal à Bob", None),
            (en, "what was the last message", None),
        ] {
            assert_eq!(read_request(lang, said), want, "{said}");
        }
    }
}
