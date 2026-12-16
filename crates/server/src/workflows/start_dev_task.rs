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

//! `start_dev_task`: launches an asynchronous coding task in an isolated Git
//! worktree on an already-approved project repository and immediately frees
//! the voice assistant.

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;

use super::params::{Param, Source, Ty};
use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::dev_tasks::{DevTaskManager, StartTaskRequest, WorktreePolicy};
use crate::projects::{Project, ProjectStore};

pub const NAME: &str = "start_dev_task";

const PROVIDERS: &[(&str, &str)] = &[
    ("claude-cli", "Claude Code"),
    ("codex-cli", "Codex"),
    ("agy-cli", "Antigravity CLI"),
];

const PARAMS: &[Param] = &[
    Param::new("project", Ty::Project, "dev-project")
        .from(&[Source::Args, Source::Request])
        .said(),
    Param::new("goal", Ty::Goal, "dev-goal").from(&[Source::Args, Source::Request]),
    Param::new("provider", Ty::Choice, "dev-agent").from(&[Source::Args]),
];

pub struct Def {
    pub projects: ProjectStore,
    pub manager: Arc<DevTaskManager>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum At {
    Empty,
    Project,
    Goal,
    Agent,
    Launch,
}

struct Run {
    manager: Arc<DevTaskManager>,
    lang: Lang,
    projects: Vec<Project>,
    project: Option<Project>,
    goal: Option<String>,
    provider: Option<String>,
    resume: bool,
    at: At,
    notice: Option<String>,
}

impl Run {
    fn advance(&mut self) {
        if self.projects.is_empty() {
            self.at = At::Empty;
        } else if self.project.is_none() {
            self.at = At::Project;
        } else if self.goal.is_none() {
            self.at = At::Goal;
        } else if self.provider.is_none() {
            self.at = At::Agent;
        } else {
            self.at = At::Launch;
        }
    }
}

fn provider_label(id: &str) -> &str {
    PROVIDERS
        .iter()
        .find(|(k, _)| *k == id)
        .map(|(_, l)| *l)
        .unwrap_or(id)
}

fn match_provider(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("claude") {
        return Some("claude-cli".into());
    }
    if lower.contains("codex") || lower.contains("chatgpt") {
        return Some("codex-cli".into());
    }
    if lower.contains("agy") || lower.contains("antigravity") {
        return Some("agy-cli".into());
    }
    None
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, dev_tasks::START_TITLE);
        let mut s = match self.at {
            At::Empty => Step::new(
                "dev-no-repo",
                title,
                tr!(lang, dev_tasks::NO_REPO),
                Expect::Choice {
                    options: vec![Opt::new("close", tr!(lang, dev_tasks::CLOSE))],
                },
            ),
            At::Project => {
                let options = self
                    .projects
                    .iter()
                    .map(|p| Opt::new(&p.id, p.title.clone()).describe(provider_label(&p.provider)))
                    .collect();
                Step::new(
                    "dev-project",
                    title,
                    tr!(lang, dev_tasks::PICK_PROJECT),
                    Expect::Choice { options },
                )
            }
            At::Goal => Step::new(
                "dev-goal",
                title,
                tr!(lang, dev_tasks::ASK_GOAL),
                Expect::Text {
                    label: tr!(lang, dev_tasks::GOAL_FIELD),
                    value: self.goal.clone().unwrap_or_default(),
                },
            ),
            At::Agent => {
                let options = PROVIDERS
                    .iter()
                    .map(|(id, label)| Opt::new(id, *label))
                    .collect();
                Step::new(
                    "dev-agent",
                    title,
                    tr!(lang, dev_tasks::PICK_AGENT),
                    Expect::Choice { options },
                )
            }
            At::Launch => Step::new(
                "dev-launch",
                title,
                String::new(),
                Expect::Progress {
                    label: tr!(lang, dev_tasks::START_TITLE),
                },
            ),
        };
        s.notice = self.notice.clone();
        s
    }

    async fn answer(&mut self, _: &Ctx<'_>, input: Input) -> Result<Next, String> {
        self.notice = None;
        match (&self.at, input) {
            (At::Empty, _) => Ok(Next::Done(json!({ "status": "no_repository" }))),
            (At::Project, Input::Choice(id)) => {
                let found = self
                    .projects
                    .iter()
                    .find(|p| p.id == id)
                    .cloned()
                    .ok_or_else(|| mt!(workflows::run::ANSWER_FAILED))?;
                self.project = Some(found);
                self.advance();
                Ok(Next::Show)
            }
            (At::Goal, Input::Text(text)) => {
                let g = cs_lang::trim_heard(&text);
                if g.is_empty() {
                    return Err(mt!(workflows::run::ANSWER_TEXT));
                }
                self.goal = Some(g.to_owned());
                self.advance();
                Ok(Next::Show)
            }
            (At::Agent, Input::Choice(id)) => {
                let prov = match_provider(&id).unwrap_or(id);
                self.provider = Some(prov);
                self.advance();
                Ok(Next::Show)
            }
            _ => Err(mt!(workflows::run::ANSWER_FAILED)),
        }
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        let (Some(proj), Some(goal), Some(provider)) = (
            self.project.clone(),
            self.goal.clone(),
            self.provider.clone(),
        ) else {
            self.advance();
            return Next::Show;
        };
        let Some(folder) = proj.folder.clone() else {
            return Next::Done(json!({
                "status": "failed",
                "say": tr!(self.lang, dev_tasks::NO_REPO),
            }));
        };
        let title: String = goal.chars().take(48).collect();
        if self.resume
            && let Some(existing) = self
                .manager
                .resumable_task_for_project(&proj.id, &provider)
                .await
        {
            match self.manager.reply(&existing.id, goal.clone()).await {
                Ok(summary) => {
                    return Next::Done(json!({
                        "status": "resumed",
                        "taskId": summary.id,
                        "say": tr!(
                            self.lang,
                            dev_tasks::STARTED,
                            title = title,
                            provider = provider_label(&provider)
                        ),
                    }));
                }
                Err(crate::dev_tasks::DevTaskError::NoWorktree)
                | Err(crate::dev_tasks::DevTaskError::NotActive) => {}
                Err(e) => {
                    return Next::Done(json!({
                        "status": "failed",
                        "say": e.to_string(),
                    }));
                }
            }
        }
        let req = StartTaskRequest {
            project_id: proj.id.clone(),
            repo_path: PathBuf::from(folder),
            title: title.clone(),
            goal,
            provider: provider.clone(),
            model: (proj.provider == provider).then_some(proj.model).flatten(),
            policy: WorktreePolicy::Supervised,
            notify_channels: vec!["telegram".into(), "discord".into()],
        };
        match self.manager.start_task(req).await {
            Ok(task) => Next::Done(json!({
                "status": "started",
                "taskId": task.id,
                "say": tr!(
                    self.lang,
                    dev_tasks::STARTED,
                    title = title,
                    provider = provider_label(&provider)
                ),
            })),
            Err(e) => Next::Done(json!({
                "status": "failed",
                "say": e.to_string(),
            })),
        }
    }

    fn back(&mut self) -> bool {
        match self.at {
            At::Agent => {
                self.provider = None;
                self.at = At::Goal;
                true
            }
            At::Goal if self.projects.len() > 1 => {
                self.goal = None;
                self.at = At::Project;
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
        mt!(workflows::start_dev_task::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::start_dev_task::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let projects: Vec<Project> = self
            .projects
            .list()
            .await
            .into_iter()
            .filter(|p| p.folder.as_ref().is_some_and(|f| !f.trim().is_empty()))
            .collect();

        let requested_project = args
            .get("project")
            .and_then(Value::as_str)
            .map(cs_lang::trim_heard)
            .filter(|s| !s.is_empty());
        let project = if let Some(name) = requested_project {
            projects
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(name) || p.title.eq_ignore_ascii_case(name))
                .cloned()
        } else if projects.len() == 1 {
            Some(projects[0].clone())
        } else {
            None
        };

        let goal = args
            .get("goal")
            .and_then(Value::as_str)
            .map(cs_lang::trim_heard)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let provider = args
            .get("provider")
            .and_then(Value::as_str)
            .and_then(match_provider);
        let resume = args.get("resume").and_then(Value::as_bool).unwrap_or(false);

        let mut run = Run {
            manager: Arc::clone(&self.manager),
            lang: ctx.lang,
            projects,
            project,
            goal,
            provider,
            resume,
            at: At::Project,
            notice: None,
        };
        run.advance();
        Ok(Box::new(run))
    }
}
