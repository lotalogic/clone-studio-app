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

//! A validated decision carried out through the entry points a click or a
//! code-matched utterance uses (`docs/interpreter.md`, "Execution"):
//! `Workflows::start_for` for the user's own request, the click's input of
//! an action (`press_spoken`), the workflow's slots (`fill_spoken`). App
//! commands that are not workflows go back to the host, which runs them
//! with the executor the matched command uses. Anything else falls back to
//! today's path.

use cs_server::workflows::{Origin, Outcome, Workflows};
use serde_json::{Map, Value};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::{Backend, Context, Decision, Flags, ModelEntity, Run, SiteEntity, VoiceEntity, run};

/// What became of an interpreted utterance.
#[derive(Debug)]
pub enum Executed {
    /// A workflow moved: its outcome (the host says `say`).
    Workflow(Outcome),
    /// An app command for the host's executor.
    Command {
        name: String,
        args: Map<String, Value>,
    },
    /// Today's path takes the utterance (the reason, for the log).
    Fallback(&'static str),
}

impl Executed {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Workflow(_) => "executed",
            Self::Command { .. } => "command",
            Self::Fallback(why) => why,
        }
    }
}

/// Carries out `d` on the workflows; the user's `utterance` is the request
/// a start's parameters read.
pub async fn execute(d: &Decision, wf: &Workflows, utterance: &str) -> Executed {
    // A decision that moves a workflow: the utterance is recorded first as
    // the request's words, as the brain's turn records one (the pending
    // request, the clone task, the said-by-user guard), so the start reads
    // the person named, the values said, exactly as a code-matched or a
    // brain's start would.
    let acts = match d {
        Decision::Start { .. } | Decision::Press { .. } | Decision::Answer { .. } => true,
        Decision::Unclear { candidates, .. } => candidates.len() >= 2,
        Decision::Command { .. } | Decision::Chat => false,
    };
    if acts {
        wf.record_request(utterance);
    }
    let done = execute_recorded(d, wf, utterance).await;
    if !matches!(done, Executed::Fallback(_)) {
        wf.request_done();
    }
    done
}

async fn execute_recorded(d: &Decision, wf: &Workflows, utterance: &str) -> Executed {
    match d {
        // A start for a request whose words ask for another intent (read in
        // code) is the model misreading it: today's path reads it instead.
        Decision::Start { workflow, .. } if !wf.serves_request(workflow, utterance) => {
            log::info!(
                "interpreter: start of {workflow} refused (the request asks another intent)"
            );
            Executed::Fallback("wrong-intent")
        }
        Decision::Start { workflow, args } => {
            match wf.start_for(workflow, args, Origin::Voice, utterance).await {
                Ok(o) => Executed::Workflow(o),
                Err(e) => {
                    log::info!("interpreter: start of {workflow} refused ({:?})", e.code);
                    Executed::Fallback("start-refused")
                }
            }
        }
        Decision::Press { action } => match wf.press_spoken(action).await {
            Some(o) => Executed::Workflow(o),
            None => Executed::Fallback("no-such-action"),
        },
        Decision::Answer { values } => match wf.fill_spoken(values).await {
            Some(o) => Executed::Workflow(o),
            None => Executed::Fallback("no-values-taken"),
        },
        Decision::Command { name, args } => Executed::Command {
            name: name.clone(),
            args: args.clone(),
        },
        // On a dictation field, words the interpreter judged no request
        // (a clone word in a name, "a test of Clone Studio") are the
        // message: dictated, as the instant core dictates.
        Decision::Chat => match wf.dictate_spoken(utterance).await {
            Some(o) => Executed::Workflow(o),
            None => Executed::Fallback("chat"),
        },
        // Which kind: the host's own step asks the user to choose among
        // the candidates (`which_kind`), then the one chosen starts.
        Decision::Unclear {
            question,
            candidates,
        } if candidates.len() >= 2 => {
            let list: Vec<Value> = candidates
                .iter()
                .map(|c| serde_json::json!({"workflow": c.workflow, "args": c.args}))
                .collect();
            let mut args = Map::new();
            args.insert("candidates".into(), Value::Array(list));
            args.insert("question".into(), Value::from(question.clone()));
            match wf
                .start_for(
                    cs_server::workflows::which_kind::NAME,
                    &args,
                    Origin::Voice,
                    utterance,
                )
                .await
            {
                Ok(o) => Executed::Workflow(o),
                Err(e) => {
                    log::info!(
                        "interpreter: the kind question was not shown ({:?})",
                        e.code
                    );
                    Executed::Fallback("unclear")
                }
            }
        }
        Decision::Unclear { .. } => Executed::Fallback("unclear"),
    }
}

/// What the host adds to the workflows' view.
#[derive(Debug, Clone, Default)]
pub struct HostFacts {
    pub language: String,
    pub voices: Vec<VoiceEntity>,
    pub voice_models: Vec<ModelEntity>,
    pub stt_models: Vec<ModelEntity>,
    pub sites: Vec<SiteEntity>,
    /// `playing` or `paused`.
    pub playback: Option<String>,
    pub recent: Vec<String>,
}

/// The context of an utterance: the workflows' view
/// (`Workflows::interpreter_view`) and the host's facts.
pub async fn context(wf: &Workflows, facts: HostFacts) -> Context {
    let view = wf.interpreter_view().await;
    let capabilities = serde_json::from_value(view["capabilities"].clone()).unwrap_or_default();
    let step = serde_json::from_value(view["step"].clone()).ok();
    let mut flags: Flags = serde_json::from_value(view["flags"].clone()).unwrap_or_default();
    flags.playback = facts.playback;
    Context {
        language: facts.language,
        capabilities,
        commands: super::commands::declared(),
        step,
        voices: facts.voices,
        voice_models: facts.voice_models,
        stt_models: facts.stt_models,
        sites: facts.sites,
        flags,
        recent: facts.recent.into_iter().rev().take(2).rev().collect(),
    }
}

/// One interpreted utterance: interpreted under `deadline`, validated,
/// then carried out. The run is returned for the log.
pub async fn handle(
    backend: &dyn Backend,
    ctx: &Context,
    wf: &Workflows,
    utterance: &str,
    deadline: Duration,
    cancel: &CancellationToken,
) -> (Run, Executed) {
    let r = run(backend, ctx, utterance, deadline, cancel).await;
    let done = match &r.outcome {
        Ok(v) => execute(&v.decision, wf, utterance).await,
        Err(_) => Executed::Fallback("not-decided"),
    };
    (r, done)
}

/// The log line's fields as data (the developer driver's outcomes): the
/// same codes and ids, never the words.
pub fn log_fields(r: &Run, done: &Executed) -> Value {
    let mut v = serde_json::json!({
        "backend": r.backend,
        "ms": r.elapsed.as_millis() as u64,
        "outcome": done.code(),
    });
    match &r.outcome {
        Ok(ok) => {
            v["decision"] = ok.decision.kind().into();
            v["target"] = ok.decision.target().into();
            v["check"] = "valid".into();
            if !ok.dropped.is_empty() {
                v["dropped"] = ok.dropped.clone().into();
            }
        }
        Err(f) => v["check"] = f.code().into(),
    }
    v
}

/// The log line of an interpreted utterance: backend, time, decision kind,
/// its workflow / action / command, the validation outcome and what became
/// of it; never the words.
pub fn log_line(r: &Run, done: &Executed) -> String {
    let (kind, target, check) = match &r.outcome {
        Ok(v) => (
            v.decision.kind().to_string(),
            v.decision.target().to_string(),
            if v.dropped.is_empty() {
                "valid".to_string()
            } else {
                format!("valid, dropped {}", v.dropped.join(","))
            },
        ),
        Err(f) => ("-".into(), String::new(), f.code()),
    };
    format!(
        "interpreter: {} {} ms, {kind} {target}, {check}, {}",
        r.backend,
        r.elapsed.as_millis(),
        done.code()
    )
}
