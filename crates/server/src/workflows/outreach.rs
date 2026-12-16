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

//! `outreach`: runs an outreach campaign from a contacts CSV file chosen by
//! the user in the file picker (never a path from a model).
//!
//! - Reads the CSV in code (header detection across all twelve languages;
//!   `,` and `;` delimiters); refuses an empty, oversized, or unreadable file
//!   with one line. Contact data never reaches a model or the logs.
//! - Confirms the goal with [`ConfirmField`], drafts ONE message template from
//!   the goal with no tools ([`OutreachHost::draft_template`]), lets the user
//!   edit it in a dictation field (`Step::dictation = true`), and fills
//!   placeholders (`{first_name}`, `{name}`, `{company}`) in code per contact.
//! - Default mode: opens each contact's discussion through the existing host
//!   steps (`WorkflowHost::open_discussion`, by name, phone, or handle), shows
//!   the filled message, and hands over to `send_voice_message` (voice) or a
//!   trusted confirm click (`outreach-text-confirm`, text) before anything is
//!   sent. Offers "Next" / "Skip" / "Stop".
//! - Batch mode: switched on ONLY by a trusted box-ticked confirm click
//!   (`outreach-batch-confirm`, `user_only`) stating the contact count,
//!   template, form, max contacts (20 default, 100 max), and pace (at least
//!   2 minutes per contact). Never resumed across launches (`resumable = false`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use cs_engine::VoiceMeta;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};

use super::browser::{FileBrowser, Pick};
use super::params::{ConfirmField, ConfirmOutcome, Param, Source, Ty};
use super::{
    Ctx, Discussion, Expect, Field, Input, ModelAnswer, Next, Opt, PageReadiness, Step, Workflow,
    WorkflowDef, voice,
};
use crate::outreach::{
    BATCH_CONTACTS_DEFAULT, BATCH_PACE_DEFAULT_SECS, BatchGrant, BatchSpec, Contact, OutreachForm,
    OutreachHost, TemplateRequest, apply_batch_bound_action, batch_confirm_step, clean_template,
    fill_template, read_contacts_csv_async,
};
use crate::stage::Consent;
use crate::stage::protocol::Node;
use crate::workflows::voice_message::MAX_TEXT_CHARS;

pub const NAME: &str = "outreach";

/// Longest wait for the messaging site page to load / sign in.
const PAGE_WAIT_MAX: Duration = super::clone_voice::PAGE_WAIT_MAX;
/// Maximum in-memory campaigns kept for returning from `send_voice_message`.
const MAX_SAVED_CAMPAIGNS: usize = 4;

const P_FILES: Param = Param::new("files", Ty::Files, "outreach-file")
    .required()
    .from(&[Source::Context, Source::Request]);
const P_GOAL: Param = Param::new("goal", Ty::Goal, "outreach-goal")
    .required()
    .from(&[Source::Args, Source::Request]);
const P_SITE: Param = Param::new("site", Ty::Site, "outreach-site").from(&[
    Source::Args,
    Source::Request,
    Source::Context,
]);
const P_FORM: Param = Param::new("form", Ty::OutreachForm, "outreach-form")
    .required()
    .from(&[Source::Args, Source::Request])
    .options(&["voice", "text"]);
const P_VOICE: Param =
    Param::new("voice", Ty::Voice, "outreach-voice").from(&[Source::Args, Source::Request]);
const P_TEXT_CONSENT: Param =
    Param::new("text_consent", Ty::Choice, "outreach-text-confirm").user_only();
const P_BATCH_CONSENT: Param =
    Param::new("batch_consent", Ty::Choice, "outreach-batch-confirm").user_only();
// Internal return token when `send_voice_message` finishes and returns via
// `go_back_to`: `from(&[])` ensures a model can never pass or forge it.
const P_RESUME: Param = Param::new("resume_campaign", Ty::Text, "outreach-contact").from(&[]);

const PARAMS: &[Param] = &[
    P_FILES,
    P_GOAL,
    P_SITE,
    P_FORM,
    P_VOICE,
    P_TEXT_CONSENT,
    P_BATCH_CONSENT,
    P_RESUME,
];

#[derive(Clone)]
struct SavedCampaign {
    site: String,
    form: OutreachForm,
    voice: Option<VoiceMeta>,
    goal: String,
    template: String,
    contacts: Vec<Contact>,
    index: usize,
    sent: u32,
    skipped: u32,
}

#[derive(Default)]
struct CampaignStore {
    next_id: AtomicU64,
    items: Mutex<HashMap<String, SavedCampaign>>,
}

impl CampaignStore {
    fn save(&self, c: SavedCampaign) -> String {
        let id = format!("c{}", self.next_id.fetch_add(1, Ordering::SeqCst) + 1);
        let mut g = self.items.lock().unwrap_or_else(|e| e.into_inner());
        if g.len() >= MAX_SAVED_CAMPAIGNS {
            g.clear();
        }
        g.insert(id.clone(), c);
        id
    }

    fn take(&self, id: &str) -> Option<SavedCampaign> {
        self.items
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
    }
}

pub struct Def {
    pub outreach: Arc<dyn OutreachHost>,
    campaigns: Arc<CampaignStore>,
}

impl Def {
    pub fn new(outreach: Arc<dyn OutreachHost>) -> Self {
        Self {
            outreach,
            campaigns: Arc::new(CampaignStore::default()),
        }
    }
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

fn pick_csv_from_selection(ctx: &Ctx<'_>) -> Option<PathBuf> {
    let sel = ctx.stage.selection()?;
    let files = sel.files();
    files
        .iter()
        .find(|i| {
            i.path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
        })
        .or_else(|| files.first())
        .map(|i| i.path.clone())
}

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::outreach::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::outreach::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    fn resumable(&self) -> bool {
        false
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let lang = ctx.lang;
        let assistant = ctx.host.assistant_voice().await;
        let voices = crate::current::ordered(
            ctx.host.voices().await,
            &[(crate::current::Role::Assistant, &|v: &VoiceMeta| {
                assistant.as_deref() == Some(v.id.as_str())
            })],
        );

        // Return from `send_voice_message` hand-over (internal `go_back_to`).
        if let Some(key) = arg(args, "resume_campaign")
            && let Some(mut saved) = self.campaigns.take(key)
        {
            let notice = arg(args, "notice").map(String::from);
            let advanced = notice.is_some();
            if advanced {
                saved.sent += 1;
                saved.index += 1;
            }
            let mut browser = FileBrowser::picker(Pick::Files, false);
            browser.set_native(crate::os_words::open_in_file_manager(lang));
            let at = if advanced {
                At::OpenContact
            } else {
                At::Contact
            };
            let current_msg = saved
                .contacts
                .get(saved.index)
                .map(|c| fill_template(&saved.template, c))
                .unwrap_or_default();
            return Ok(Box::new(Run {
                outreach: self.outreach.clone(),
                campaigns: self.campaigns.clone(),
                lang,
                browser,
                contacts: saved.contacts,
                site: Some(saved.site),
                form: Some(saved.form),
                voices,
                assistant,
                voice: saved.voice,
                voice_guard: Default::default(),
                voice_missing: None,
                name_models: Vec::new(),
                goal_field: ConfirmField {
                    value: saved.goal,
                    correcting: false,
                    focus: 1,
                    confirmed: true,
                },
                template: saved.template,
                draft_failed: false,
                index: saved.index,
                sent: saved.sent,
                skipped: saved.skipped,
                contact_message: current_msg,
                open_discussion: None,
                rows: Vec::new(),
                batch_max_contacts: BATCH_CONTACTS_DEFAULT,
                batch_pace_secs: BATCH_PACE_DEFAULT_SECS,
                notice,
                at,
            }));
        }

        if let Some(raw_site) = arg(args, "site")
            && let Some(why) = super::voice_message::unsupported_site(lang, raw_site)
        {
            log::info!("outreach: unsupported site named; refused");
            return Err(super::user_line(why));
        }

        // File path comes ONLY from context / picker selection (never from a model).
        let context_path = args
            .get("files")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .or_else(|| {
                let want_sel = args.get("selection") == Some(&Value::Bool(true))
                    || matches!(
                        args.get("file").and_then(Value::as_str),
                        Some("this" | "last")
                    );
                want_sel.then(|| pick_csv_from_selection(ctx)).flatten()
            });

        let contacts = match context_path {
            Some(path) => match read_contacts_csv_async(&path, lang).await {
                Ok(rows) => {
                    if let Some(names) = ctx.host.known_names() {
                        rows.iter().for_each(|c| c.learn_names(&names));
                    }
                    rows
                }
                Err(e) => return Err(super::user_line(e.shown(lang))),
            },
            None => Vec::new(),
        };

        let shown_site = ctx.host.shown_site().await;
        let requested_site = arg(args, "site").and_then(|s| site_of(lang, s));
        let csv_site = contacts.iter().find_map(|c| c.site.clone());
        let site = requested_site
            .or(csv_site)
            .or_else(|| {
                shown_site
                    .as_deref()
                    .and_then(crate::messaging_sites::by_host)
                    .map(|s| s.host().to_string())
            })
            .or_else(crate::messaging_sites::only_host);

        let form = arg(args, "form").and_then(OutreachForm::parse);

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

        let goal_field = ConfirmField::new(arg(args, "goal").map(String::from));

        let mut browser = FileBrowser::picker(Pick::Files, false);
        browser.set_native(crate::os_words::open_in_file_manager(lang));

        let mut run = Run {
            outreach: self.outreach.clone(),
            campaigns: self.campaigns.clone(),
            lang,
            browser,
            contacts,
            site,
            form,
            voices,
            assistant,
            voice,
            voice_guard,
            voice_missing,
            name_models,
            goal_field,
            template: String::new(),
            draft_failed: false,
            index: 0,
            sent: 0,
            skipped: 0,
            contact_message: String::new(),
            open_discussion: None,
            rows: Vec::new(),
            batch_max_contacts: BATCH_CONTACTS_DEFAULT,
            batch_pace_secs: BATCH_PACE_DEFAULT_SECS,
            notice: voice_notice,
            at: At::File,
        };
        run.at = run.next_setup_step();
        Ok(Box::new(run))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    File,
    Site,
    Form,
    Voice,
    Goal,
    Drafting,
    Template,
    OpenContact,
    Contact,
    TextConfirm,
    BatchConfirm,
}

struct Run {
    outreach: Arc<dyn OutreachHost>,
    campaigns: Arc<CampaignStore>,
    lang: Lang,
    browser: FileBrowser,
    contacts: Vec<Contact>,
    site: Option<String>,
    form: Option<OutreachForm>,
    voices: Vec<VoiceMeta>,
    assistant: Option<String>,
    voice: Option<VoiceMeta>,
    voice_guard: super::VoiceModelGuard,
    voice_missing: Option<String>,
    name_models: Vec<String>,
    goal_field: ConfirmField,
    template: String,
    draft_failed: bool,
    index: usize,
    sent: u32,
    skipped: u32,
    contact_message: String,
    open_discussion: Option<String>,
    rows: Vec<String>,
    batch_max_contacts: u32,
    batch_pace_secs: u64,
    notice: Option<String>,
    at: At,
}

impl Run {
    fn next_setup_step(&self) -> At {
        if self.contacts.is_empty() {
            At::File
        } else if self.site.is_none() {
            At::Site
        } else if self.form.is_none() {
            At::Form
        } else if self.form == Some(OutreachForm::Voice) && self.voice.is_none() {
            At::Voice
        } else if !self.goal_field.confirmed {
            At::Goal
        } else if self.template.is_empty() && !self.draft_failed {
            At::Drafting
        } else {
            At::Template
        }
    }

    fn current_contact(&self) -> Option<&Contact> {
        self.contacts.get(self.index)
    }

    fn contact_site(&self) -> String {
        self.current_contact()
            .and_then(|c| c.site.clone())
            .or_else(|| self.site.clone())
            .unwrap_or_default()
    }

    fn form_label(&self) -> String {
        match self.form {
            Some(OutreachForm::Text) => tr!(self.lang, outreach::FORM_TEXT),
            _ => tr!(self.lang, outreach::FORM_VOICE),
        }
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

    async fn run_draft(&mut self, ctx: &Ctx<'_>) -> Next {
        let has_company = self.contacts.iter().any(|c| !c.company.trim().is_empty());
        let req = TemplateRequest {
            lang: self.lang,
            goal: self.goal_field.value.clone(),
            form: self.form.unwrap_or(OutreachForm::Voice),
            has_company,
        };
        match self.outreach.draft_template(&req, &ctx.stop).await {
            Ok(raw) => {
                if ctx.stop.is_cancelled() {
                    return Next::Done(json!({"cancelled": true}));
                }
                let cleaned = clean_template(&raw);
                self.template = cleaned;
                self.draft_failed = self.template.is_empty();
            }
            Err(_) => {
                if ctx.stop.is_cancelled() {
                    return Next::Done(json!({"cancelled": true}));
                }
                self.draft_failed = true;
            }
        }
        self.at = At::Template;
        Next::Show
    }

    async fn wait_page(&mut self, ctx: &Ctx<'_>) -> Result<(), String> {
        let lang = self.lang;
        let start = Instant::now();
        let mut said_sign_in = false;
        loop {
            if ctx.stop.is_cancelled() {
                return Err(String::new());
            }
            match ctx.host.page_readiness().await {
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
                _ => {}
            }
            if start.elapsed() > PAGE_WAIT_MAX {
                return Err(tr!(lang, clone_voice::discussion::FAILED));
            }
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
    }

    async fn run_open_contact(&mut self, ctx: &Ctx<'_>) -> Next {
        let lang = self.lang;
        let Some(contact) = self.current_contact().cloned() else {
            return Next::Done(json!({
                "finished": true,
                "sent": self.sent,
                "skipped": self.skipped,
                "say": tr!(lang, outreach::FINISHED, sent = self.sent, skipped = self.skipped),
            }));
        };
        self.contact_message = fill_template(&self.template, &contact);
        self.open_discussion = None;
        self.rows.clear();

        let site = self.contact_site();
        if !site.is_empty() {
            let shown = ctx.host.shown_site().await;
            let need_open = !shown
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(&site));
            if need_open {
                let opened = tokio::select! {
                    r = tokio::time::timeout(
                        super::voice_message::SITE_OPEN_MAX,
                        ctx.host.open_site(&site),
                    ) => r,
                    _ = ctx.stop.cancelled() => return Next::Done(json!({"cancelled": true})),
                };
                if let Ok(Err(e)) = opened {
                    self.notice = Some(e.shown(lang));
                    self.at = At::Contact;
                    return Next::Show;
                } else if opened.is_err() {
                    self.notice = Some(tr!(lang, voice_message::SITE_TOO_LONG));
                    self.at = At::Contact;
                    return Next::Show;
                }
            }
            if let Err(why) = self.wait_page(ctx).await {
                if ctx.stop.is_cancelled() {
                    return Next::Done(json!({"cancelled": true}));
                }
                self.notice = Some(why);
                self.at = At::Contact;
                return Next::Show;
            }
        }

        // Try each contact lookup query (name, phone, handle) in order.
        let mut last_notice: Option<String> = None;
        for query in contact.lookup_queries() {
            if ctx.stop.is_cancelled() {
                return Next::Done(json!({"cancelled": true}));
            }
            match ctx.host.open_discussion(&query).await {
                Ok(Discussion::Opened) => {
                    let open = ctx.host.open_chat().await.unwrap_or(query);
                    self.open_discussion = Some(open);
                    last_notice = None;
                    break;
                }
                Ok(Discussion::Several(labels)) => {
                    self.rows = labels;
                    last_notice = Some(tr!(lang, outreach::CONTACT_SEVERAL));
                    break;
                }
                // A contact's name from the file, not heard: a near title is
                // only offered among the choices, never taken.
                Ok(Discussion::Near(title)) => {
                    self.rows = vec![title];
                    last_notice = Some(tr!(lang, outreach::CONTACT_SEVERAL));
                    break;
                }
                Ok(Discussion::NotFound) => {
                    last_notice = Some(tr!(
                        lang,
                        outreach::CONTACT_NOT_FOUND,
                        name = contact.display_name()
                    ));
                }
                Ok(Discussion::Blocked(b)) => {
                    last_notice =
                        Some(tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks()));
                    break;
                }
                Ok(Discussion::Failed(_)) => {
                    last_notice = Some(tr!(lang, clone_voice::discussion::FAILED));
                }
                Err(e) => {
                    last_notice = Some(e.shown(lang));
                    break;
                }
            }
        }
        if self.open_discussion.is_none() && self.rows.is_empty() {
            self.rows = ctx.host.page_rows(super::open_discussion::ROWS).await;
        }
        if last_notice.is_some() {
            self.notice = last_notice;
        }
        self.at = At::Contact;
        Next::Show
    }

    fn clean_user_template(&self, raw: &str) -> Result<String, String> {
        let lang = self.lang;
        let t = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            return Err(tr!(lang, outreach::TEMPLATE_EMPTY));
        }
        if t.chars().count() > MAX_TEXT_CHARS {
            return Err(tr!(lang, outreach::TEMPLATE_TOO_LONG, max = MAX_TEXT_CHARS));
        }
        Ok(t)
    }

    fn advance_contact(&mut self, skipped: bool) -> Next {
        let lang = self.lang;
        if skipped {
            self.skipped += 1;
        }
        self.index += 1;
        self.open_discussion = None;
        self.rows.clear();
        if self.index >= self.contacts.len() {
            return Next::Done(json!({
                "finished": true,
                "sent": self.sent,
                "skipped": self.skipped,
                "say": tr!(lang, outreach::FINISHED, sent = self.sent, skipped = self.skipped),
            }));
        }
        self.at = At::OpenContact;
        Next::Show
    }

    fn finish_stopped(&self) -> Next {
        let lang = self.lang;
        Next::Done(json!({
            "stopped": true,
            "sent": self.sent,
            "skipped": self.skipped,
            "say": tr!(lang, outreach::STOPPED, sent = self.sent, skipped = self.skipped),
        }))
    }

    fn handover_voice_send(&self, message: String) -> Next {
        let site = self.contact_site();
        let saved = SavedCampaign {
            site: site.clone(),
            form: OutreachForm::Voice,
            voice: self.voice.clone(),
            goal: self.goal_field.value.clone(),
            template: self.template.clone(),
            contacts: self.contacts.clone(),
            index: self.index,
            sent: self.sent,
            skipped: self.skipped,
        };
        let key = self.campaigns.save(saved);
        let mut hand = Map::new();
        hand.insert("text".into(), message.into());
        if let Some(v) = &self.voice {
            hand.insert("voice".into(), v.id.clone().into());
        }
        let recipient = self
            .open_discussion
            .clone()
            .or_else(|| self.current_contact().map(Contact::display_name))
            .unwrap_or_default();
        if !recipient.is_empty() {
            hand.insert("to".into(), recipient.into());
        }
        if !site.is_empty() {
            hand.insert("site".into(), site.into());
        }
        Next::Done(json!({
            "action": "send_voice",
            "private": {
                "start": {
                    "workflow": "send_voice_message",
                    "args": hand,
                    "back": {
                        "workflow": NAME,
                        "args": {
                            "resume_campaign": key,
                            "advance_from": self.index,
                        }
                    }
                }
            }
        }))
    }

    async fn start_batch(&self, consent: Consent) -> Result<Next, String> {
        let lang = self.lang;
        let site = self.site.clone().unwrap_or_default();
        let form = self.form.unwrap_or(OutreachForm::Voice);
        let spec = BatchSpec {
            site,
            contacts: self.contacts.clone(),
            template: self.template.clone(),
            form,
            voice_id: self.voice.as_ref().map(|v| v.id.clone()),
            voice_name: self.voice.as_ref().map(|v| v.name.clone()),
            lang,
        };
        let grant =
            BatchGrant::from_consent(consent, self.batch_max_contacts, self.batch_pace_secs);
        self.outreach
            .start_batch(spec, grant)
            .await
            .map_err(|e| e.shown(lang))?;
        Ok(Next::Done(json!({
            "batch": true,
            "say": tr!(lang, outreach::batch::STARTED),
        })))
    }
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, outreach::TITLE);
        match self.at {
            At::File => {
                let mut s = Step::new(
                    "outreach-file",
                    title,
                    tr!(lang, outreach::PICK_FILE),
                    Expect::Choice {
                        options: vec![Opt::new("close", tr!(lang, voice::CANCEL)).icon("close")],
                    },
                );
                s.can_back = false;
                s.can_cancel = false;
                s.acts = true;
                s.notice = self.notice.clone();
                s.body.push(self.browser.node());
                s
            }
            At::Site => {
                let opts = crate::messaging_sites::all()
                    .iter()
                    .map(|s| Opt::new(s.host(), s.name.clone()))
                    .collect();
                let mut s = Step::new(
                    "outreach-site",
                    title,
                    tr!(lang, outreach::SITE),
                    Expect::Choice { options: opts },
                );
                s.can_back = false;
                s.notice = self.notice.clone();
                s.body.push(
                    Node::trusted("outreach-count", "text")
                        .prop(
                            "text",
                            tr!(lang, outreach::CONTACTS_LOADED, count = self.contacts.len()),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                s
            }
            At::Form => {
                let opts = vec![
                    Opt::new("voice", tr!(lang, outreach::FORM_VOICE))
                        .icon("voice")
                        .said(lang, cs_lang::lex::outreach::FORM_VOICE),
                    Opt::new("text", tr!(lang, outreach::FORM_TEXT))
                        .icon("dialogue")
                        .said(lang, cs_lang::lex::outreach::FORM_TEXT),
                ];
                let mut s = Step::new(
                    "outreach-form",
                    title,
                    tr!(lang, outreach::FORM),
                    Expect::Choice { options: opts },
                );
                s.can_back = false;
                s.notice = self.notice.clone();
                s.body.push(
                    Node::trusted("outreach-count", "text")
                        .prop(
                            "text",
                            tr!(lang, outreach::CONTACTS_LOADED, count = self.contacts.len()),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                s
            }
            At::Voice => {
                let say = if let Some(m) = &self.voice_missing {
                    tr!(lang, outreach::VOICE_MISSING, name = m)
                } else if !self.name_models.is_empty() {
                    let first_name = self
                        .voices
                        .iter()
                        .find(|v| self.name_models.contains(&v.id))
                        .map(|v| v.name.as_str())
                        .unwrap_or_default();
                    tr!(lang, outreach::VOICE_WHICH_MODEL, name = first_name)
                } else {
                    tr!(lang, outreach::VOICE)
                };
                let mut s = Step::new(
                    "outreach-voice",
                    title,
                    say,
                    Expect::Choice {
                        options: self.voice_options(),
                    },
                );
                s.can_back = false;
                s.notice = self.notice.clone();
                s
            }
            At::Goal => {
                let mut s = self.goal_field.step_labelled(
                    "outreach-goal",
                    title,
                    tr!(lang, outreach::GOAL_ASK),
                    tr!(lang, outreach::GOAL_LABEL),
                    lang,
                    false,
                );
                s.notice = self.notice.clone();
                s.body.push(
                    Node::trusted("outreach-count", "text")
                        .prop(
                            "text",
                            tr!(lang, outreach::CONTACTS_LOADED, count = self.contacts.len()),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                s
            }
            At::Drafting => {
                let mut s = Step::new(
                    "outreach-drafting",
                    title,
                    tr!(lang, outreach::DRAFTING),
                    Expect::Progress {
                        label: tr!(lang, outreach::DRAFTING),
                    },
                );
                s.cancellable = true;
                s
            }
            At::Template => {
                let field = Field::text("template", tr!(lang, outreach::TEMPLATE_LABEL))
                    .value(self.template.clone());
                let mut s = Step::new(
                    "outreach-template",
                    tr!(lang, outreach::TEMPLATE_TITLE),
                    tr!(lang, outreach::TEMPLATE_SAY),
                    Expect::Form {
                        fields: vec![field],
                        submit: tr!(lang, outreach::START_REVIEW),
                    },
                );
                s.can_back = false;
                s.dictation = true;
                s.notice = self
                    .notice
                    .clone()
                    .or_else(|| self.draft_failed.then(|| tr!(lang, outreach::DRAFT_FAILED)));
                let site_label = self
                    .site
                    .as_deref()
                    .map(crate::messaging_sites::label)
                    .unwrap_or_default();
                s.body.push(
                    Node::trusted("outreach-summary", "text")
                        .prop(
                            "text",
                            tr!(
                                lang,
                                outreach::SUMMARY_LINE,
                                count = self.contacts.len(),
                                form = self.form_label(),
                                site = site_label
                            ),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                s.body.push(
                    Node::trusted("outreach-placeholders", "text")
                        .prop("text", tr!(lang, outreach::PLACEHOLDER_HINT))
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                if !self.template.is_empty()
                    && let Some(first) = self.contacts.first()
                {
                    let preview = fill_template(&self.template, first);
                    let preview_card = Node::trusted("outreach-preview", "card")
                        .prop(
                            "title",
                            tr!(lang, outreach::PREVIEW_TITLE, name = first.display_name()),
                        )
                        .child(
                            Node::trusted("outreach-preview-text", "text").prop("text", preview),
                        );
                    s.body.push(preview_card);
                }
                s.after.push(
                    Node::trusted("outreach-tpl-actions", "stack")
                        .prop("direction", "row")
                        .prop("gap", "sm")
                        .child(
                            Node::trusted("act-redraft", "button")
                                .prop("label", tr!(lang, outreach::REDRAFT))
                                .prop("tone", "secondary"),
                        )
                        .child(
                            Node::trusted("act-batch", "button")
                                .prop("label", tr!(lang, outreach::BATCH_OPEN))
                                .prop("tone", "secondary"),
                        ),
                );
                s
            }
            At::OpenContact => {
                let current = (self.index + 1).min(self.contacts.len().max(1));
                let label = tr!(
                    lang,
                    outreach::OPENING_CONTACT,
                    current = current,
                    total = self.contacts.len()
                );
                let mut s = Step::new(
                    "outreach-open",
                    title,
                    label.clone(),
                    Expect::Progress { label },
                );
                s.cancellable = true;
                s.uses_page = true;
                s
            }
            At::Contact => {
                let current = (self.index + 1).min(self.contacts.len().max(1));
                let name = self
                    .current_contact()
                    .map(Contact::display_name)
                    .unwrap_or_default();
                let submit = match self.form {
                    Some(OutreachForm::Text) => tr!(lang, outreach::SEND_TEXT),
                    _ => tr!(lang, outreach::SEND_VOICE),
                };
                let field = Field::text("message", tr!(lang, outreach::CONTACT_MESSAGE_LABEL))
                    .value(self.contact_message.clone());
                let mut s = Step::new(
                    "outreach-contact",
                    tr!(
                        lang,
                        outreach::CONTACT_TITLE,
                        current = current,
                        total = self.contacts.len(),
                        name = name
                    ),
                    tr!(lang, outreach::CONTACT_SAY, name = name),
                    Expect::Form {
                        fields: vec![field],
                        submit,
                    },
                );
                s.can_back = false;
                s.can_cancel = false;
                s.uses_page = true;
                s.dictation = true;
                s.notice = self.notice.clone();

                let site_label = crate::messaging_sites::label(&self.contact_site());
                let shown_to = self.open_discussion.as_deref().unwrap_or(&name);
                s.body.push(
                    Node::trusted("outreach-recipient", "text")
                        .prop(
                            "text",
                            tr!(
                                lang,
                                outreach::FACT_RECIPIENT,
                                name = shown_to,
                                site = site_label
                            ),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );

                if self.open_discussion.is_none() {
                    for (i, r) in self.rows.iter().enumerate() {
                        let label: String = r.chars().take(80).collect();
                        s.body.push(
                            Node::trusted(format!("act-row-{i}"), "button")
                                .prop("label", label)
                                .prop("icon", "dialogue"),
                        );
                    }
                }

                let mut actions = Node::trusted("outreach-contact-actions", "stack")
                    .prop("direction", "row")
                    .prop("gap", "sm")
                    .child(
                        Node::trusted("act-next", "button")
                            .prop("label", tr!(lang, outreach::NEXT))
                            .prop("tone", "secondary"),
                    )
                    .child(
                        Node::trusted("act-skip", "button")
                            .prop("label", tr!(lang, outreach::SKIP))
                            .prop("tone", "secondary"),
                    )
                    .child(
                        Node::trusted("act-stop", "button")
                            .prop("label", tr!(lang, outreach::STOP))
                            .prop("tone", "secondary"),
                    );
                if self.open_discussion.is_none() {
                    actions = actions
                        .child(
                            Node::trusted("act-open-page", "button")
                                .prop("label", tr!(lang, outreach::OPEN_PAGE))
                                .prop("tone", "secondary"),
                        )
                        .child(
                            Node::trusted("act-retry-open", "button")
                                .prop("label", tr!(lang, outreach::RETRY_OPEN))
                                .prop("tone", "secondary"),
                        );
                }
                s.after.push(actions);
                s
            }
            At::TextConfirm => {
                let recipient = self
                    .open_discussion
                    .clone()
                    .or_else(|| self.current_contact().map(Contact::display_name))
                    .unwrap_or_default();
                let site_label = crate::messaging_sites::label(&self.contact_site());
                let mut s = Step::new(
                    "outreach-text-confirm",
                    tr!(lang, outreach::TEXT_CONFIRM_TITLE),
                    tr!(lang, outreach::TEXT_CONFIRM_SAY),
                    Expect::Confirm {
                        title: tr!(lang, outreach::TEXT_CONFIRM_TITLE),
                        check: tr!(lang, outreach::TEXT_CONFIRM_CHECK),
                        confirm: tr!(lang, outreach::TEXT_CONFIRM_SEND),
                        cancel: tr!(lang, voice::CANCEL),
                        decline: true,
                        alt: None,
                    },
                );
                s.can_back = false;
                s.uses_page = true;
                s.acts = true;
                s.notice = self.notice.clone();
                let card = Node::trusted("text-confirm-card", "card")
                    .prop(
                        "title",
                        tr!(
                            lang,
                            outreach::FACT_RECIPIENT,
                            name = recipient,
                            site = site_label
                        ),
                    )
                    .child(
                        Node::trusted("text-confirm-body", "text")
                            .prop("text", self.contact_message.clone()),
                    );
                s.body.push(card);
                s
            }
            At::BatchConfirm => batch_confirm_step(
                lang,
                self.contacts.len(),
                &self.template,
                self.form.unwrap_or(OutreachForm::Voice),
                self.voice.as_ref().map(|v| v.name.as_str()),
                self.site.as_deref().unwrap_or_default(),
                self.batch_max_contacts,
                self.batch_pace_secs,
                self.notice.clone(),
            ),
        }
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (At::File, Input::Form(f)) => {
                let path = f
                    .get("path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                    .ok_or_else(|| tr!(lang, outreach::FILE_UNREADABLE))?;
                let rows = read_contacts_csv_async(&path, lang)
                    .await
                    .map_err(|e| e.shown(lang))?;
                if let Some(names) = ctx.host.known_names() {
                    rows.iter().for_each(|c| c.learn_names(&names));
                }
                if let Some(dir) = path.parent() {
                    ctx.host.remember_dir(dir).await;
                }
                if self.site.is_none()
                    && let Some(csv_site) = rows.iter().find_map(|c| c.site.clone())
                {
                    self.site = Some(csv_site);
                }
                self.contacts = rows;
                self.at = self.next_setup_step();
                Ok(Next::Show)
            }
            (At::File, Input::Choice(c)) if c == "close" => {
                Ok(Next::Done(json!({"cancelled": true})))
            }
            (At::Site, Input::Choice(host)) => {
                let Some(s) = site_of(lang, &host) else {
                    return Err(tr!(lang, outreach::SITE));
                };
                self.site = Some(s);
                self.at = self.next_setup_step();
                Ok(Next::Show)
            }
            (At::Form, Input::Choice(c)) => {
                let Some(form) = OutreachForm::parse(&c) else {
                    return Err(tr!(lang, outreach::FORM));
                };
                if form == OutreachForm::Voice && self.voices.is_empty() {
                    return Err(tr!(lang, watch_discussion::NO_VOICE));
                }
                self.form = Some(form);
                self.at = self.next_setup_step();
                Ok(Next::Show)
            }
            (At::Voice, Input::Choice(id)) => {
                let v = self
                    .voices
                    .iter()
                    .find(|v| v.id == id)
                    .cloned()
                    .ok_or_else(|| tr!(lang, outreach::VOICE))?;
                if !self.voice_guard.allows(v.model) {
                    return Err(self.voice_guard.refused_reason(lang));
                }
                self.voice = Some(v);
                self.voice_missing = None;
                self.name_models.clear();
                self.at = self.next_setup_step();
                Ok(Next::Show)
            }
            (At::Goal, input) => {
                match self
                    .goal_field
                    .answer_labelled(tr!(lang, outreach::GOAL_ASK), input)?
                {
                    ConfirmOutcome::Stay => Ok(Next::Show),
                    ConfirmOutcome::Confirmed(_) => {
                        self.at = At::Drafting;
                        Ok(Next::Show)
                    }
                }
            }
            (At::Template, Input::Form(m)) => {
                let raw = m
                    .get("template")
                    .and_then(Value::as_str)
                    .unwrap_or(&self.template);
                let cleaned = self.clean_user_template(raw)?;
                self.template = cleaned;
                self.draft_failed = false;
                self.index = 0;
                self.at = At::OpenContact;
                Ok(Next::Show)
            }
            (At::Template, Input::Action(a)) if a == "redraft" => {
                self.template.clear();
                self.draft_failed = false;
                self.at = At::Drafting;
                Ok(Next::Show)
            }
            (At::Template, Input::Action(a)) if a == "batch" => {
                let cleaned = self.clean_user_template(&self.template)?;
                self.template = cleaned;
                self.at = At::BatchConfirm;
                Ok(Next::Show)
            }
            (At::Contact, Input::Form(m)) => {
                let raw = m
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or(&self.contact_message);
                let cleaned = self.clean_user_template(raw)?;
                self.contact_message = cleaned.clone();
                match self.form.unwrap_or(OutreachForm::Voice) {
                    OutreachForm::Voice => Ok(self.handover_voice_send(cleaned)),
                    OutreachForm::Text => {
                        self.at = At::TextConfirm;
                        Ok(Next::Show)
                    }
                }
            }
            (At::Contact, Input::Action(a)) if a == "next" => Ok(self.advance_contact(false)),
            (At::Contact, Input::Action(a)) if a == "skip" => Ok(self.advance_contact(true)),
            (At::Contact, Input::Action(a)) if a == "stop" => Ok(self.finish_stopped()),
            (At::Contact, Input::Action(a)) if a == "open-page" => {
                ctx.host.show_page().await;
                Ok(Next::Show)
            }
            (At::Contact, Input::Action(a)) if a == "retry-open" => {
                self.at = At::OpenContact;
                Ok(Next::Show)
            }
            (At::Contact, Input::Action(a)) if a.starts_with("row-") => {
                let row = a["row-".len()..]
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.rows.get(i).cloned())
                    .ok_or_else(|| tr!(lang, outreach::CONTACT_SEVERAL))?;
                match ctx.host.open_row(&row).await {
                    Ok(Discussion::Opened) => {
                        let open = ctx.host.open_chat().await.unwrap_or(row);
                        self.open_discussion = Some(open);
                        self.rows.clear();
                    }
                    Ok(Discussion::Blocked(b)) => {
                        self.notice =
                            Some(tr!(lang, clone_voice::discussion::BLOCKED, asks = b.asks()));
                    }
                    Ok(_) => {
                        self.notice = Some(tr!(lang, clone_voice::discussion::FAILED));
                    }
                    Err(e) => {
                        self.notice = Some(e.shown(lang));
                    }
                }
                Ok(Next::Show)
            }
            (At::TextConfirm, Input::Confirm(Some(consent))) => {
                let site = self.contact_site();
                let recipient = self
                    .open_discussion
                    .clone()
                    .or_else(|| self.current_contact().map(Contact::display_name))
                    .unwrap_or_default();
                let msg = self.contact_message.clone();
                match self
                    .outreach
                    .send_text(&site, &recipient, &msg, &consent, &ctx.stop)
                    .await
                {
                    Ok(()) => {
                        self.sent += 1;
                        let name = self
                            .current_contact()
                            .map(Contact::display_name)
                            .unwrap_or(recipient);
                        self.notice = Some(tr!(lang, outreach::CONTACT_SENT, name = name));
                        Ok(self.advance_contact(false))
                    }
                    Err(_) => {
                        self.notice = Some(tr!(lang, outreach::TEXT_SEND_FAILED));
                        self.at = At::Contact;
                        Ok(Next::Show)
                    }
                }
            }
            (At::TextConfirm, Input::Confirm(None)) => Err(tr!(lang, outreach::TEXT_CONFIRM_TICK)),
            (At::TextConfirm, Input::Action(a)) if a == "decline" => {
                self.at = At::Contact;
                Ok(Next::Show)
            }
            (At::TextConfirm, _) => Err(tr!(lang, outreach::TEXT_CONFIRM_SAY)),
            (At::BatchConfirm, Input::Action(a))
                if apply_batch_bound_action(
                    &a,
                    &mut self.batch_max_contacts,
                    &mut self.batch_pace_secs,
                ) =>
            {
                Ok(Next::Show)
            }
            (At::BatchConfirm, Input::Action(a)) if a == "decline" => {
                self.at = At::Template;
                Ok(Next::Show)
            }
            (At::BatchConfirm, Input::Confirm(Some(consent))) => self.start_batch(consent).await,
            (At::BatchConfirm, Input::Confirm(None)) => Err(tr!(lang, outreach::batch::TICK)),
            (At::BatchConfirm, _) => Err(tr!(lang, outreach::batch::CONFIRM_SAY)),
            _ => Err(tr!(lang, outreach::TITLE)),
        }
    }

    async fn progress(&mut self, ctx: &Ctx<'_>) -> Next {
        match self.at {
            At::Drafting => self.run_draft(ctx).await,
            At::OpenContact => self.run_open_contact(ctx).await,
            _ => Next::Show,
        }
    }

    fn back(&mut self) -> bool {
        false
    }

    fn uses_page(&self) -> bool {
        matches!(self.at, At::OpenContact | At::Contact | At::TextConfirm)
    }

    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}

    fn browser(&mut self) -> Option<&mut FileBrowser> {
        (self.at == At::File).then_some(&mut self.browser)
    }

    fn spoken_values(&self, text: &str) -> Option<Map<String, Value>> {
        if self.at == At::Goal {
            return self.goal_field.spoken_values("goal", self.lang, text);
        }
        None
    }

    fn spoken_answer(&self, step: &Step, text: &str, lang: Lang) -> Option<voice::Spoken> {
        match self.at {
            At::Goal => self.goal_field.spoken_answer(lang, text),
            At::Contact => {
                let lex = cs_lang::lexicon(lang);
                let norm = voice::normalise(text);
                if lex.is(cs_lang::lex::outreach::ACTION_NEXT, &norm) {
                    return Some(voice::Spoken::Input(Input::Action("next".into())));
                }
                if lex.is(cs_lang::lex::outreach::ACTION_SKIP, &norm) {
                    return Some(voice::Spoken::Input(Input::Action("skip".into())));
                }
                if lex.is(cs_lang::lex::outreach::ACTION_STOP, &norm) {
                    return Some(voice::Spoken::Input(Input::Action("stop".into())));
                }
                voice::match_spoken(step, text, lang)
            }
            At::TextConfirm | At::BatchConfirm => None,
            _ => voice::match_spoken(step, text, lang),
        }
    }

    fn model_answer(&self, answer: &Value) -> Option<ModelAnswer> {
        if self.at == At::Goal {
            return self.goal_field.model_answer("goal", self.lang, answer);
        }
        None
    }

    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let lang = self.lang;
        let mut applied = Vec::new();
        // Never accept files, paths, or batch/text consent through `fill`.
        if let Some(raw_site) = arg(values, "site") {
            if let Some(why) = super::voice_message::unsupported_site(lang, raw_site) {
                return Err(why);
            }
            if let Some(s) = site_of(lang, raw_site) {
                self.site = Some(s);
                applied.push("site".to_string());
            }
        }
        if let Some(raw_form) = arg(values, "form")
            && let Some(form) = OutreachForm::parse(raw_form)
        {
            if form == OutreachForm::Voice && self.voices.is_empty() {
                return Err(tr!(lang, watch_discussion::NO_VOICE));
            }
            self.form = Some(form);
            applied.push("form".to_string());
        }
        if let Some(raw_voice) = arg(values, "voice") {
            match named_voice(lang, &self.voices, raw_voice) {
                crate::voice_names::NameMatch::One(v) => {
                    self.voice = Some(v.clone());
                    self.voice_missing = None;
                    self.name_models.clear();
                    applied.push("voice".to_string());
                }
                crate::voice_names::NameMatch::Models(vs) => {
                    self.name_models = vs.iter().map(|v| v.id.clone()).collect();
                    self.voice = None;
                }
                crate::voice_names::NameMatch::None => {
                    self.voice_missing = Some(raw_voice.to_string());
                }
            }
        }
        if let Some(g) = arg(values, "goal") {
            self.goal_field.set_spoken(g);
            applied.push("goal".to_string());
        }
        if applied.is_empty() {
            return Err(mt!(workflows::run::TAKES_NO_VALUES));
        }
        if matches!(self.at, At::Site | At::Form | At::Voice) {
            self.at = self.next_setup_step();
        }
        Ok(applied)
    }

    fn slots(&self) -> Value {
        // Counts and booleans only: never paths, file names, contact names,
        // phone numbers, handles, or message text.
        json!({
            "files": !self.contacts.is_empty(),
            "contact_count": self.contacts.len(),
            "site": self.site.is_some(),
            "form": self.form.map(OutreachForm::as_str),
            "voice": self.voice.is_some(),
            "goal": self.goal_field.confirmed || self.goal_field.has_value(),
            "has_template": !self.template.is_empty(),
            "sent": self.sent,
            "skipped": self.skipped,
        })
    }
}
