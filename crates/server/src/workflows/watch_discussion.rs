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

//! `watch_discussion`: watches an open discussion on a messaging site in the
//! background and drafts replies in the user's chosen voice whenever a new
//! message arrives from the other person.
//!
//! Declares its parameters (`site`, `person`, `voice`, `context`), opens the
//! site and discussion with the existing host steps (`WorkflowHost`), picks
//! the voice (ordered with the assistant's voice first via
//! [`crate::current::ordered`]), confirms the reply instructions with
//! [`params::ConfirmField`], starts the host watcher ([`WatchHost`]), and
//! **ends immediately** so it never holds the stage. While the watcher runs,
//! the stage's `work` strip shows "Watching: <discussion>".
//!
//! | step | expects | then |
//! |---|---|---|
//! | `wd-site` | choice: messaging site descriptor (only when none open and several exist) | `wd-page` |
//! | `wd-page` | progress (cancellable): opens site, waits ready, opens discussion (or reads open chat) | `wd-who`, `wd-voice`, `wd-context`, or done |
//! | `wd-who` | text (name field): whose discussion + `act-row-N` buttons | `wd-voice` or `wd-context` |
//! | `wd-voice` | choice: one of the user's voices | `wd-context` |
//! | `wd-context` | form (`ConfirmField`): reply instructions, confirm or correct | starts watcher and ends |

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cs_engine::VoiceMeta;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};

use super::params::{ConfirmField, ConfirmOutcome, Param, Source, Ty};
use super::{
    Ctx, Discussion, Expect, Input, ModelAnswer, Next, Opt, PageReadiness, Step, Workflow,
    WorkflowDef, voice,
};
use crate::discussion_watch::{
    AUTO_DURATION_DEFAULT_MINS, AUTO_REPLIES_DEFAULT, AutoReplyGrant, WatchHost, WatchSpec,
    apply_bound_action, auto_confirm_step,
};
use crate::stage::Consent;
use crate::stage::protocol::Node;

pub const NAME: &str = "watch_discussion";

/// Discussions offered as buttons when none was named or matched.
const ROWS: usize = super::open_discussion::ROWS;
/// Longest wait for the messaging site page to load / sign in.
const PAGE_WAIT_MAX: Duration = super::clone_voice::PAGE_WAIT_MAX;

const PARAMS: &[Param] = &[
    Param::new("site", Ty::Site, "wd-site").from(&[Source::Args, Source::Request, Source::Context]),
    Param::new("person", Ty::Person, "wd-who").from(&[Source::Args, Source::Request]),
    Param::new("voice", Ty::Voice, "wd-voice")
        .required()
        .from(&[Source::Args, Source::Request]),
    Param::new("context", Ty::Text, "wd-context")
        .required()
        .from(&[Source::Args, Source::Request]),
    // Read in code from the user's request ("reply for me") or a trusted
    // project hand-over (never from a model's guess); only preselects the
    // automatic-reply path, which still requires the trusted confirm click.
    Param::new("auto_reply", Ty::AutoReply, "wd-auto-confirm").from(&[Source::Request]),
    Param::new("auto_consent", Ty::Choice, "wd-auto-confirm").user_only(),
];

pub struct Def {
    pub watch: Arc<dyn WatchHost>,
    /// Optional project store: when handed over from a project (`project_id`),
    /// records the site, voice id, and auto-reply preference on that project
    /// (never the discussion name or any consent).
    pub projects: Option<crate::projects::ProjectStore>,
}

fn arg<'a>(args: &'a Map<String, Value>, k: &str) -> Option<&'a str> {
    args.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn site_of(lang: Lang, said: &str) -> Option<String> {
    crate::messaging_sites::host_of(lang, said)
        .or_else(|| crate::messaging_sites::by_host(said).map(|s| s.host().to_string()))
}

fn named_voice<'a>(
    lang: Lang,
    voices: &'a [VoiceMeta],
    said: &str,
) -> crate::voice_names::NameMatch<'a, VoiceMeta> {
    use crate::voice_names::{NameMatch, resolve};
    if let Some(v) = voices.iter().find(|v| v.id == said) {
        return NameMatch::One(v);
    }
    let heard_num = crate::voice_names::spoken_number_key(lang, said);
    let name = voices
        .iter()
        .map(|v| v.name.as_str())
        .filter(|n| {
            let key = crate::voice_names::spoken_number_key(lang, n);
            heard_num == key || heard_num.starts_with(&format!("{key} "))
        })
        .max_by_key(|n| n.len())
        .unwrap_or(said);
    resolve(
        lang,
        voices,
        |v| v.name.as_str(),
        |v| v.model,
        name,
        said,
        |_| false,
    )
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::watch_discussion::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::watch_discussion::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let lang = ctx.lang;
        if let Some(raw_site) = arg(args, "site")
            && let Some(why) = super::voice_message::unsupported_site(lang, raw_site)
        {
            log::info!("watch_discussion: unsupported site named; refused");
            return Err(super::user_line(why));
        }
        let assistant = ctx.host.assistant_voice().await;
        let voices = crate::current::ordered(
            ctx.host.voices().await,
            &[(crate::current::Role::Assistant, &|v: &VoiceMeta| {
                assistant.as_deref() == Some(v.id.as_str())
            })],
        );
        if voices.is_empty() {
            return Err(super::user_line(tr!(lang, watch_discussion::NO_VOICE)));
        }
        let assistant_model = assistant
            .as_deref()
            .and_then(|id| voices.iter().find(|v| v.id == id))
            .map(|v| v.model);
        let voice_guard = super::VoiceModelGuard::for_models(
            &**ctx.host,
            assistant_model,
            voices.iter().map(|v| v.model),
        );
        let said_voice = arg(args, "voice").map(String::from);
        let mut name_models: Vec<String> = Vec::new();
        let mut voice_notice: Option<String> = None;
        let voice = match said_voice.as_deref() {
            // "With my voice": which clone is the user's own is not known
            // (the assistant's voice is not it): the only voice, else asked
            // on `wd-voice`.
            Some(said) if said == super::params::OWN_VOICE => (voices.len() == 1
                && voice_guard.allows(voices[0].model))
            .then(|| voices[0].clone()),
            Some(said) => match named_voice(lang, &voices, said) {
                crate::voice_names::NameMatch::One(v) if voice_guard.allows(v.model) => {
                    Some(v.clone())
                }
                crate::voice_names::NameMatch::One(_) => {
                    voice_notice = Some(voice_guard.refused_reason(lang));
                    None
                }
                crate::voice_names::NameMatch::Models(vs) => {
                    let allowed: Vec<&VoiceMeta> = vs
                        .iter()
                        .copied()
                        .filter(|v| voice_guard.allows(v.model))
                        .collect();
                    match allowed.as_slice() {
                        [only] => Some((*only).clone()),
                        [] => {
                            voice_notice = Some(voice_guard.refused_reason(lang));
                            None
                        }
                        many => {
                            name_models = many.iter().map(|v| v.id.clone()).collect();
                            None
                        }
                    }
                }
                crate::voice_names::NameMatch::None => None,
            },
            None if voices.len() == 1 && voice_guard.allows(voices[0].model) => {
                voices.first().cloned()
            }
            None => None,
        };
        let voice_missing = said_voice.filter(|s| {
            s != super::params::OWN_VOICE
                && voice.is_none()
                && name_models.is_empty()
                && voice_notice.is_none()
        });

        let shown_site = ctx.host.shown_site().await;
        let requested_site = arg(args, "site").and_then(|s| site_of(lang, s));
        let site = requested_site
            .or_else(|| {
                shown_site
                    .as_deref()
                    .and_then(crate::messaging_sites::by_host)
                    .map(|s| s.host().to_string())
            })
            .or_else(crate::messaging_sites::only_host);

        let need_open_site = site.as_deref().is_some_and(|want| {
            !shown_site
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(want))
        });

        let person = arg(args, "person")
            .map(|p| cs_lang::trim_heard(p).to_string())
            .filter(|p| !p.is_empty());
        let prefer_auto = args
            .get("auto_reply")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // No instructions said: the replies follow the conversation itself
        // (the drafter reads its last messages), never a question "what
        // should I say". With "reply in my place" the trusted confirm comes
        // next, the default shown there.
        let said_context = arg(args, "context").map(String::from);
        let defaulted = said_context.is_none();
        let mut context_field = ConfirmField::new(Some(
            said_context.unwrap_or_else(|| tr!(lang, watch_discussion::CONTEXT_DEFAULT)),
        ));
        if defaulted && prefer_auto {
            context_field.confirmed = true;
        }
        let project_id = arg(args, "project_id").map(String::from);

        // If the desired site is already shown and either no person was named
        // (and a discussion is open) or the open discussion already fits, we
        // can skip the page progress step cleanly.
        let mut discussion: Option<String> = None;
        if !need_open_site
            && site.is_some()
            && let Some(open) = ctx.host.open_chat().await
        {
            match person.as_deref() {
                None => discussion = Some(open),
                Some(p) if crate::discussion_watch::same_discussion(p, &open) => {
                    discussion = Some(open);
                }
                Some(_) => {}
            }
        }

        let mut run = Run {
            watch: self.watch.clone(),
            projects: self.projects.clone(),
            project_id,
            prefer_auto,
            lang,
            site,
            need_open_site,
            person,
            discussion,
            voices,
            assistant,
            voice,
            voice_guard,
            voice_missing,
            name_models,
            context_field,
            duration_mins: AUTO_DURATION_DEFAULT_MINS,
            max_replies: AUTO_REPLIES_DEFAULT,
            rows: Vec::new(),
            notice: voice_notice,
            guess: None,
            at: At::Page,
        };
        run.at = run.next_step();
        Ok(Box::new(run))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Site,
    Page,
    Who,
    Voice,
    Context,
    AutoConfirm,
}

struct Run {
    watch: Arc<dyn WatchHost>,
    projects: Option<crate::projects::ProjectStore>,
    project_id: Option<String>,
    /// Preselects the automatic-reply option on `wd-context` so confirming
    /// opens `wd-auto-confirm`; never enables automatic replies without the
    /// trusted box-ticked confirm click.
    prefer_auto: bool,
    lang: Lang,
    site: Option<String>,
    need_open_site: bool,
    person: Option<String>,
    discussion: Option<String>,
    voices: Vec<VoiceMeta>,
    assistant: Option<String>,
    voice: Option<VoiceMeta>,
    voice_guard: super::VoiceModelGuard,
    voice_missing: Option<String>,
    name_models: Vec<String>,
    context_field: ConfirmField,
    duration_mins: u32,
    max_replies: u32,
    rows: Vec<String>,
    notice: Option<String>,
    /// A listed discussion near the name heard, asked about (first row).
    guess: Option<String>,
    at: At,
}

impl Run {
    fn next_step(&self) -> At {
        if self.site.is_none() {
            At::Site
        } else if self.discussion.is_none() {
            At::Page
        } else if self.voice.is_none() {
            At::Voice
        } else if self.prefer_auto && self.context_field.confirmed {
            At::AutoConfirm
        } else {
            At::Context
        }
    }

    async fn run_page(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        if self.need_open_site
            && let Some(site) = self.site.clone()
        {
            let opened = tokio::select! {
                r = tokio::time::timeout(
                    super::voice_message::SITE_OPEN_MAX,
                    ctx.host.open_site(&site),
                ) => r,
                _ = ctx.stop.cancelled() => return Next::Done(json!({"cancelled": true})),
            };
            match opened {
                Ok(Ok(())) => self.need_open_site = false,
                Ok(Err(e)) => {
                    log::info!("watch_discussion: site did not open: {}", e.message);
                    return Next::Done(json!({"watching": false, "say": e.shown(lang)}));
                }
                Err(_) => {
                    log::info!("watch_discussion: site did not open in time");
                    return Next::Done(json!({
                        "watching": false,
                        "say": tr!(lang, voice_message::SITE_TOO_LONG),
                    }));
                }
            }
        }
        loop {
            if let Err(why) = self.wait_page(ctx).await {
                if ctx.stop.is_cancelled() {
                    return Next::Done(json!({"cancelled": true}));
                }
                self.notice = Some(why);
                self.ask_who(ctx).await;
                return Next::Show;
            }
            if let Some(person) = self.person.clone() {
                let r = ctx.host.open_discussion(&person).await;
                if matches!(r, Ok(Discussion::NotFound | Discussion::Failed(_)))
                    && matches!(
                        ctx.host.page_readiness().await,
                        PageReadiness::SignIn | PageReadiness::Loading
                    )
                {
                    // The page transitioned to loading / sign-in right as we
                    // tried to open the discussion: wait until signed in.
                    continue;
                }
                return self.after_open(ctx, &person, r).await;
            }
            if let Some(open) = ctx.host.open_chat().await {
                self.discussion = Some(open);
                self.notice = None;
                self.at = self.next_step();
                return Next::Show;
            }
            let rows = ctx.host.page_rows(ROWS).await;
            if rows.is_empty()
                && matches!(
                    ctx.host.page_readiness().await,
                    PageReadiness::SignIn | PageReadiness::Loading
                )
            {
                // The page had 0 discussions because it was redirecting to the
                // sign-in screen: stay on `wd-page` until signed in.
                continue;
            }
            self.rows = rows;
            self.at = At::Who;
            return Next::Show;
        }
    }

    async fn wait_page(&mut self, ctx: &Ctx<'_>) -> Result<(), String> {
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
                log::info!("watch_discussion: page is {r:?}");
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
                PageReadiness::Loading if last == Some(PageReadiness::SignIn) => {
                    ctx.stage.host_update(
                        "answer",
                        json!({"label": tr!(lang, clone_voice::page_wait::LOADING)}),
                    );
                    said_sign_in = false;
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
        self.after_open(ctx, name, r).await
    }

    async fn after_open(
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
                let title = ctx
                    .host
                    .open_chat()
                    .await
                    .unwrap_or_else(|| name.to_string());
                self.discussion = Some(title);
                self.notice = None;
                self.at = self.next_step();
                return Next::Show;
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
                log::info!("watch_discussion: discussion not opened ({why})");
                tr!(lang, clone_voice::discussion::FAILED)
            }
            Err(e) => e.shown(lang),
        };
        self.person = Some(name.to_string());
        self.notice = Some(why);
        self.ask_who(ctx).await;
        Next::Show
    }

    fn voice_options(&self) -> Vec<Opt> {
        let mut pool: Vec<&VoiceMeta> = if !self.name_models.is_empty() {
            self.voices
                .iter()
                .filter(|v| self.name_models.contains(&v.id))
                .collect()
        } else {
            self.voices.iter().collect()
        };
        pool.sort_by_key(|v| !self.voice_guard.allows(v.model));
        let multi_name = |name: &str| {
            let key = cs_engine::voices::voice_name_key(name);
            pool.iter()
                .filter(|v| cs_engine::voices::voice_name_key(&v.name) == key)
                .count()
                > 1
        };
        let disabled_reason = self.voice_guard.disabled_reason(self.lang);
        pool.iter()
            .copied()
            .map(|v| {
                let mut o = Opt::new(&v.id, &v.name);
                let allowed = self.voice_guard.allows(v.model);
                if multi_name(&v.name) || !allowed {
                    o = o.describe(v.model.display_name());
                }
                if self.assistant.as_deref() == Some(v.id.as_str()) {
                    o = o.current(crate::current::Role::Assistant);
                }
                if !allowed {
                    o = o.disabled(disabled_reason.clone());
                }
                o
            })
            .collect()
    }

    fn build_spec(&self, context: String) -> Result<WatchSpec, String> {
        let lang = self.lang;
        let voice = self
            .voice
            .as_ref()
            .ok_or_else(|| tr!(lang, watch_discussion::VOICE))?;
        let discussion = self
            .discussion
            .clone()
            .ok_or_else(|| tr!(lang, watch_discussion::WHO))?;
        let site = self.site.clone().unwrap_or_default();
        Ok(WatchSpec {
            site,
            discussion,
            voice_id: voice.id.clone(),
            voice_name: voice.name.clone(),
            context,
            lang,
        })
    }

    async fn record_on_project(&self, spec: &WatchSpec, prefer_auto: bool) {
        let (Some(store), Some(pid)) = (&self.projects, &self.project_id) else {
            return;
        };
        let watch = crate::projects::ProjectWatch {
            site: spec.site.clone(),
            voice_id: Some(spec.voice_id.clone()),
            prefer_auto,
        };
        if let Err(e) = store
            .set_watch(pid, watch, Some(spec.context.clone()))
            .await
        {
            log::warn!("watch_discussion: could not record watch on project: {e}");
        }
    }

    async fn start_watcher(&self, context: String) -> Result<Next, String> {
        let lang = self.lang;
        let spec = self.build_spec(context)?;
        self.watch
            .start_watch(spec.clone())
            .await
            .map_err(|e| e.shown(lang))?;
        self.record_on_project(&spec, false).await;
        Ok(Next::Done(json!({
            "watching": true,
            "say": tr!(lang, watch_discussion::STARTED),
        })))
    }

    async fn start_auto_watcher(&self, consent: Consent) -> Result<Next, String> {
        let lang = self.lang;
        let spec = self.build_spec(self.context_field.value.clone())?;
        let grant = AutoReplyGrant::from_consent(consent, self.duration_mins, self.max_replies);
        self.watch
            .start_auto_watch(spec.clone(), grant)
            .await
            .map_err(|e| e.shown(lang))?;
        self.record_on_project(&spec, true).await;
        Ok(Next::Done(json!({
            "watching": true,
            "auto": true,
            "say": tr!(lang, watch_discussion::auto::STARTED),
        })))
    }
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, watch_discussion::TITLE);
        match self.at {
            At::Site => {
                let opts = crate::messaging_sites::all()
                    .iter()
                    .map(|s| Opt::new(s.host(), s.name.clone()))
                    .collect();
                let mut s = Step::new(
                    "wd-site",
                    title,
                    tr!(lang, watch_discussion::SITE),
                    Expect::Choice { options: opts },
                );
                s.can_back = false;
                s.notice = self.notice.clone();
                s
            }
            At::Page => {
                let mut s = Step::new(
                    "wd-page",
                    title,
                    tr!(lang, clone_voice::page_wait::SAY),
                    Expect::Progress {
                        label: tr!(lang, clone_voice::page_wait::LOADING),
                    },
                );
                s.cancellable = true;
                s.uses_page = true;
                if let Some(h) = &self.site {
                    s.body.push(
                        Node::trusted("wd-site-label", "text")
                            .prop("text", crate::messaging_sites::label(h))
                            .prop("tone", "muted")
                            .prop("size", "sm"),
                    );
                }
                s
            }
            At::Who => {
                let mut s = Step::new(
                    "wd-who",
                    title,
                    tr!(lang, watch_discussion::WHO),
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
            At::Voice => {
                let say = if let Some(m) = &self.voice_missing {
                    tr!(lang, watch_discussion::VOICE_MISSING, name = m)
                } else if !self.name_models.is_empty() {
                    let first_name = self
                        .voices
                        .iter()
                        .find(|v| self.name_models.contains(&v.id))
                        .map(|v| v.name.as_str())
                        .unwrap_or_default();
                    tr!(lang, watch_discussion::VOICE_WHICH_MODEL, name = first_name)
                } else {
                    tr!(lang, watch_discussion::VOICE)
                };
                let mut s = Step::new(
                    "wd-voice",
                    title,
                    say,
                    Expect::Choice {
                        options: self.voice_options(),
                    },
                );
                s.can_back = false;
                s.uses_page = true;
                s.notice = self.notice.clone();
                s
            }
            At::Context => {
                let mut s = self.context_field.step_labelled(
                    "wd-context",
                    title,
                    tr!(lang, watch_discussion::CONTEXT_ASK),
                    tr!(lang, watch_discussion::CONTEXT_LABEL),
                    lang,
                    false,
                );
                s.uses_page = true;
                s.notice = self.notice.clone();
                if self.prefer_auto {
                    s.body.push(
                        Node::trusted("wd-auto-preselected", "notice")
                            .prop("tone", "info")
                            .prop("text", tr!(lang, watch_discussion::auto::PRESELECTED)),
                    );
                }
                if self.context_field.has_value() {
                    let btn = if self.prefer_auto {
                        Node::trusted("act-draft-only", "button")
                            .prop("label", tr!(lang, watch_discussion::auto::DRAFT_ONLY))
                            .prop("tone", "secondary")
                    } else {
                        Node::trusted("act-auto", "button")
                            .prop("label", tr!(lang, watch_discussion::auto::ENABLE_START))
                            .prop("tone", "secondary")
                    };
                    if let Some(stack) = s.after.first_mut() {
                        stack.children.push(btn);
                    } else {
                        s.after.push(
                            Node::trusted("wd-auto-actions", "stack")
                                .prop("direction", "row")
                                .prop("gap", "sm")
                                .child(btn),
                        );
                    }
                }
                s
            }
            At::AutoConfirm => auto_confirm_step(
                "wd-auto-confirm",
                lang,
                self.discussion.as_deref().unwrap_or_default(),
                self.site.as_deref().unwrap_or_default(),
                self.voice.as_ref().map_or("", |v| v.name.as_str()),
                &self.context_field.value,
                self.duration_mins,
                self.max_replies,
                self.notice.clone(),
            ),
        }
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (At::Site, Input::Choice(host)) => {
                let Some(s) = site_of(lang, &host) else {
                    return Err(tr!(lang, watch_discussion::SITE));
                };
                self.site = Some(s);
                self.need_open_site = true;
                self.at = At::Page;
                Ok(Next::Show)
            }
            (At::Who, Input::Text(t)) => {
                let t = cs_lang::trim_heard(&t).to_string();
                if t.is_empty() {
                    return Err(tr!(lang, watch_discussion::WHO));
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
                    .ok_or_else(|| tr!(lang, watch_discussion::WHO))?;
                let r = ctx.host.open_row(&row).await;
                Ok(self.after_open(ctx, &row, r).await)
            }
            (At::Voice, Input::Choice(id)) => {
                let v = self
                    .voices
                    .iter()
                    .find(|v| v.id == id)
                    .cloned()
                    .ok_or_else(|| tr!(lang, watch_discussion::VOICE))?;
                if !self.voice_guard.allows(v.model) {
                    return Err(self.voice_guard.refused_reason(lang));
                }
                self.voice = Some(v);
                self.voice_missing = None;
                self.name_models.clear();
                self.at = self.next_step();
                Ok(Next::Show)
            }
            (At::Context, Input::Action(a)) if a == "auto" => {
                if !self.context_field.has_value() {
                    return Err(tr!(lang, watch_discussion::CONTEXT_ASK));
                }
                self.context_field.confirmed = true;
                self.at = At::AutoConfirm;
                Ok(Next::Show)
            }
            (At::Context, Input::Action(a)) if a == "draft-only" => {
                if !self.context_field.has_value() {
                    return Err(tr!(lang, watch_discussion::CONTEXT_ASK));
                }
                self.context_field.confirmed = true;
                self.prefer_auto = false;
                self.start_watcher(self.context_field.value.clone()).await
            }
            (At::Context, input) => {
                match self
                    .context_field
                    .answer_labelled(tr!(lang, watch_discussion::CONTEXT_ASK), input)?
                {
                    ConfirmOutcome::Stay => Ok(Next::Show),
                    ConfirmOutcome::Confirmed(context) => {
                        if self.prefer_auto {
                            // Automatic replies still require the trusted confirm click.
                            self.at = At::AutoConfirm;
                            Ok(Next::Show)
                        } else {
                            self.start_watcher(context).await
                        }
                    }
                }
            }
            (At::AutoConfirm, Input::Action(a))
                if apply_bound_action(&a, &mut self.duration_mins, &mut self.max_replies) =>
            {
                Ok(Next::Show)
            }
            (At::AutoConfirm, Input::Action(a)) if a == "decline" => {
                self.prefer_auto = false;
                self.at = At::Context;
                Ok(Next::Show)
            }
            (At::AutoConfirm, Input::Confirm(Some(consent))) => {
                self.start_auto_watcher(consent).await
            }
            (At::AutoConfirm, Input::Confirm(None)) => Err(tr!(lang, watch_discussion::auto::TICK)),
            (At::AutoConfirm, _) => Err(tr!(lang, watch_discussion::auto::CONFIRM_SAY)),
            _ => Err(tr!(lang, watch_discussion::TITLE)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        if self.at == At::Page {
            return self.run_page(ctx).await;
        }
        Next::Show
    }

    fn back(&mut self) -> bool {
        false
    }

    fn uses_page(&self) -> bool {
        self.at != At::Site
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}

    fn spoken_values(&self, said: &str) -> Option<Map<String, Value>> {
        if self.at == At::Context {
            return self.context_field.spoken_values("context", self.lang, said);
        }
        None
    }

    fn spoken_answer(&self, step: &Step, said: &str, lang: Lang) -> Option<voice::Spoken> {
        match self.at {
            At::Who => {
                if let Some(g) = &self.guess
                    && let Some(r) = super::near::reply(lang, said, g)
                {
                    return Some(voice::Spoken::Input(super::near::input(r)));
                }
                let t = cs_lang::trim_heard(said);
                (!t.is_empty()).then(|| voice::Spoken::Input(Input::Text(t.to_string())))
            }
            At::Context => self.context_field.spoken_answer(lang, said),
            _ => voice::match_spoken(step, said, lang),
        }
    }

    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        match self.at {
            At::Context => self
                .context_field
                .model_answer("context", self.lang, answer),
            At::Voice => {
                let s = answer.as_str()?;
                if let crate::voice_names::NameMatch::One(v) =
                    named_voice(self.lang, &self.voices, s)
                {
                    return Some(ModelAnswer::Input(Input::Choice(v.id.clone())));
                }
                None
            }
            _ => None,
        }
    }

    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let lang = self.lang;
        let mut applied = Vec::new();
        if let Some(c) = values.get("context").and_then(Value::as_str) {
            let t = cs_lang::trim_heard(c);
            if !t.is_empty() {
                self.context_field.set_spoken(t);
                applied.push("context".to_string());
            }
        }
        if let Some(v) = values.get("voice").and_then(Value::as_str)
            && let crate::voice_names::NameMatch::One(found) = named_voice(lang, &self.voices, v)
        {
            self.voice = Some(found.clone());
            self.voice_missing = None;
            self.name_models.clear();
            applied.push("voice".to_string());
        }
        Ok(applied)
    }

    fn slots(&self) -> Value {
        // Never the discussion name, voice name, or context text: booleans only.
        json!({
            "site": self.site.is_some(),
            "person": self.discussion.is_some() || self.person.is_some(),
            "voice": self.voice.is_some(),
            "context": self.context_field.confirmed,
            "auto_reply": self.prefer_auto,
            "auto_confirm": self.at == At::AutoConfirm,
        })
    }
}
