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

//! `resume_work`: Clone Studio closed (a crash, a frozen window closed, the
//! app quit) while a resumable workflow was under way; at the next launch
//! the app offers to take it up again. A resumable workflow
//! ([`super::WorkflowDef::resumable`]) leaves a [`ResumePoint`] with the
//! host each time it settles on a step: its name and the values it had
//! gathered (its declared parameters, never a `user_only` one: a consent
//! is always given again). An end of the workflow (done, cancelled, timed
//! out) clears it; quitting the app does not. Resuming starts the workflow
//! again with those values, so the steps they answer are not asked again;
//! the work a step was doing (a separation, a download) starts over, as
//! its own rules allow (downloads resume their files).
//!
//! | step | expects | then |
//! |---|---|---|
//! | `resume` | choice: `resume`, `discard` | done (a hand-over to the workflow, its values as arguments), done |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};

pub const NAME: &str = "resume_work";

/// A point older than this is not offered: the user has moved on.
pub const MAX_AGE_SECS: u64 = 7 * 24 * 3600;

/// Where a resumable workflow stood, as the host keeps it on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResumePoint {
    pub workflow: String,
    /// Its values: start arguments for [`super::Workflows::start`].
    pub args: Map<String, Value>,
    /// Seconds since the Unix epoch when it was kept.
    pub at_secs: u64,
}

impl ResumePoint {
    /// Offered at launch: recent enough, and a workflow this app has.
    pub fn offerable(&self, now_secs: u64, names: &[&str]) -> bool {
        now_secs.saturating_sub(self.at_secs) <= MAX_AGE_SECS
            && names.contains(&self.workflow.as_str())
    }
}

/// The point of `workflow` with `args` (its start arguments) and `slots`
/// (the values it gathered since): the declared parameters only, never a
/// `user_only` one.
pub fn point(
    workflow: &str,
    params: &[super::params::Param],
    args: &Map<String, Value>,
    slots: &Value,
    at_secs: u64,
) -> ResumePoint {
    let mut kept = Map::new();
    let values = args.iter().chain(slots.as_object().into_iter().flatten());
    for (k, v) in values {
        let Some(p) = params.iter().find(|p| p.key == k && !p.user_only) else {
            continue;
        };
        let v = match v {
            Value::Null => continue,
            // A text parameter is given back as text ("12.5"), as it
            // would be said or typed.
            Value::Number(n) if p.ty == super::params::Ty::Text => Value::String(n.to_string()),
            v => v.clone(),
        };
        kept.insert(k.clone(), v);
    }
    ResumePoint {
        workflow: workflow.to_string(),
        args: kept,
        at_secs,
    }
}

/// The user's words for what was under way (`resume_work.toml`, table
/// `task`), by workflow; a generic line when it has none.
pub fn task_line(lang: Lang, workflow: &str) -> String {
    cs_lang::keyed_text(lang, "resume_work.task", workflow)
        .unwrap_or_else(|| tr!(lang, resume_work::SOME_TASK))
}

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::resume_work::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::resume_work::ARGS)
    }
    /// Only the app offers it, at launch.
    fn requested_by_user(&self) -> bool {
        false
    }
    fn recorded(&self) -> bool {
        false
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let workflow = args
            .get("workflow")
            .and_then(Value::as_str)
            .ok_or_else(|| mt!(workflows::resume_work::ARGS))?
            .to_string();
        let values = args
            .get("args")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Ok(Box::new(Offer {
            lang: ctx.lang,
            workflow,
            values,
        }))
    }
}

struct Offer {
    lang: Lang,
    workflow: String,
    values: Map<String, Value>,
}

#[async_trait]
impl Workflow for Offer {
    fn step(&self) -> Step {
        let lang = self.lang;
        let options = vec![
            Opt::new("resume", tr!(lang, resume_work::RESUME))
                .icon("play")
                .said(lang, cs_lang::lex::resume_work::RESUME),
            Opt::new("discard", tr!(lang, resume_work::DISCARD))
                .icon("close")
                .said(lang, cs_lang::lex::resume_work::DISCARD),
        ];
        let mut s = Step::new(
            "resume",
            tr!(lang, resume_work::TITLE),
            tr!(
                lang,
                resume_work::SAY,
                task = task_line(lang, &self.workflow)
            ),
            Expect::Choice { options },
        );
        s.can_back = false;
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        let Input::Choice(c) = input else {
            return Err(tr!(lang, resume_work::CHOOSE));
        };
        match c.as_str() {
            "resume" => {
                log::info!("resume work: {} taken up again", self.workflow);
                Ok(Next::Done(json!({
                    "resumed": self.workflow,
                    "private": {"start": {"workflow": self.workflow, "args": self.values}},
                })))
            }
            "discard" => {
                log::info!("resume work: {} left", self.workflow);
                Ok(Next::Done(json!({"discarded": true})))
            }
            _ => Err(tr!(lang, resume_work::CHOOSE)),
        }
    }

    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::params::{Param, Ty};

    #[test]
    fn a_point_keeps_declared_values_and_never_a_consent() {
        let params = [
            Param::new("url", Ty::Text, "iso-link"),
            Param::new("consent", Ty::Text, "consent").user_only(),
        ];
        let mut args = Map::new();
        args.insert("url".into(), json!("https://example.org/v"));
        args.insert("consent".into(), json!(true));
        args.insert("undeclared".into(), json!("x"));
        let slots = json!({"url": "https://example.org/w", "consent": true, "start": null});
        let p = point("isolate_voices", &params, &args, &slots, 100);
        assert_eq!(p.args.len(), 1, "{:?}", p.args);
        assert_eq!(
            p.args["url"], "https://example.org/w",
            "the latest value wins"
        );
        assert!(p.offerable(100 + MAX_AGE_SECS, &["isolate_voices"]));
        assert!(!p.offerable(101 + MAX_AGE_SECS, &["isolate_voices"]));
        assert!(!p.offerable(100, &["clone_voice"]));
    }

    #[test]
    fn every_language_names_the_resumable_tasks() {
        for lang in [Lang::French, Lang::English] {
            assert_ne!(
                task_line(lang, "isolate_voices"),
                tr!(lang, resume_work::SOME_TASK)
            );
        }
    }
}
