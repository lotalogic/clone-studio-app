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

//! `new_project`: "start a project: find me real-estate listings…",
//! "start a new project, I want you to optimise your code", or
//! "resume the real-estate project" / "I want to work on Clone Studio".
//!
//! A project named that already exists is resumed with its recorded brain and
//! vendor resume parameters; otherwise the app asks for the project's name
//! (and goal if none was said) in a pre-filled [`ConfirmField`] where the user
//! confirms by click or "yes" or corrects by typing or speaking, then asks
//! which ready brain to work with (showing non-interactive remaining quota
//! where available and warning when low). A project owns its choice. Its
//! coding tasks use the background worker and a separate Git worktree.
//!
//! | step | expects | then |
//! |---|---|---|
//! | `project-name` | form (`ConfirmField`): pre-filled project name, confirm or correct | `project-goal`, `project-brain`, or resume if existing |
//! | `project-goal` | form (`ConfirmField`): goal, when neither goal nor name was said at start | `project-brain` |
//! | `project-brain` | choice: the brains, the one in use first, with quota if known | progress, then done or `project-repository` |
//! | `project-repository` | choice: `settings` (opens the settings), `close` | done |

use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::params::{ConfirmField, ConfirmOutcome, Known, Param, Source, Ty};
use super::{Ctx, Expect, Input, ModelAnswer, Next, Opt, Step, Workflow, WorkflowDef};
use crate::brains::{self, BrainChoice, BrainsHost, BrainsReport, Target};
use crate::projects::{self, NewProject, Project, ProjectStore, ProjectWatch};
use crate::quota::QuotaSnapshot;
use crate::stage::protocol::Node;

pub const NAME: &str = "new_project";

const PARAMS: &[Param] = &[
    Param::new("name", Ty::Project, "project-name")
        .from(&[Source::Args, Source::Request])
        .said(),
    Param::new("goal", Ty::Goal, "project-goal").from(&[Source::Args, Source::Request]),
    // Messaging-project watch and outreach parameters: read in code from the
    // user's request by the declared-parameter resolver (never from a model's guess).
    Param::new("site", Ty::Site, "project-watch").from(&[Source::Request]),
    Param::new("person", Ty::Person, "project-watch").from(&[Source::Request]),
    Param::new("voice", Ty::Voice, "project-watch").from(&[Source::Request]),
    Param::new("auto_reply", Ty::AutoReply, "project-watch").from(&[Source::Request]),
    Param::new("outreach", Ty::Outreach, "project-watch").from(&[Source::Request]),
    Param::new("outreach_form", Ty::OutreachForm, "project-watch").from(&[Source::Request]),
    // Asked on its step: said or clicked there, never passed at the start.
    Param::new("brain", Ty::Choice, "project-brain")
        .required()
        .from(&[]),
];

/// What the workflow needs from the app.
#[async_trait]
pub trait ProjectsHost: Send + Sync + 'static {
    fn store(&self) -> &ProjectStore;
    /// The repository developer mode works in, when the user chose one.
    async fn developer_repository(&self) -> Option<PathBuf>;
    /// An isolated coding worker is registered for this provider.
    fn codes_with(&self, provider: &str) -> bool;
    /// Notify the window without touching the assistant conversation.
    async fn opened(&self, project: &Project);
    /// Opens the Projects screen (where the user attaches a repository to a project).
    fn open_projects(&self);
    /// Remaining quota snapshot for `provider`, when the vendor offers a
    /// reliable non-interactive query or a live run reported it.
    async fn quota(&self, _provider: &str) -> Option<QuotaSnapshot> {
        None
    }
}

pub struct Def {
    pub brains: Arc<dyn BrainsHost>,
    pub host: Arc<dyn ProjectsHost>,
}

#[derive(Debug, Clone, PartialEq)]
enum At {
    /// The request named a supported messaging site: offer to hand over to
    /// `watch_discussion` (with parameters read from the request) or continue
    /// as an intelligence project instead.
    WatchOffer,
    /// The request asks for an outreach campaign to a contacts file: create
    /// the project (never storing file paths or contacts) and hand over to
    /// `outreach` with the goal filled.
    Outreach,
    Name,
    Goal,
    Brain,
    /// Validating the chosen brain and creating the project.
    Create(BrainChoice),
    /// Reopening a project or restarting its watch.
    Resume(Box<Project>),
    /// Done, but coding needs the repository chosen in the settings.
    Repository(String),
}

struct Run {
    brains: Arc<dyn BrainsHost>,
    host: Arc<dyn ProjectsHost>,
    lang: Lang,
    name: Option<String>,
    goal: Option<String>,
    /// Supported messaging site host named in the request (`messaging_sites`).
    watch_site: Option<String>,
    /// Discussion / contact name parsed from the request (never stored on disk).
    watch_person: Option<String>,
    /// Voice name or id parsed from the request (`own` for the user's own voice).
    watch_voice: Option<String>,
    /// Whether the request asked for automatic replies (only preselects the
    /// automatic-reply path in `watch_discussion`, still requiring the trusted
    /// confirm click).
    watch_auto: bool,
    /// Outreach form parsed from the request (`voice` or `text`).
    outreach_form: Option<String>,
    name_field: ConfirmField,
    goal_field: ConfirmField,
    /// True when neither name nor goal was provided at start, so the goal is
    /// asked after the name.
    ask_goal: bool,
    /// A project on the app's own code (developer mode's repository).
    app: bool,
    /// The project being resumed whose brain is chosen again (its own was
    /// not ready): it takes the new one rather than a new project.
    existing: Option<Project>,
    report: BrainsReport,
    quotas: HashMap<String, QuotaSnapshot>,
    cards: super::choose_brain::Cards,
    brain_step: Step,
    at: At,
    notice: Option<String>,
}

fn compute_app(
    lang: Lang,
    existing: Option<&Project>,
    name: Option<&str>,
    goal: Option<&str>,
) -> bool {
    existing.is_some_and(|p| p.folder.is_some())
        || name.is_some_and(|n| projects::is_app(lang, n))
        || goal.is_some_and(|g| projects::goal_mentions_app(lang, g))
}

fn voice_hint_node(lang: Lang) -> Node {
    Node::trusted("voice-hint", "notice")
        .prop("tone", "danger")
        .prop("icon", "mic")
        .prop("text", tr!(lang, projects::VOICE_HINT))
}

fn quota_warning_line(lang: Lang, provider_name: &str, snap: &QuotaSnapshot) -> String {
    match snap.min_remaining_pct {
        Some(pct) => tr!(
            lang,
            projects::QUOTA_LOW_WARNING,
            provider = provider_name,
            pct = pct.to_string()
        ),
        None => tr!(lang, projects::QUOTA_LOW_GENERIC, provider = provider_name),
    }
}

impl Run {
    /// Reuse the intelligence list. Project eligibility applies equally to a
    /// visible row and to a model named while its provider is folded.
    fn cards(&mut self) {
        let lang = self.lang;
        let step = &mut self.brain_step;
        self.cards.draw(step, &self.report, lang, true);
        for row in &mut self.cards.rows {
            let Some(b) = self.report.get(&row.choice.provider) else {
                continue;
            };
            let model = row.choice.model.as_deref().and_then(|id| b.model(id));
            let why = if !b.ready() {
                Some(b.user_must.clone().unwrap_or_else(|| b.state.clone()))
            } else if self.app && !self.host.codes_with(&b.provider) {
                Some(tr!(lang, projects::NO_WORKER))
            } else if !self.host.codes_with(&b.provider) && !super::ask_brain::one_off(&b.provider)
            {
                Some(tr!(lang, projects::NO_WORKER))
            } else {
                model.and_then(|m| m.unavailable.clone())
            };
            let o = &mut row.opt;
            if let Some(reason) = why {
                if o.description.as_ref() == Some(&reason) {
                    o.description = None;
                }
                o.disabled = Some(reason);
            } else if let Some(pct) = self
                .quotas
                .get(&b.provider)
                .and_then(|q| q.min_remaining_pct)
            {
                let quota = tr!(lang, projects::QUOTA_LEFT, pct = pct.to_string());
                o.description = Some(match o.description.take() {
                    Some(desc) => format!("{desc} · {quota}"),
                    None => quota,
                });
            }
        }
        self.cards.sync_options(step);
        if !self.cards.rows.iter().any(|r| r.opt.disabled.is_none()) {
            self.notice = Some(tr!(lang, projects::NO_BRAIN));
        }
    }

    /// Warning notice on `project-brain` when any ready provider has low quota.
    fn low_quota_brain_notice(&self) -> Option<Node> {
        let shown = self.report.clone().current_first();
        for b in &shown.brains {
            if !b.ready() {
                continue;
            }
            if let Some(q) = self.quotas.get(&b.provider).filter(|q| q.low) {
                return Some(
                    Node::trusted("quota-warning", "notice")
                        .prop("tone", "warning")
                        .prop("text", quota_warning_line(self.lang, &b.name, q)),
                );
            }
        }
        None
    }

    fn pick(&mut self, id: &str) -> Result<Next, String> {
        let row = self
            .cards
            .rows
            .iter()
            .find(|r| r.opt.id == id && r.opt.disabled.is_none())
            .ok_or_else(|| mt!(workflows::new_project::CHOOSE))?;
        self.notice = None;
        self.at = At::Create(row.choice.clone());
        Ok(Next::Show)
    }

    /// The card a brain named in words stands for ("Codex", "Claude Code",
    /// "GPT 6 Luna"): the same matching as the brain chooser's.
    fn named(&self, text: &str) -> Option<String> {
        let Target::One(c) = brains::match_target(self.lang, text, &self.report)? else {
            return None;
        };
        self.cards
            .rows
            .iter()
            .find(|row| {
                row.choice.provider == c.provider
                    && (c.model.is_none() || row.choice.model == c.model)
                    && row.opt.disabled.is_none()
            })
            .map(|row| row.opt.id.clone())
    }

    /// Where the project stands once its brain is in place: the line said,
    /// any low-quota warning, and whether the repository must still be chosen.
    async fn ready(&mut self, p: &Project, provider_name: &str, created: bool) -> Next {
        let lang = self.lang;
        let model = p.model.clone().unwrap_or_default();
        let brain = brains::spoken_brain(lang, &p.provider, provider_name, &model);
        let first = if created {
            tr!(lang, projects::CREATED, title = p.title, brain = brain)
        } else {
            tr!(lang, projects::RESUMED, title = p.title, brain = brain)
        };
        let quota = match self.host.quota(&p.provider).await {
            Some(q) => Some(q),
            None => self.quotas.get(&p.provider).cloned(),
        };
        let quota_warn = quota
            .as_ref()
            .filter(|q| q.low)
            .map(|q| quota_warning_line(lang, provider_name, q));
        let start = session_start(self.host.as_ref(), p, !created);
        let then = if p.folder.is_some() && self.host.codes_with(&p.provider) {
            tr!(lang, projects::DEVELOPER_ON)
        } else if super::ask_brain::one_off(&p.provider) {
            tr!(lang, projects::DICTATE)
        } else if self.app && self.host.codes_with(&p.provider) {
            let mut msg = format!("{first} {}", tr!(lang, projects::CHOOSE_REPOSITORY));
            if let Some(w) = &quota_warn {
                msg.push(' ');
                msg.push_str(w);
            }
            self.at = At::Repository(msg);
            return Next::Show;
        } else {
            tr!(lang, projects::NOT_APP)
        };
        let mut say = format!("{first} {then}");
        if let Some(w) = &quota_warn {
            say.push(' ');
            say.push_str(w);
        }
        let mut result = json!({
            "status": if created { "created" } else { "resumed" },
            "project": p.title,
            "provider": p.provider,
            "program": projects::program_for_provider(&p.provider),
            "hasSession": p.session_for(&p.provider).is_some(),
            "quotaLow": quota_warn.is_some(),
            "say": say,
        });
        if let Some(start) = start {
            result["private"] = json!({"start":start});
        }
        Next::Done(result)
    }

    async fn create(&mut self, choice: BrainChoice) -> Next {
        let (provider_name, model) = match project_model(self.brains.as_ref(), &choice).await {
            Ok(o) => o,
            Err(e) => {
                self.at = At::Brain;
                self.notice = Some(e.message);
                return Next::Show;
            }
        };
        let folder = if self.app {
            self.host
                .developer_repository()
                .await
                .map(|p| p.to_string_lossy().into_owned())
        } else {
            None
        };
        let new = NewProject {
            title: projects::title_for(self.lang, self.name.as_deref(), self.goal.as_deref()),
            goal: self.goal.clone(),
            provider: choice.provider,
            model,
            folder,
            watch: None,
        };
        let store = self.host.store();
        let created = self.existing.is_none();
        let made = match self.existing.take() {
            Some(p) => {
                store
                    .set_brain(&p.id, &new.provider, new.model.as_deref())
                    .await
            }
            None => store.create(new).await,
        };
        let made = match made {
            Ok(p) => p,
            Err(e) => {
                log::warn!("projects: not created: {e}");
                return Next::Done(json!({"status": "failed", "say": e.to_string()}));
            }
        };
        if let Err(e) = store.set_current(Some(&made.id)).await {
            log::warn!("projects: not made current: {e}");
        }
        self.host.opened(&made).await;
        self.ready(&made, &provider_name, created).await
    }

    fn watch_handover_args(
        site: &str,
        person: Option<&str>,
        voice: Option<&str>,
        context: Option<&str>,
        prefer_auto: bool,
        project_id: &str,
    ) -> Map<String, Value> {
        let mut hand = Map::new();
        hand.insert("site".into(), site.into());
        if let Some(p) = person.filter(|s| !s.trim().is_empty()) {
            hand.insert("person".into(), p.into());
        }
        if let Some(v) = voice.filter(|s| !s.trim().is_empty()) {
            hand.insert("voice".into(), v.into());
        }
        if let Some(c) = context.filter(|s| !s.trim().is_empty()) {
            hand.insert("context".into(), c.into());
        }
        if prefer_auto {
            hand.insert("auto_reply".into(), true.into());
        }
        hand.insert("project_id".into(), project_id.into());
        hand
    }

    async fn resolve_voice_id(&self, ctx: &Ctx<'_>, said: Option<&str>) -> Option<String> {
        let said = said?;
        let voices = ctx.host.voices().await;
        // "With my voice": which clone is the user's own is not known (the
        // assistant's voice is not it): the only voice, else asked.
        if said == super::params::OWN_VOICE {
            return (voices.len() == 1).then(|| voices[0].id.clone());
        }
        if let Some(v) = voices.iter().find(|v| v.id == said) {
            return Some(v.id.clone());
        }
        match crate::voice_names::resolve(
            self.lang,
            &voices,
            |v| v.name.as_str(),
            |v| v.model,
            said,
            said,
            |_| false,
        ) {
            crate::voice_names::NameMatch::One(v) => Some(v.id.clone()),
            _ => None,
        }
    }

    async fn start_watch_project(&mut self, ctx: &Ctx<'_>) -> Next {
        let site = self.watch_site.clone().unwrap_or_default();
        let title = self
            .name
            .clone()
            .unwrap_or_else(|| crate::messaging_sites::label(&site));
        let voice_id = self
            .resolve_voice_id(ctx, self.watch_voice.as_deref())
            .await;
        let current_brain = self.report.brains.iter().find(|b| b.current);
        let provider = current_brain
            .map(|b| b.provider.clone())
            .unwrap_or_default();
        let model = current_brain
            .map(|b| b.model.clone())
            .filter(|m| !m.is_empty());
        // Never store the discussion name or any automatic-reply consent.
        let watch = ProjectWatch {
            site: site.clone(),
            voice_id: voice_id.clone(),
            prefer_auto: self.watch_auto,
        };
        let store = self.host.store();
        let made = match self.existing.take() {
            Some(p) => store.set_watch(&p.id, watch, self.goal.clone()).await,
            None => {
                store
                    .create(NewProject {
                        title,
                        goal: self.goal.clone(),
                        provider,
                        model,
                        folder: None,
                        watch: Some(watch),
                    })
                    .await
            }
        };
        let made = match made {
            Ok(p) => p,
            Err(e) => {
                log::warn!("projects: watch project not created: {e}");
                return Next::Done(json!({"status": "failed", "say": e.to_string()}));
            }
        };
        if let Err(e) = store.set_current(Some(&made.id)).await {
            log::warn!("projects: not made current: {e}");
        }
        self.host.opened(&made).await;
        let hand = Self::watch_handover_args(
            &site,
            self.watch_person.as_deref(),
            voice_id.as_deref().or(self.watch_voice.as_deref()),
            made.goal.as_deref(),
            self.watch_auto,
            &made.id,
        );
        Next::Done(json!({
            "status": "created",
            "project": made.title,
            "watch": true,
            "private": {
                "start": {
                    "workflow": super::watch_discussion::NAME,
                    "args": hand,
                }
            }
        }))
    }

    async fn start_outreach_project(&mut self, ctx: &Ctx<'_>) -> Next {
        let site = self.watch_site.clone();
        let title = self
            .name
            .clone()
            .or_else(|| site.as_deref().map(crate::messaging_sites::label))
            .unwrap_or_else(|| projects::title_for(self.lang, None, self.goal.as_deref()));
        let voice_id = self
            .resolve_voice_id(ctx, self.watch_voice.as_deref())
            .await;
        let current_brain = self.report.brains.iter().find(|b| b.current);
        let provider = current_brain
            .map(|b| b.provider.clone())
            .unwrap_or_default();
        let model = current_brain
            .map(|b| b.model.clone())
            .filter(|m| !m.is_empty());
        let store = self.host.store();
        let made = match self.existing.take() {
            Some(p) => Ok(p),
            None => {
                store
                    .create(NewProject {
                        title,
                        goal: self.goal.clone(),
                        provider,
                        model,
                        folder: None,
                        watch: None,
                    })
                    .await
            }
        };
        let made = match made {
            Ok(p) => p,
            Err(e) => {
                log::warn!("projects: outreach project not created: {e}");
                return Next::Done(json!({"status": "failed", "say": e.to_string()}));
            }
        };
        if let Err(e) = store.set_current(Some(&made.id)).await {
            log::warn!("projects: not made current: {e}");
        }
        self.host.opened(&made).await;
        let mut hand = Map::new();
        if let Some(g) = made.goal.as_deref().filter(|s| !s.trim().is_empty()) {
            hand.insert("goal".into(), g.into());
        }
        if let Some(s) = site.as_deref().filter(|s| !s.trim().is_empty()) {
            hand.insert("site".into(), s.into());
        }
        if let Some(f) = self
            .outreach_form
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            hand.insert("form".into(), f.into());
        }
        if let Some(v) = voice_id
            .as_deref()
            .or(self.watch_voice.as_deref())
            .filter(|s| !s.trim().is_empty())
        {
            hand.insert("voice".into(), v.into());
        }
        Next::Done(json!({
            "status": "created",
            "project": made.title,
            "outreach": true,
            "private": {
                "start": {
                    "workflow": super::outreach::NAME,
                    "args": hand,
                }
            }
        }))
    }

    async fn resume(&mut self, p: Project) -> Next {
        if let Some(watch) = p.watch.clone() {
            let store = self.host.store();
            let p = store.touch(&p.id).await.unwrap_or(p);
            if let Err(e) = store.set_current(Some(&p.id)).await {
                log::warn!("projects: not made current: {e}");
            }
            self.host.opened(&p).await;
            let site = self.watch_site.clone().unwrap_or(watch.site);
            let voice = self.watch_voice.clone().or(watch.voice_id);
            let context = self.goal.clone().or_else(|| p.goal.clone());
            let prefer_auto = self.watch_auto || watch.prefer_auto;
            let hand = Self::watch_handover_args(
                &site,
                self.watch_person.as_deref(),
                voice.as_deref(),
                context.as_deref(),
                prefer_auto,
                &p.id,
            );
            return Next::Done(json!({
                "status": "resumed",
                "project": p.title,
                "watch": true,
                "private": {
                    "start": {
                        "workflow": super::watch_discussion::NAME,
                        "args": hand,
                    }
                }
            }));
        }
        match resume(self.brains.as_ref(), self.host.as_ref(), &p.id).await {
            Ok((p, provider_name)) => self.ready(&p, &provider_name, false).await,
            Err(e) => {
                // Its brain is not ready now: another one, chosen here,
                // becomes the project's.
                self.at = At::Brain;
                self.notice = Some(e.message);
                self.name = Some(p.title.clone());
                self.existing = Some(p);
                self.cards();
                Next::Show
            }
        }
    }
}

/// Starts a dedicated session for `p` without touching the assistant's own
/// provider or conversation:
/// - A coding worker with an approved Git repository opens `start_dev_task`
///   (continuing the project's existing session when `resume` is true).
/// - A standalone chat provider (`local`, `anthropic`, `openai`, `google`,
///   `custom`) opens `ask_brain` pinned to the project's provider and model.
///
/// A project's initial description is never submitted automatically.
pub fn session_start(host: &dyn ProjectsHost, p: &Project, resume: bool) -> Option<Value> {
    if p.folder.as_deref().is_some_and(|f| !f.trim().is_empty()) && host.codes_with(&p.provider) {
        return Some(json!({
            "workflow": super::start_dev_task::NAME,
            "args": {
                "project": p.id,
                "provider": p.provider,
                "resume": resume,
            }
        }));
    }
    if super::ask_brain::one_off(&p.provider) {
        let mut args = json!({ "brain": p.provider });
        if let Some(m) = p.model.as_deref().filter(|m| !m.is_empty()) {
            args["model"] = json!(m);
        }
        return Some(json!({
            "workflow": super::ask_brain::NAME,
            "args": args,
        }));
    }
    None
}

/// Re-read readiness without committing any assistant settings or borrowing
/// its conversation. A provider can disappear while the picker is open.
async fn project_model(
    brains: &dyn BrainsHost,
    choice: &BrainChoice,
) -> crate::ApiResult<(String, Option<String>)> {
    let report = brains.brains().await;
    let b = report
        .get(&choice.provider)
        .ok_or_else(|| crate::ApiError::invalid(mt!(workflows::new_project::CHOOSE)))?;
    let id = choice.model.as_deref().unwrap_or(&b.model);
    let model = b.model(id);
    if !b.ready() || model.is_some_and(|m| m.unavailable.is_some()) {
        return Err(crate::ApiError::unavailable(
            model
                .and_then(|m| m.unavailable.clone())
                .or_else(|| b.user_must.clone())
                .unwrap_or_else(|| b.state.clone()),
        ));
    }
    if choice.model.is_some() && model.is_none() && id != b.model {
        return Err(crate::ApiError::invalid(mt!(brains::choose::LISTED_MODEL)));
    }
    Ok((b.name.clone(), (!id.is_empty()).then(|| id.to_owned())))
}

/// Both window and conversation resume only the project's own state.
pub async fn resume(
    brains: &dyn BrainsHost,
    host: &dyn ProjectsHost,
    id: &str,
) -> crate::ApiResult<(Project, String)> {
    let store = host.store();
    let p = store
        .get(id)
        .await
        .map_err(|e| crate::ApiError::invalid(e.to_string()))?;
    let choice = BrainChoice {
        provider: p.provider.clone(),
        model: p.model.clone(),
        effort: None,
    };
    let (provider_name, _) = project_model(brains, &choice).await?;
    let p = store.touch(&p.id).await.unwrap_or(p);
    if let Err(e) = store.set_current(Some(&p.id)).await {
        log::warn!("projects: not made current: {e}");
    }
    host.opened(&p).await;
    Ok((p, provider_name))
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, projects::TITLE);
        let mut s = match &self.at {
            At::WatchOffer => {
                let site_label = self
                    .watch_site
                    .as_deref()
                    .map(crate::messaging_sites::label)
                    .unwrap_or_default();
                let mut s = Step::new(
                    "project-watch",
                    title,
                    tr!(lang, projects::WATCH_OFFER, site = site_label),
                    Expect::Choice {
                        options: vec![
                            Opt::new("watch", tr!(lang, projects::WATCH_START, site = site_label))
                                .icon("voice")
                                .said(lang, cs_lang::lex::projects::WATCH_YES)
                                .aliases(&[site_label.as_str()]),
                            Opt::new("brain", tr!(lang, projects::WATCH_BRAIN))
                                .icon("brain")
                                .said(lang, cs_lang::lex::projects::WATCH_BRAIN_CHOICE),
                        ],
                    },
                );
                s.can_back = false;
                s
            }
            At::Name => {
                let mut s = self.name_field.step(&PARAMS[0], lang, title);
                s.body.push(voice_hint_node(lang));
                s
            }
            At::Goal => {
                let mut s = self.goal_field.step(&PARAMS[1], lang, title);
                s.body.push(voice_hint_node(lang));
                s
            }
            At::Brain => {
                let mut s = self.brain_step.clone();
                s.body = vec![voice_hint_node(lang)];
                if let Some(warn) = self.low_quota_brain_notice() {
                    s.body.push(warn);
                }
                s.can_back = false;
                s
            }
            At::Create(_) | At::Resume(_) | At::Outreach => Step::new(
                "project-brain",
                title,
                String::new(),
                Expect::Progress {
                    label: String::new(),
                },
            ),
            At::Repository(say) => {
                let mut s = Step::new(
                    "project-repository",
                    title,
                    say.clone(),
                    Expect::Choice {
                        options: vec![
                            Opt::new("projects", tr!(lang, projects::OPEN_PROJECTS)).icon("folder"),
                            Opt::new("close", tr!(lang, projects::CLOSE)).icon("close"),
                        ],
                    },
                );
                s.can_back = false;
                s
            }
        };
        s.notice = self.notice.clone();
        s
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        match &self.at {
            At::WatchOffer => match input {
                Input::Choice(id) if id == "watch" => Ok(self.start_watch_project(ctx).await),
                Input::Choice(id) if id == "brain" => {
                    self.watch_site = None;
                    self.watch_person = None;
                    self.watch_voice = None;
                    self.watch_auto = false;
                    if !self.name_field.confirmed {
                        self.name_field = ConfirmField::new(self.name.clone().or_else(|| {
                            self.goal
                                .as_deref()
                                .map(|g| projects::title_for(self.lang, None, Some(g)))
                        }));
                    }
                    self.at = if self.name_field.confirmed {
                        At::Brain
                    } else {
                        At::Name
                    };
                    Ok(Next::Show)
                }
                _ => Err(mt!(workflows::new_project::CHOOSE_WATCH)),
            },
            At::Name => match self.name_field.answer(self.lang, &PARAMS[0], input)? {
                ConfirmOutcome::Stay => Ok(Next::Show),
                ConfirmOutcome::Confirmed(confirmed) => {
                    // If the confirmed name matches an existing project, resume it.
                    if let Some(existing) = self.host.store().find_named(&confirmed).await {
                        self.name = Some(existing.title.clone());
                        self.app = compute_app(
                            self.lang,
                            Some(&existing),
                            self.name.as_deref(),
                            self.goal.as_deref(),
                        );
                        self.at = At::Resume(Box::new(existing));
                        return Ok(Next::Show);
                    }
                    self.name = Some(confirmed);
                    self.app = compute_app(
                        self.lang,
                        self.existing.as_ref(),
                        self.name.as_deref(),
                        self.goal.as_deref(),
                    );
                    self.cards();
                    self.at = if self.ask_goal && !self.goal_field.confirmed {
                        At::Goal
                    } else {
                        At::Brain
                    };
                    Ok(Next::Show)
                }
            },
            At::Goal => match self.goal_field.answer(self.lang, &PARAMS[1], input)? {
                ConfirmOutcome::Stay => Ok(Next::Show),
                ConfirmOutcome::Confirmed(confirmed) => {
                    self.goal = Some(confirmed.clone());
                    if super::params::outreach_said(self.lang, &confirmed) {
                        if self.watch_site.is_none() {
                            self.watch_site =
                                crate::messaging_sites::host_of(self.lang, &confirmed);
                        }
                        if self.outreach_form.is_none() {
                            self.outreach_form =
                                super::params::outreach_form_said(self.lang, &confirmed)
                                    .map(|f| f.as_str().to_string());
                        }
                        self.at = At::Outreach;
                        return Ok(Next::Show);
                    }
                    if self.watch_site.is_none()
                        && let Some(site) = crate::messaging_sites::host_of(self.lang, &confirmed)
                    {
                        let voice_names: Vec<String> = ctx
                            .host
                            .voices()
                            .await
                            .into_iter()
                            .map(|v| v.name)
                            .collect();
                        let known = Known {
                            models: &[],
                            voices: &voice_names,
                        };
                        self.watch_site = Some(site);
                        self.watch_person =
                            super::params::parse(self.lang, Ty::Person, &confirmed, known)
                                .and_then(|v| v.as_str().map(String::from));
                        self.watch_voice =
                            super::params::parse(self.lang, Ty::Voice, &confirmed, known)
                                .and_then(|v| v.as_str().map(String::from));
                        self.watch_auto =
                            super::params::parse(self.lang, Ty::AutoReply, &confirmed, known)
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                        self.at = At::WatchOffer;
                        return Ok(Next::Show);
                    }
                    self.app = compute_app(
                        self.lang,
                        self.existing.as_ref(),
                        self.name.as_deref(),
                        self.goal.as_deref(),
                    );
                    self.cards();
                    self.at = At::Brain;
                    Ok(Next::Show)
                }
            },
            At::Brain => match input {
                Input::Action(a) if self.cards.navigate(&a) => {
                    self.cards();
                    Ok(Next::Show)
                }
                Input::Choice(id) => self.pick(&id),
                Input::Text(t) => {
                    let id = self
                        .named(&t)
                        .ok_or_else(|| mt!(workflows::new_project::CHOOSE))?;
                    self.pick(&id)
                }
                _ => Err(mt!(workflows::new_project::CHOOSE)),
            },
            At::Repository(_) => match input {
                Input::Choice(id) if id == "projects" => {
                    self.host.open_projects();
                    Ok(Next::Done(json!({"status": "created", "projects": true})))
                }
                Input::Choice(id) if id == "close" => Ok(Next::Done(json!({"status": "created"}))),
                _ => Err(mt!(workflows::new_project::CHOOSE)),
            },
            At::Create(_) | At::Resume(_) | At::Outreach => {
                Err(mt!(workflows::new_project::CHOOSE))
            }
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        match std::mem::replace(&mut self.at, At::Brain) {
            At::Create(choice) => self.create(choice).await,
            At::Resume(p) => self.resume(*p).await,
            At::Outreach => self.start_outreach_project(ctx).await,
            other => {
                self.at = other;
                Next::Show
            }
        }
    }

    fn back(&mut self) -> bool {
        false
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        match self.at {
            At::Name => self.name_field.spoken_values("name", self.lang, text),
            At::Goal => self.goal_field.spoken_values("goal", self.lang, text),
            At::Brain => {
                let id = self.named(text)?;
                json!({"brain": id}).as_object().cloned()
            }
            _ => None,
        }
    }

    fn spoken_answer(&self, step: &Step, text: &str, lang: Lang) -> Option<super::voice::Spoken> {
        match self.at {
            At::Name => self.name_field.spoken_answer(lang, text),
            At::Goal => self.goal_field.spoken_answer(lang, text),
            At::WatchOffer => super::voice::match_spoken(step, text, lang),
            _ => None,
        }
    }

    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        match self.at {
            At::Name => self.name_field.model_answer("name", self.lang, answer),
            At::Goal => self.goal_field.model_answer("goal", self.lang, answer),
            _ => None,
        }
    }

    async fn fill(
        &mut self,
        _: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let mut keys = Vec::new();
        if let Some(n) = values.get("name").and_then(Value::as_str) {
            let n = cs_lang::trim_heard(n);
            if !n.is_empty() {
                self.name_field.set_spoken(n);
                self.name = Some(self.name_field.value.clone());
                keys.push("name".to_string());
            }
        }
        if let Some(g) = values.get("goal").and_then(Value::as_str) {
            let g = cs_lang::trim_heard(g);
            if !g.is_empty() {
                self.goal_field.set_spoken(g);
                self.goal = Some(self.goal_field.value.clone());
                keys.push("goal".to_string());
            }
        }
        if let Some(b) = values.get("brain").and_then(Value::as_str) {
            if self.at != At::Brain {
                return Err(mt!(workflows::new_project::CHOOSE));
            }
            let id = if self.cards.rows.iter().any(|r| r.opt.id == b) {
                b.to_string()
            } else {
                self.named(b)
                    .ok_or_else(|| mt!(workflows::new_project::CHOOSE))?
            };
            self.pick(&id)?;
            keys.push("brain".to_string());
        }
        if keys.is_empty() {
            return Err(mt!(workflows::run::TAKES_NO_VALUES));
        }
        Ok(keys)
    }

    fn slots(&self) -> Value {
        // Never the discussion name, voice name, or goal text: booleans only.
        super::params::status(
            PARAMS,
            &Map::new(),
            &json!({
                "name": self.name_field.confirmed,
                "goal": self.goal_field.confirmed || self.goal.is_some(),
                "site": self.watch_site.is_some(),
                "person": self.watch_person.is_some(),
                "voice": self.watch_voice.is_some(),
                "auto_reply": self.watch_auto,
                "brain": matches!(self.at, At::Create(_) | At::Repository(_)),
            }),
        )
    }
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::new_project::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::new_project::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let get = |k: &str| {
            args.get(k)
                .and_then(Value::as_str)
                .map(cs_lang::trim_heard)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let name = get("name");
        let goal = get("goal");
        // Only a supported messaging site descriptor triggers the watch offer
        // (never an unsupported service name or a model's guess).
        let watch_site = get("site")
            .and_then(|s| crate::messaging_sites::by_host(&s).map(|site| site.host().to_string()));
        let watch_person = get("person");
        let watch_voice = get("voice");
        let watch_auto = args
            .get("auto_reply")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let outreach = args
            .get("outreach")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || goal
                .as_deref()
                .is_some_and(|g| super::params::outreach_said(ctx.lang, g));
        let outreach_form = get("outreach_form").or_else(|| {
            goal.as_deref()
                .and_then(|g| super::params::outreach_form_said(ctx.lang, g))
                .map(|f| f.as_str().to_string())
        });
        let existing = match &name {
            Some(n) => self.host.store().find_named(n).await,
            None => None,
        };
        let app = compute_app(
            ctx.lang,
            existing.as_ref(),
            name.as_deref(),
            goal.as_deref(),
        );
        let report = self.brains.brains().await;
        let mut quotas = HashMap::new();
        for b in &report.brains {
            if b.ready()
                && let Some(q) = self.host.quota(&b.provider).await
            {
                quotas.insert(b.provider.clone(), q);
            }
        }
        let suggested_name = name.clone().or_else(|| {
            watch_site
                .as_deref()
                .map(crate::messaging_sites::label)
                .or_else(|| {
                    goal.as_deref()
                        .map(|g| projects::title_for(ctx.lang, None, Some(g)))
                })
        });
        let name_field = ConfirmField::new(suggested_name);
        let mut goal_field = ConfirmField::new(goal.clone());
        if goal.is_some() {
            goal_field.confirmed = true;
        }
        let ask_goal = name.is_none() && goal.is_none();
        let at = match existing {
            Some(p) => At::Resume(Box::new(p)),
            None if outreach => At::Outreach,
            None if watch_site.is_some() => At::WatchOffer,
            None => At::Name,
        };
        let mut run = Run {
            brains: self.brains.clone(),
            host: self.host.clone(),
            lang: ctx.lang,
            name,
            goal,
            watch_site,
            watch_person,
            watch_voice,
            watch_auto,
            outreach_form,
            name_field,
            goal_field,
            ask_goal,
            app,
            existing: None,
            cards: super::choose_brain::Cards::for_project(&report),
            brain_step: Step::new(
                "project-brain",
                tr!(ctx.lang, projects::TITLE),
                tr!(ctx.lang, projects::ASK_BRAIN),
                Expect::Choice { options: vec![] },
            ),
            report,
            quotas,
            at,
            notice: None,
        };
        run.cards();
        Ok(Box::new(run))
    }
}

#[cfg(test)]
mod tests;
