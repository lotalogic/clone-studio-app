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

//! `history`: the session's recent actions ([`super::history`]), newest
//! first, each with a generic description, when, and how it ended; a place
//! among them (the chosen files, the generated audio, the editor) is shown
//! again on a click. Started by [`super::Workflows::show_history`], which
//! gives the actions as arguments; not itself an action of the history.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `history` | choice: `h-<n>` (a place shown again), `close` | done (a hand-over to the place), done |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr, trn};
use serde_json::{Map, Value, json};

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};

pub const NAME: &str = "history";
/// Actions listed at most.
pub const SHOWN: usize = 20;

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::history::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::history::ARGS)
    }
    fn recorded(&self) -> bool {
        false
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let actions = args
            .get("actions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(Box::new(List {
            lang: ctx.lang,
            actions,
        }))
    }
}

struct List {
    lang: Lang,
    actions: Vec<Value>,
}

/// "il y a 3 minutes", "à l'instant".
fn ago(lang: Lang, secs: u64) -> String {
    match secs / 60 {
        0 => tr!(lang, history::JUST_NOW),
        m => trn!(lang, history::MINUTES_AGO, m),
    }
}

fn outcome(lang: Lang, key: &str) -> String {
    match key {
        "done" => tr!(lang, history::DONE),
        "cancelled" => tr!(lang, history::CANCELLED),
        "failed" => tr!(lang, history::FAILED),
        _ => tr!(lang, history::OPEN),
    }
}

#[async_trait]
impl Workflow for List {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut options: Vec<Opt> = self
            .actions
            .iter()
            .filter_map(|a| {
                let n = a["n"].as_u64()?;
                let mut line = Vec::new();
                if let Some(s) = a["summary"].as_str() {
                    line.push(s.to_string());
                }
                line.push(ago(lang, a["ago_secs"].as_u64().unwrap_or(0)));
                line.push(outcome(lang, a["outcome"].as_str().unwrap_or("open")));
                let o = Opt::new(
                    &format!("h-{n}"),
                    a["title"].as_str().unwrap_or_default().to_string(),
                )
                .icon("clock")
                .describe(line.join(" · "));
                Some(if a["place"].is_object() {
                    o
                } else {
                    o.disabled(tr!(lang, history::NOT_RESTORABLE))
                })
            })
            .collect();
        options.push(Opt::new("close", tr!(lang, history::CLOSE)).icon("close"));
        let say = if self.actions.is_empty() {
            tr!(lang, history::EMPTY)
        } else {
            tr!(lang, history::PROMPT)
        };
        let mut s = Step::new(
            NAME,
            tr!(lang, history::TITLE),
            say,
            Expect::Choice { options },
        );
        s.can_back = false;
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        let Input::Choice(c) = input else {
            return Err(tr!(lang, history::PROMPT));
        };
        if c == "close" {
            return Ok(Next::Done(json!({"closed": true})));
        }
        let place = c
            .strip_prefix("h-")
            .and_then(|n| n.parse::<u64>().ok())
            .and_then(|n| self.actions.iter().find(|a| a["n"].as_u64() == Some(n)))
            .map(|a| a["place"].clone())
            .filter(Value::is_object)
            .ok_or_else(|| tr!(lang, history::NOT_RESTORABLE))?;
        // The place, started as a new action; the workflow and its
        // arguments stay with the host (never shown to the model).
        Ok(Next::Done(json!({
            "reopened": place["workflow"],
            "private": {"start": {"workflow": place["workflow"], "args": place["args"]}},
        })))
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}

    fn slots(&self) -> Value {
        // Counts and action keys only.
        json!({
            "count": self.actions.len(),
            "actions": self.actions.iter().map(|a| json!({"workflow": a["workflow"], "outcome": a["outcome"]})).collect::<Vec<_>>(),
        })
    }
}
