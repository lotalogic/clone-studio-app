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

//! `dev_inbox`: voice + stage supervision of asynchronous development tasks.
//!
//! Tasks are listed in Inbox priority order (`NeedsInput` first, then `Done`,
//! then `Running`). Destructive or branch-mutating actions (`Merge` and
//! `Discard`) require an explicit `user_only` [`Expect::Confirm`] click.

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::sync::Arc;

use super::params::{Param, Source, Ty};
use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::dev_tasks::{
    DevTaskManager, DevTaskStatus, DevTaskSummary, InputKind, PermissionDecision, SettleAction,
};
use crate::stage::protocol::Node;

pub const NAME: &str = "dev_inbox";

const PARAMS: &[Param] = &[Param::new("task", Ty::Project, "inbox-list")
    .from(&[Source::Args, Source::Request])
    .said()];

pub struct Def {
    pub manager: Arc<DevTaskManager>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum At {
    Empty,
    List,
    Detail(String),
    Reply(String),
    ConfirmSettle {
        task_id: String,
        action: SettleAction,
    },
}

struct Run {
    manager: Arc<DevTaskManager>,
    lang: Lang,
    tasks: Vec<DevTaskSummary>,
    at: At,
    notice: Option<String>,
}

impl Run {
    fn find(&self, id: &str) -> Option<&DevTaskSummary> {
        self.tasks.iter().find(|t| t.id == id)
    }

    fn voice_hint(lang: Lang) -> Node {
        Node::trusted("voice-hint", "notice")
            .prop("tone", "danger")
            .prop("icon", "mic")
            .prop("text", tr!(lang, projects::VOICE_HINT))
    }

    fn low_quota_notice(&self, provider: Option<&str>) -> Option<Node> {
        let lang = self.lang;
        let quotas = self.manager.quotas().all();
        let low = match provider {
            Some(p) => quotas.get(p).filter(|q| q.low),
            None => quotas.values().find(|q| q.low),
        }?;
        let text = match low.min_remaining_pct {
            Some(pct) => tr!(
                lang,
                projects::QUOTA_LOW_WARNING,
                provider = low.provider,
                pct = pct.to_string()
            ),
            None => tr!(lang, projects::QUOTA_LOW_GENERIC, provider = low.provider),
        };
        Some(
            Node::trusted("quota-warning", "notice")
                .prop("tone", "warning")
                .prop("text", text),
        )
    }

    fn state_label(lang: Lang, status: &DevTaskStatus) -> String {
        match status {
            DevTaskStatus::Queued => tr!(lang, dev_tasks::STATE_QUEUED),
            DevTaskStatus::Running { .. } => tr!(lang, dev_tasks::STATE_RUNNING),
            DevTaskStatus::NeedsInput(_) => tr!(lang, dev_tasks::STATE_NEEDS_INPUT),
            DevTaskStatus::Done { .. } => tr!(lang, dev_tasks::STATE_DONE),
            DevTaskStatus::Failed { .. } => tr!(lang, dev_tasks::STATE_FAILED),
            DevTaskStatus::Settled { .. } => tr!(lang, dev_tasks::STATE_SETTLED),
        }
    }
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, dev_tasks::INBOX_TITLE);
        let mut s = match &self.at {
            At::Empty => {
                let mut s = Step::new(
                    "inbox-empty",
                    title,
                    tr!(lang, dev_tasks::EMPTY),
                    Expect::Choice {
                        options: vec![Opt::new("close", tr!(lang, dev_tasks::CLOSE))],
                    },
                );
                s.body.push(Self::voice_hint(lang));
                s
            }
            At::List => {
                let quotas = self.manager.quotas().all();
                let options = self
                    .tasks
                    .iter()
                    .map(|t| {
                        let mut desc =
                            format!("{} · {}", t.provider, Self::state_label(lang, &t.status));
                        if let Some(b) = &t.branch {
                            desc.push_str(&format!(" · {b}"));
                        }
                        if let Some(pct) = quotas.get(&t.provider).and_then(|q| q.min_remaining_pct)
                        {
                            desc.push_str(&format!(
                                " · {}",
                                tr!(lang, projects::QUOTA_LEFT, pct = pct.to_string())
                            ));
                        }
                        Opt::new(&t.id, t.title.clone()).describe(desc)
                    })
                    .collect();
                let mut s = Step::new(
                    "inbox-list",
                    title,
                    tr!(lang, dev_tasks::PICK_TASK),
                    Expect::Choice { options },
                );
                s.body.push(Self::voice_hint(lang));
                if let Some(warn) = self.low_quota_notice(None) {
                    s.body.push(warn);
                }
                s
            }
            At::Detail(id) => {
                let Some(task) = self.find(id) else {
                    return Step::new(
                        "inbox-empty",
                        title,
                        tr!(lang, dev_tasks::EMPTY),
                        Expect::Choice {
                            options: vec![Opt::new("close", tr!(lang, dev_tasks::CLOSE))],
                        },
                    );
                };
                let mut options = Vec::new();
                let prompt = match &task.status {
                    DevTaskStatus::NeedsInput(pending) => {
                        if matches!(pending.kind, InputKind::Permission { .. }) {
                            options.push(
                                Opt::new("allow", tr!(lang, dev_tasks::ALLOW_ONCE)).icon("check"),
                            );
                            options
                                .push(Opt::new("deny", tr!(lang, dev_tasks::DENY)).icon("close"));
                        }
                        options.push(Opt::new("reply", tr!(lang, dev_tasks::REPLY_ACTION)));
                        options.push(Opt::new("cancel", tr!(lang, dev_tasks::CANCEL_ACTION)));
                        pending.summary.clone()
                    }
                    DevTaskStatus::Done { summary, report } => {
                        options.push(
                            Opt::new("merge", tr!(lang, dev_tasks::MERGE_ACTION)).icon("check"),
                        );
                        options.push(Opt::new("reply", tr!(lang, dev_tasks::REPLY_ACTION)));
                        options.push(Opt::new("keep", tr!(lang, dev_tasks::KEEP_ACTION)));
                        options.push(Opt::new("discard", tr!(lang, dev_tasks::DISCARD_ACTION)));
                        let stats = report
                            .as_ref()
                            .map(|r| {
                                format!(
                                    " ({})",
                                    tr!(
                                        lang,
                                        dev_tasks::DIFF_STATS,
                                        commits = r.commits.len().to_string(),
                                        files = r.files_changed.len().to_string(),
                                        ins = r.insertions.to_string(),
                                        del = r.deletions.to_string()
                                    )
                                )
                            })
                            .unwrap_or_default();
                        if summary.is_empty() {
                            format!(
                                "{}{}",
                                tr!(
                                    lang,
                                    dev_tasks::STATUS_LINE,
                                    title = task.title,
                                    state = tr!(lang, dev_tasks::STATE_DONE)
                                ),
                                stats
                            )
                        } else {
                            format!("{summary}{stats}")
                        }
                    }
                    DevTaskStatus::Running { phase } => {
                        options.push(Opt::new("cancel", tr!(lang, dev_tasks::CANCEL_ACTION)));
                        tr!(
                            lang,
                            dev_tasks::STATUS_LINE,
                            title = task.title,
                            state = phase
                        )
                    }
                    DevTaskStatus::Queued => {
                        options.push(Opt::new("cancel", tr!(lang, dev_tasks::CANCEL_ACTION)));
                        tr!(
                            lang,
                            dev_tasks::STATUS_LINE,
                            title = task.title,
                            state = tr!(lang, dev_tasks::STATE_QUEUED)
                        )
                    }
                    DevTaskStatus::Failed { reason } => {
                        options.push(Opt::new("discard", tr!(lang, dev_tasks::DISCARD_ACTION)));
                        reason.clone()
                    }
                    DevTaskStatus::Settled { .. } => tr!(
                        lang,
                        dev_tasks::STATUS_LINE,
                        title = task.title,
                        state = tr!(lang, dev_tasks::STATE_SETTLED)
                    ),
                };
                options.push(Opt::new("close", tr!(lang, dev_tasks::CLOSE)));
                let mut s = Step::new(
                    "inbox-detail",
                    task.title.clone(),
                    prompt,
                    Expect::Choice { options },
                );
                if let Some(warn) = self.low_quota_notice(Some(&task.provider)) {
                    s.body.push(warn);
                }
                s
            }
            At::Reply(id) => {
                let name = self
                    .find(id)
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| title.clone());
                Step::new(
                    "inbox-reply",
                    name,
                    tr!(lang, dev_tasks::REPLY_PROMPT),
                    Expect::Text {
                        label: tr!(lang, dev_tasks::REPLY_FIELD),
                        value: String::new(),
                    },
                )
            }
            At::ConfirmSettle { task_id, action } => {
                let task_title = self
                    .find(task_id)
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| task_id.clone());
                let (check, confirm) = match action {
                    SettleAction::Merge => (
                        tr!(lang, dev_tasks::CONFIRM_MERGE, title = task_title),
                        tr!(lang, dev_tasks::MERGE_ACTION),
                    ),
                    _ => (
                        tr!(lang, dev_tasks::CONFIRM_DISCARD, title = task_title),
                        tr!(lang, dev_tasks::DISCARD_ACTION),
                    ),
                };
                Step::new(
                    "inbox-confirm-settle",
                    title,
                    check.clone(),
                    Expect::Confirm {
                        title: confirm.clone(),
                        check,
                        confirm,
                        cancel: tr!(lang, dev_tasks::BACK),
                        decline: true,
                        alt: None,
                    },
                )
            }
        };
        s.notice = self.notice.clone();
        s
    }

    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        self.notice = None;
        match (&self.at.clone(), input) {
            (At::Empty, _) => Ok(Next::Done(json!({ "status": "empty" }))),
            (At::List, Input::Choice(id)) => {
                if self.find(&id).is_some() {
                    self.at = At::Detail(id);
                    Ok(Next::Show)
                } else {
                    Err(mt!(workflows::run::ANSWER_FAILED))
                }
            }
            (At::Detail(id), Input::Choice(action)) => {
                let task = self
                    .find(id)
                    .cloned()
                    .ok_or_else(|| mt!(workflows::run::ANSWER_FAILED))?;
                match action.as_str() {
                    "close" => Ok(Next::Done(json!({ "status": "closed" }))),
                    "allow" | "deny" => {
                        let DevTaskStatus::NeedsInput(pending) = &task.status else {
                            return Err(mt!(workflows::run::ANSWER_FAILED));
                        };
                        let decision = if action == "allow" {
                            PermissionDecision::AllowOnce
                        } else {
                            PermissionDecision::Deny
                        };
                        self.manager
                            .answer_permission(&task.id, &pending.request_id, decision)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(Next::Done(json!({
                            "status": "answered",
                            "say": tr!(self.lang, dev_tasks::PERMISSION_SENT, title = task.title),
                        })))
                    }
                    "reply" => {
                        self.at = At::Reply(task.id);
                        Ok(Next::Show)
                    }
                    "cancel" => {
                        self.manager
                            .cancel(&task.id)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(Next::Done(json!({
                            "status": "cancelled",
                            "say": tr!(self.lang, dev_tasks::CANCELLED, title = task.title),
                        })))
                    }
                    "keep" => {
                        self.manager
                            .settle(&task.id, SettleAction::KeepBranch)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(Next::Done(json!({
                            "status": "kept_branch",
                            "say": tr!(self.lang, dev_tasks::KEPT_BRANCH, title = task.title),
                        })))
                    }
                    "merge" => {
                        self.at = At::ConfirmSettle {
                            task_id: task.id,
                            action: SettleAction::Merge,
                        };
                        Ok(Next::Show)
                    }
                    "discard" => {
                        self.at = At::ConfirmSettle {
                            task_id: task.id,
                            action: SettleAction::Discard,
                        };
                        Ok(Next::Show)
                    }
                    _ => Err(mt!(workflows::run::ANSWER_FAILED)),
                }
            }
            (At::Reply(id), Input::Text(text)) => {
                let task = self
                    .find(id)
                    .cloned()
                    .ok_or_else(|| mt!(workflows::run::ANSWER_FAILED))?;
                let trimmed = cs_lang::trim_heard(&text);
                if trimmed.is_empty() {
                    return Err(mt!(workflows::run::ANSWER_TEXT));
                }
                self.manager
                    .reply(&task.id, trimmed.to_owned())
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(Next::Done(json!({
                    "status": "replied",
                    "say": tr!(self.lang, dev_tasks::REPLY_SENT, title = task.title),
                })))
            }
            (At::ConfirmSettle { task_id, action }, Input::Confirm(Some(_consent))) => {
                let task = self
                    .find(task_id)
                    .cloned()
                    .ok_or_else(|| mt!(workflows::run::ANSWER_FAILED))?;
                self.manager
                    .settle(&task.id, *action)
                    .await
                    .map_err(|e| e.to_string())?;
                let say = match action {
                    SettleAction::Merge => tr!(self.lang, dev_tasks::MERGED, title = task.title),
                    _ => tr!(self.lang, dev_tasks::DISCARDED, title = task.title),
                };
                Ok(Next::Done(json!({ "status": "settled", "say": say })))
            }
            (At::ConfirmSettle { task_id, .. }, Input::Action(a)) if a == "decline" => {
                self.at = At::Detail(task_id.clone());
                Ok(Next::Show)
            }
            _ => Err(mt!(workflows::run::ANSWER_FAILED)),
        }
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        match &self.at {
            At::Detail(_) => {
                self.at = At::List;
                true
            }
            At::Reply(id) | At::ConfirmSettle { task_id: id, .. } => {
                self.at = At::Detail(id.clone());
                true
            }
            _ => false,
        }
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::dev_inbox::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::dev_inbox::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let tasks = self.manager.inbox().await;
        let requested = args
            .get("task")
            .and_then(Value::as_str)
            .map(cs_lang::trim_heard)
            .filter(|s| !s.is_empty());
        let at = if tasks.is_empty() {
            At::Empty
        } else if let Some(q) = requested
            && let Some(t) = tasks
                .iter()
                .find(|t| t.id.eq_ignore_ascii_case(q) || t.title.eq_ignore_ascii_case(q))
        {
            At::Detail(t.id.clone())
        } else {
            At::List
        };
        Ok(Box::new(Run {
            manager: Arc::clone(&self.manager),
            lang: ctx.lang,
            tasks,
            at,
            notice: None,
        }))
    }
}
