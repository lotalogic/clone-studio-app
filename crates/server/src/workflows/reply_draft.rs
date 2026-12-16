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

//! `reply_draft`: started by the discussion watcher once the stage is free
//! whenever a new incoming message (text or transcribed voice note) arrives
//! in the watched discussion.
//!
//! Displays what was received (marking voice-note transcriptions clearly) and
//! the assistant's drafted reply inside an editable dictation text field
//! (`Step::dictation = true`, so the user can edit by typing or by voice:
//! append, "clear", "replace with ...").
//!
//! Actions:
//! - **Send as a voice message** (form submit): hands over via `private.start`
//!   to `send_voice_message` with the edited reply text, chosen voice,
//!   recipient and site. `send_voice_message`'s trusted `confirm` click stays
//!   the ONLY approval that sends anything.
//! - **Don't reply** (`act-skip`): closes the draft without sending; the
//!   watcher continues running.
//! - **Stop watching** (`act-stop-watching`): stops the watcher and closes
//!   the draft.

use std::sync::Arc;

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};

use super::{Ctx, Expect, Field, Input, Next, Step, Workflow, WorkflowDef};
use crate::discussion_watch::{
    AUTO_DURATION_DEFAULT_MINS, AUTO_REPLIES_DEFAULT, AutoReplyGrant, IncomingKind,
    MAX_MESSAGE_CHARS, WatchHost, WatchSpec, apply_bound_action, auto_confirm_step,
};
use crate::stage::protocol::Node;
use crate::workflows::voice_message::MAX_TEXT_CHARS;

pub const NAME: &str = "reply_draft";

pub struct Def {
    pub watch: Arc<dyn WatchHost>,
}

fn str_arg(args: &Map<String, Value>, k: &str, max_chars: usize) -> String {
    args.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .chars()
        .take(max_chars)
        .collect()
}

#[async_trait]
impl WorkflowDef for Def {
    /// Started by the discussion watcher only; never requested by the user or model.
    fn requested_by_user(&self) -> bool {
        false
    }
    fn recorded(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::reply_draft::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::reply_draft::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let discussion = str_arg(args, "discussion", 120);
        let site = str_arg(args, "site", 120);
        let voice_id = str_arg(args, "voice_id", 120);
        let voice_name = str_arg(args, "voice_name", 120);
        let context = str_arg(args, "context", 600);
        let kind = IncomingKind::parse(
            args.get("received_kind")
                .and_then(Value::as_str)
                .unwrap_or("text"),
        );
        let received = str_arg(args, "received", MAX_MESSAGE_CHARS);
        let draft = str_arg(args, "draft", MAX_TEXT_CHARS);
        let draft_failed = args
            .get("draft_failed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(Box::new(Run {
            watch: self.watch.clone(),
            lang: ctx.lang,
            discussion,
            site,
            voice_id,
            voice_name,
            context,
            kind,
            received,
            draft,
            draft_failed,
            at: At::Draft,
            duration_mins: AUTO_DURATION_DEFAULT_MINS,
            max_replies: AUTO_REPLIES_DEFAULT,
            notice: None,
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Draft,
    AutoConfirm,
}

struct Run {
    watch: Arc<dyn WatchHost>,
    lang: Lang,
    discussion: String,
    site: String,
    voice_id: String,
    voice_name: String,
    context: String,
    kind: IncomingKind,
    received: String,
    draft: String,
    draft_failed: bool,
    at: At,
    duration_mins: u32,
    max_replies: u32,
    notice: Option<String>,
}

impl Run {
    fn spoken_prompt(&self) -> String {
        let lang = self.lang;
        let name = self.discussion.as_str();
        let has_draft = !self.draft.trim().is_empty();
        match (self.kind, has_draft) {
            (IncomingKind::Text, true) => tr!(
                lang,
                watch_discussion::reply::SAY_TEXT,
                name = name,
                received = self.received,
                draft = self.draft
            ),
            (IncomingKind::Text, false) => tr!(
                lang,
                watch_discussion::reply::SAY_TEXT_NO_DRAFT,
                name = name,
                received = self.received
            ),
            (IncomingKind::VoiceNote, true) => tr!(
                lang,
                watch_discussion::reply::SAY_VOICE,
                name = name,
                received = self.received,
                draft = self.draft
            ),
            (IncomingKind::VoiceNote, false) => tr!(
                lang,
                watch_discussion::reply::SAY_VOICE_NO_DRAFT,
                name = name,
                received = self.received
            ),
            (IncomingKind::VoiceNoteUnreadable, _) => tr!(
                lang,
                watch_discussion::reply::SAY_VOICE_UNREADABLE,
                name = name
            ),
        }
    }
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        if self.at == At::AutoConfirm {
            return auto_confirm_step(
                "rd-auto-confirm",
                lang,
                &self.discussion,
                &self.site,
                &self.voice_name,
                &self.context,
                self.duration_mins,
                self.max_replies,
                self.notice.clone(),
            );
        }
        let title = tr!(lang, watch_discussion::reply::TITLE, name = self.discussion);
        let say = self.spoken_prompt();
        let field = Field::text("reply", tr!(lang, watch_discussion::reply::FIELD_LABEL))
            .value(self.draft.clone());
        let mut s = Step::new(
            "rd-draft",
            title,
            say,
            Expect::Form {
                fields: vec![field],
                submit: tr!(lang, watch_discussion::reply::SEND_VOICE),
            },
        );
        s.can_back = false;
        s.can_cancel = false;
        s.uses_page = true;
        s.dictation = true;
        s.notice = self.notice.clone().or_else(|| {
            self.draft_failed
                .then(|| tr!(lang, watch_discussion::reply::DRAFT_FAILED))
        });

        let heading = match self.kind {
            IncomingKind::Text => tr!(lang, watch_discussion::reply::RECEIVED_TEXT),
            IncomingKind::VoiceNote => tr!(lang, watch_discussion::reply::RECEIVED_VOICE),
            IncomingKind::VoiceNoteUnreadable => {
                tr!(lang, watch_discussion::reply::RECEIVED_VOICE_UNREADABLE)
            }
        };
        let mut card = Node::trusted("rd-received-card", "card").prop("title", heading);
        if !self.received.is_empty() {
            card = card.child(
                Node::trusted("rd-received-text", "text").prop("text", self.received.clone()),
            );
        }
        s.body.push(card);
        if !self.voice_name.is_empty() {
            s.body.push(
                Node::trusted("rd-voice", "text")
                    .prop(
                        "text",
                        tr!(
                            lang,
                            watch_discussion::reply::VOICE_LINE,
                            voice = self.voice_name
                        ),
                    )
                    .prop("tone", "muted")
                    .prop("size", "sm"),
            );
        }
        s.after.push(
            Node::trusted("rd-actions", "stack")
                .prop("direction", "row")
                .prop("gap", "sm")
                .child(
                    Node::trusted("act-auto", "button")
                        .prop(
                            "label",
                            tr!(lang, watch_discussion::auto::ENABLE_FROM_DRAFT),
                        )
                        .prop("tone", "secondary"),
                )
                .child(
                    Node::trusted("act-skip", "button")
                        .prop("label", tr!(lang, watch_discussion::reply::SKIP))
                        .prop("tone", "secondary"),
                )
                .child(
                    Node::trusted("act-stop-watching", "button")
                        .prop("label", tr!(lang, watch_discussion::reply::STOP_WATCHING))
                        .prop("tone", "secondary"),
                ),
        );
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (At::Draft, Input::Form(m)) => {
                let text = m
                    .get("reply")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| self.draft.trim());
                let text: String = text.chars().take(MAX_TEXT_CHARS).collect();
                if text.is_empty() {
                    return Err(tr!(lang, watch_discussion::reply::EMPTY_REPLY));
                }
                self.draft = text.clone();
                let mut hand = Map::new();
                hand.insert("text".into(), text.into());
                if !self.voice_id.is_empty() {
                    hand.insert("voice".into(), self.voice_id.clone().into());
                }
                if !self.discussion.is_empty() {
                    hand.insert("to".into(), self.discussion.clone().into());
                }
                if !self.site.is_empty() {
                    hand.insert("site".into(), self.site.clone().into());
                }
                // Hands over to send_voice_message so its trusted confirm click
                // stays the sole approval; nothing is sent here.
                Ok(Next::Done(json!({
                    "action": "send",
                    "private": {
                        "start": {
                            "workflow": "send_voice_message",
                            "args": hand,
                        }
                    }
                })))
            }
            (At::Draft, Input::Action(a)) if a == "auto" => {
                self.at = At::AutoConfirm;
                Ok(Next::Show)
            }
            (At::Draft, Input::Action(a)) if a == "skip" => Ok(Next::Done(json!({
                "action": "skip",
                "say": tr!(lang, watch_discussion::reply::SKIPPED),
            }))),
            (At::Draft, Input::Action(a)) if a == "stop-watching" => {
                self.watch.stop_watch().await;
                Ok(Next::Done(json!({
                    "action": "stop",
                    "say": tr!(lang, watch_discussion::STOPPED),
                })))
            }
            (At::AutoConfirm, Input::Action(a))
                if apply_bound_action(&a, &mut self.duration_mins, &mut self.max_replies) =>
            {
                Ok(Next::Show)
            }
            (At::AutoConfirm, Input::Action(a)) if a == "decline" => {
                self.at = At::Draft;
                Ok(Next::Show)
            }
            (At::AutoConfirm, Input::Confirm(Some(consent))) => {
                let spec = WatchSpec {
                    site: self.site.clone(),
                    discussion: self.discussion.clone(),
                    voice_id: self.voice_id.clone(),
                    voice_name: self.voice_name.clone(),
                    context: self.context.clone(),
                    lang,
                };
                let grant =
                    AutoReplyGrant::from_consent(consent, self.duration_mins, self.max_replies);
                self.watch
                    .enable_auto_reply(spec, grant)
                    .await
                    .map_err(|e| e.shown(lang))?;
                Ok(Next::Done(json!({
                    "action": "auto",
                    "say": tr!(lang, watch_discussion::auto::STARTED),
                })))
            }
            (At::AutoConfirm, Input::Confirm(None)) => Err(tr!(lang, watch_discussion::auto::TICK)),
            (At::AutoConfirm, _) => Err(tr!(lang, watch_discussion::auto::CONFIRM_SAY)),
            (At::Draft, _) => Err(tr!(lang, watch_discussion::reply::EMPTY_REPLY)),
        }
    }

    fn back(&mut self) -> bool {
        false
    }

    fn uses_page(&self) -> bool {
        true
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    fn slots(&self) -> Value {
        // Never the discussion name, received message, or draft reply text.
        json!({
            "kind": self.kind.as_str(),
            "has_draft": !self.draft.is_empty(),
        })
    }
}
