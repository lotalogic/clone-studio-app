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

//! `which_kind`: a request that may mean several kinds of thing ("show the
//! list of AIs": the assistant's brains, the voice models, the speech
//! recognition models) is asked on a closed step built from the candidate
//! capabilities the interpreter returned (`docs/interpreter.md`, its
//! `unclear` decision with candidates, each checked like a start). The
//! option chosen, by a click, its label or an ordinal, starts that
//! capability with its arguments (a hand-over). Each option's label is the
//! language files' line for that capability and its arguments
//! (`which_kind.toml`, table `capability`); a candidate without one is left
//! out, and fewer than two left is no question.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `which-kind` | choice: `k-<n>` (a candidate), `close` | done (a hand-over to the candidate), done |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};

use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};

pub const NAME: &str = "which_kind";
/// Candidates shown at most.
pub const MAX: usize = 4;

pub struct Def;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::which_kind::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::which_kind::ARGS)
    }
    /// Only the app asks it (from the interpreter's decision).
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
        let lang = ctx.lang;
        let mut kinds = Vec::new();
        for c in args
            .get("candidates")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(workflow) = c.get("workflow").and_then(Value::as_str) else {
                continue;
            };
            let args = c
                .get("args")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let Some(label) = label(lang, workflow, &args) else {
                log::info!("which kind: no line for a candidate of {workflow}; left out");
                continue;
            };
            if kinds.iter().any(|k: &Kind| k.label == label) {
                continue;
            }
            kinds.push(Kind {
                workflow: workflow.to_string(),
                args,
                label,
            });
            if kinds.len() >= MAX {
                break;
            }
        }
        if kinds.len() < 2 {
            return Err(mt!(workflows::which_kind::ARGS));
        }
        Ok(Box::new(Ask { lang, kinds }))
    }
}

/// The key of a candidate's line: its capability, then its arguments'
/// values in key order ("models_list" + family "speech_to_text").
pub fn label_key(workflow: &str, args: &Map<String, Value>) -> String {
    let mut key = workflow.to_string();
    let mut keys: Vec<&String> = args.keys().collect();
    keys.sort();
    for k in keys {
        match &args[k] {
            Value::String(s) => {
                key.push('_');
                key.push_str(s);
            }
            Value::Bool(true) => {
                key.push('_');
                key.push_str(k);
            }
            _ => {}
        }
    }
    key
}

/// The user's line for a candidate, if the language files have one.
pub fn label(lang: Lang, workflow: &str, args: &Map<String, Value>) -> Option<String> {
    cs_lang::keyed_text(lang, "which_kind.capability", &label_key(workflow, args))
}

struct Kind {
    workflow: String,
    args: Map<String, Value>,
    label: String,
}

struct Ask {
    lang: Lang,
    kinds: Vec<Kind>,
}

#[async_trait]
impl Workflow for Ask {
    fn step(&self) -> Step {
        let lang = self.lang;
        let mut options: Vec<Opt> = self
            .kinds
            .iter()
            .enumerate()
            .map(|(i, k)| Opt::new(&format!("k-{i}"), k.label.clone()))
            .collect();
        options.push(Opt::new("close", tr!(lang, which_kind::CLOSE)).icon("close"));
        let mut s = Step::new(
            "which-kind",
            tr!(lang, which_kind::TITLE),
            tr!(lang, which_kind::SAY),
            Expect::Choice { options },
        );
        s.can_back = false;
        // Its own Close is the one way out: no generic Cancel beside it.
        s.can_cancel = false;
        s
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        let Input::Choice(c) = input else {
            return Err(tr!(lang, which_kind::SAY));
        };
        if c == "close" {
            return Ok(Next::Done(json!({"closed": true})));
        }
        let k = c
            .strip_prefix("k-")
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| self.kinds.get(n))
            .ok_or_else(|| tr!(lang, which_kind::SAY))?;
        log::info!("which kind: {} chosen", k.workflow);
        Ok(Next::Done(json!({
            "chosen": k.workflow,
            "private": {"start": {"workflow": k.workflow, "args": k.args}},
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
        json!({
            "candidates": self.kinds.iter().map(|k| json!({"workflow": k.workflow, "args": k.args})).collect::<Vec<_>>(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_candidate_has_its_line_or_is_left_out() {
        let fr = Lang::French;
        let mut a = Map::new();
        assert!(label(fr, "choose_brain", &a).is_some_and(|l| l.contains("intelligence")));
        a.insert("family".into(), json!("speech_to_text"));
        assert_eq!(label_key("models_list", &a), "models_list_speech_to_text");
        assert!(label(fr, "models_list", &a).is_some_and(|l| l.contains("reconnaissance")));
        assert!(label(fr, "clone_voice", &Map::new()).is_none());
    }
}
