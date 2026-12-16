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

//! Guided setup using the same trusted controls and action confirmation as Settings.
use super::*;

pub struct Def {
    pub host: Arc<dyn SettingsHost>,
}

const TOKEN: &str = "channels.discord.botToken";
const USER: &str = "channels.discord.allowedUserId";
const CHANNEL: &str = "channels.discord.channelId";
const ENABLE: &str = "channels.discord.enabled";
const TEST: &str = "channels.discord.testConnection";

use cs_lang::texts::settings_stage::discord as d;

#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "setup_discord_bot"
    }
    fn description(&self) -> String {
        mt!(workflows::setup_discord_bot::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::setup_discord_bot::ARGS)
    }

    async fn start(
        &self,
        ctx: &Ctx<'_>,
        _: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let doc = self.host.document().await;
        if [TOKEN, USER, CHANNEL, ENABLE, TEST]
            .iter()
            .any(|k| doc.entry(k).is_none())
        {
            return Err(mt!(workflows::settings::INVALID));
        }
        let saved = doc
            .entry(TOKEN)
            .is_some_and(|entry| matches!(entry.descriptor, Descriptor::Secret { set: true, .. }));
        let portal = if saved {
            None
        } else {
            ctx.host.open_discord_portal().await.map(Portal::new)
        };
        let mut guide = Guide {
            owner: None,
            rooms: vec![],
            prepared: false,
            portal,
            draft: None,
            reviewing: false,
            announce: false,
            settings: Settings::new(self.host.clone(), doc, ctx.lang),
            index: 0,
        };
        if saved {
            guide.identify(ctx).await;
        }
        Ok(Box::new(guide))
    }
}

pub const PORTAL_URL: &str = "https://discord.com/developers/applications";

/// Only the fixed portal script runs in the tab opened for this attempt.
/// No page text or credential is a workflow parameter.
pub struct Portal {
    pub tab: u64,
    phase: &'static str,
    app: Option<String>,
    fresh: bool,
    show: bool,
    started_ms: u64,
    until: tokio::time::Instant,
}

impl Portal {
    fn new(tab: u64) -> Self {
        Self {
            tab,
            phase: "start",
            app: None,
            fresh: false,
            show: true,
            started_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            until: tokio::time::Instant::now() + std::time::Duration::from_secs(600),
        }
    }

    pub fn script(&self) -> String {
        use cs_lang::{lex::settings_stage::discord as words, raw_forms_everywhere as forms};
        let args = json!({"phase":self.phase, "app":self.app,"started":self.started_ms, "words":{
            "new":forms(words::NEW_APP), "create":forms(words::CREATE),
            "copy":forms(words::COPY), "reset":forms(words::RESET), "fresh":self.fresh
        }});
        format!("{}({args})", include_str!("discord_portal.js"))
    }

    fn prompt(&self) -> cs_lang::Text {
        match self.phase {
            "terms" => d::TERMS,
            "created" | "opening" | "authorize" => d::AUTHORIZE,
            _ => d::PORTAL,
        }
    }

    fn advance(&mut self, response: &Value) -> Option<String> {
        self.phase = match (self.phase, response["state"].as_str()?) {
            ("start", "form") => "form",
            ("form", "terms") => "terms",
            ("terms", "submitted") => {
                self.fresh = true;
                "submitted"
            }
            ("terms" | "submitted", "created") => {
                let id = response["app"].as_str()?;
                if !(15..=22).contains(&id.len()) || !id.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                self.app = Some(id.to_owned());
                "created"
            }
            ("created", "opening") => "opening",
            ("created" | "opening", "authorize") => "authorize",
            ("created" | "opening" | "authorize", "issued") => {
                let token = response["token"].as_str()?;
                return ((40..=180).contains(&token.len())
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')))
                .then(|| token.to_owned());
            }
            _ => return None,
        };
        None
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Owner {
    pub app: String,
    pub id: String,
    pub username: String,
}

pub struct Room {
    pub id: String,
    pub label: String,
}

struct Guide {
    owner: Option<Owner>,
    rooms: Vec<Room>,
    prepared: bool,
    portal: Option<Portal>,
    draft: Option<String>,
    reviewing: bool,
    announce: bool,
    settings: Settings,
    index: usize,
}

const STEPS: &[(&str, Option<&str>, cs_lang::Text)] = &[
    ("discord-token", Some(TOKEN), d::TOKEN),
    ("discord-install", None, d::INSTALL),
    ("discord-user", Some(USER), d::USER),
    ("discord-channel", Some(CHANNEL), d::CHANNEL),
    ("discord-enable", Some(ENABLE), d::ENABLE),
    ("discord-test", Some(TEST), d::TEST),
    ("discord-sent", None, d::SENT),
];

impl Guide {
    async fn identify(&mut self, ctx: &Ctx<'_>) {
        self.owner = ctx.host.discord_owner().await.filter(|o| {
            self.settings
                .doc
                .entry(USER)
                .and_then(|e| e.value.as_str())
                .is_none_or(|v| v.is_empty() || v == o.id)
        });
        self.prepared = false;
        self.rooms.clear();
        self.index = 1;
    }

    fn ready(&self) -> bool {
        if self.index == 3 && !self.rooms.is_empty() {
            return self
                .settings
                .doc
                .entry(CHANNEL)
                .is_some_and(|e| self.rooms.iter().any(|r| e.value == r.id));
        }
        if self.index == 0 && self.draft.is_some() {
            return true;
        }
        let Some(key) = STEPS[self.index].1 else {
            return true;
        };
        self.settings
            .doc
            .entry(key)
            .is_some_and(|e| match &e.descriptor {
                Descriptor::Secret { set, .. } => *set,
                Descriptor::Boolean => e.value == true,
                Descriptor::String { .. } => e.value.as_str().is_some_and(|v| !v.trim().is_empty()),
                _ => false,
            })
    }
}

#[async_trait]
impl Workflow for Guide {
    fn model_fills(&self) -> bool {
        false
    }

    fn watch(&self) -> Option<super::super::Watch> {
        self.portal.as_ref()?;
        Some(Box::pin(tokio::time::sleep(
            std::time::Duration::from_millis(850),
        )))
    }

    async fn refresh(&mut self, ctx: &Ctx<'_>) -> bool {
        let Some(portal) = &mut self.portal else {
            return false;
        };
        if tokio::time::Instant::now() >= portal.until {
            self.portal = None;
            return true;
        }
        if std::mem::take(&mut portal.show) {
            ctx.host.show_page().await;
        }
        let response = ctx.host.discord_portal_step(portal).await;
        let before = portal.prompt();
        if let Some(token) = portal.advance(&response) {
            self.draft = Some(token);
            self.announce = true;
            self.portal = None;
            return true;
        }
        if response["state"] == "closed" {
            self.portal = None;
            return true;
        }
        self.announce = before != portal.prompt() && portal.phase != "submitted";
        self.announce
    }

    fn step(&self) -> Step {
        let s = &self.settings;
        let title = tr!(s.lang, settings_stage::discord::TITLE);
        // A live refresh only redraws the stage. Settle a transition so the
        // new prompt is spoken through the same path as a clicked step.
        if self.announce {
            let mut step = Step::new(
                "discord-transition",
                title,
                "",
                Expect::Progress {
                    label: String::new(),
                },
            );
            step.uses_page = self.portal.is_some();
            return step;
        }
        if let Some(portal) = &self.portal {
            let mut step = Step::new(
                "discord-portal",
                title,
                cs_lang::text(s.lang, portal.prompt(), &[]),
                Expect::Choice {
                    options: vec![Opt::new(
                        "manual",
                        tr!(s.lang, settings_stage::discord::MANUAL),
                    )],
                },
            );
            step.uses_page = true;
            return step;
        }
        if self.index == 1
            && !self.prepared
            && let Some(owner) = &self.owner
        {
            let check = tr!(s.lang, settings_stage::discord::OWNER);
            let mut step = Step::new(
                "discord-account",
                title.clone(),
                check.clone(),
                Expect::Confirm {
                    title,
                    check,
                    confirm: tr!(s.lang, settings_stage::CONFIRM),
                    cancel: tr!(s.lang, settings_stage::discord::MANUAL),
                    decline: true,
                    alt: None,
                },
            );
            step.body.push(
                Node::trusted("discord-owner", "text")
                    .prop("text", format!("@{} · {}", owner.username, owner.id)),
            );
            return step;
        }
        if self.reviewing {
            let check = tr!(s.lang, settings_stage::discord::SAVE);
            return Step::new(
                "discord-save",
                title.clone(),
                check.clone(),
                Expect::Confirm {
                    title,
                    check,
                    confirm: tr!(s.lang, settings_stage::CONFIRM),
                    cancel: tr!(s.lang, settings_stage::TITLE),
                    decline: true,
                    alt: None,
                },
            );
        }
        if s.pending.is_some() {
            return s.step();
        }
        let (id, key, prompt) = STEPS[self.index];
        let preview = self.draft.is_some() && key == Some(TOKEN);
        let prompt = if self.index == 1 && self.prepared {
            d::INVITE
        } else if key == Some(CHANNEL) && !self.rooms.is_empty() {
            d::ROOM
        } else if preview {
            d::FILLED
        } else if key == Some(TOKEN) && self.ready() {
            d::KEPT
        } else {
            prompt
        };
        let last = self.index + 1 == STEPS.len();
        let mut step = Step::new(
            id,
            tr!(s.lang, settings_stage::discord::TITLE),
            cs_lang::text(s.lang, prompt, &[]),
            Expect::Choice {
                options: if !last && self.ready() {
                    vec![Opt::new("next", tr!(s.lang, settings_stage::discord::NEXT))]
                } else {
                    vec![]
                },
            },
        );
        if self.index == 1
            && self.prepared
            && let Expect::Choice { options } = &mut step.expects
        {
            options.push(Opt::new(
                "manual",
                tr!(s.lang, settings_stage::discord::MANUAL),
            ));
        }
        step.can_finish = last;
        step.uses_page = key.is_none() && !last;
        if key == Some(TOKEN) && !self.ready() {
            step.body
                .push(Node::trusted("discord-portal", "text").prop("text", PORTAL_URL));
        }
        if let Some(key) = key
            && let Some(section) = s
                .doc
                .sections
                .iter()
                .find(|sec| sec.settings.iter().any(|e| e.key == key))
        {
            let mut shown = section.clone();
            shown.settings.retain(|e| e.key == key);
            if key == CHANNEL && !self.rooms.is_empty() {
                use crate::settings::{EnumStyle, OptionDesc};
                let entry = &mut shown.settings[0];
                let mut placeholder = OptionDesc::new(None, None, "—");
                placeholder.disabled = true;
                let mut options = vec![placeholder];
                options.extend(
                    self.rooms
                        .iter()
                        .map(|r| OptionDesc::new(Some(&r.id), None, &r.label)),
                );
                entry.descriptor = Descriptor::Enum {
                    options,
                    style: EnumStyle::Select,
                };
                entry.label = tr!(s.lang, settings_stage::discord::ROOM);
                entry.help = None;
                if !self.ready() {
                    entry.value = Value::Null;
                }
            }
            step.body.push(
                Node::trusted("settings-discord", "settings")
                    .prop("document", json!(shown))
                    .prop("editable", !preview)
                    .prop("focus", key),
            );
        }
        step
    }

    async fn answer(&mut self, ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let key = STEPS[self.index].1;
        if self.portal.is_some() {
            if !matches!(&input, Input::Choice(c) if c == "manual") {
                return Err(mt!(workflows::settings::INVALID));
            }
            self.portal = None;
            return Ok(Next::Show);
        }
        if self.index == 1
            && let Some(owner) = &self.owner
        {
            match input {
                Input::Action(a) if a == "decline" && !self.prepared => self.owner = None,
                Input::Confirm(Some(_)) if !self.prepared => {
                    if !ctx.host.prepare_discord(owner).await {
                        return Err(tr!(self.settings.lang, settings_stage::discord::RETRY));
                    }
                    self.settings
                        .save(json!({"key":USER,"value": owner.id}))
                        .await?;
                    self.prepared = true;
                    self.rooms = ctx.host.discord_rooms(owner).await;
                    if !self.rooms.is_empty() {
                        self.index = 3;
                    } else {
                        ctx.host.show_page().await;
                    }
                }
                Input::Choice(c) if c == "next" && self.prepared => {
                    self.rooms = ctx.host.discord_rooms(owner).await;
                    if self.rooms.is_empty() {
                        return Err(tr!(self.settings.lang, settings_stage::discord::RETRY));
                    }
                    self.index = 3;
                }
                Input::Choice(c) if c == "manual" && self.prepared => self.index = 3,
                _ => return Err(mt!(workflows::settings::INVALID)),
            }
            return Ok(Next::Show);
        }
        if self.reviewing {
            match input {
                Input::Confirm(Some(_)) => {
                    let token = self
                        .draft
                        .as_ref()
                        .ok_or_else(|| mt!(workflows::settings::INVALID))?;
                    self.settings
                        .save(json!({"key":TOKEN,"value": token}))
                        .await?;
                    self.draft = None;
                    self.identify(ctx).await;
                }
                Input::Action(a) if a == "decline" => (),
                _ => return Err(mt!(workflows::settings::INVALID)),
            }
            self.reviewing = false;
            return Ok(Next::Show);
        }
        match &input {
            Input::Choice(choice) if choice == "next" && self.draft.is_some() => {
                self.reviewing = true;
            }
            Input::Choice(choice)
                if choice == "next" && self.ready() && self.index + 1 < STEPS.len() =>
            {
                if self.index == 0 {
                    self.identify(ctx).await;
                } else {
                    self.index += 1;
                }
            }
            Input::Settings(event)
                if self.draft.is_none()
                    && key.is_some()
                    && event["key"].as_str() == key
                    && event.get("value").is_none() == (key == Some(TEST))
                    && self.settings.pending.is_none() =>
            {
                if key == Some(CHANNEL)
                    && !self.rooms.is_empty()
                    && !self.rooms.iter().any(|r| event["value"] == r.id)
                {
                    return Err(mt!(workflows::settings::INVALID));
                }
                self.settings.answer(ctx, input).await?;
                if key != Some(TOKEN) && self.settings.pending.is_none() && self.ready() {
                    self.index += 1;
                }
            }
            Input::Action(a) if a == "decline" => self.settings.pending = None,
            Input::Confirm(Some(_)) if self.settings.pending.is_some() => {
                if self.settings.answer(ctx, input).await.is_err() {
                    return Err(tr!(self.settings.lang, settings_stage::discord::FAILED));
                }
                if key == Some(TEST) || self.ready() {
                    self.index += 1;
                }
            }
            _ => return Err(mt!(workflows::settings::INVALID)),
        }
        Ok(Next::Show)
    }

    fn back(&mut self) -> bool {
        if std::mem::take(&mut self.reviewing) {
            return true;
        }
        if self.settings.pending.take().is_some() {
            return true;
        }
        if self.index == 0 {
            return false;
        }
        if self.index == 3 && self.prepared {
            self.prepared = false;
            self.rooms.clear();
            self.index = 1;
        } else {
            self.index -= 1;
        }
        true
    }
    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        self.announce = false;
        Next::Show
    }
    async fn cleanup(&mut self, _: &Ctx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::super::tests::click;
    use super::*;
    use crate::settings::{MemorySettings, PatchOutcome, Who};
    use crate::stage::{Stage, protocol::EventName};
    use crate::studio::ApiResult;
    use crate::workflows::{Origin, Workflows, fake::FakeHost};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Host(MemorySettings, AtomicUsize);
    #[async_trait]
    impl SettingsHost for Host {
        async fn document(&self) -> Document {
            self.0.document().await
        }
        async fn update(&self, patch: Map<String, Value>, actor: Actor) -> ApiResult<PatchOutcome> {
            self.0.update(patch, actor).await
        }
        async fn action(&self, key: &str) -> ApiResult<()> {
            assert_eq!(key, TEST);
            if self.1.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(crate::studio::ApiError::failed("offline"));
            }
            Ok(())
        }
    }

    fn setup(flow: FakeHost) -> (Arc<Host>, Arc<Stage>, Arc<Workflows>) {
        let mut doc = MemorySettings::sample();
        let base = doc.sections[0].settings[0].clone();
        let string = Descriptor::String {
            max_length: 64,
            pattern: None,
            suggestions: vec![],
            placeholder: None,
        };
        doc.sections[0].settings = [
            (
                TOKEN,
                Descriptor::Secret {
                    set: flow.discord_personal,
                    hint: None,
                },
                Value::Null,
            ),
            (
                USER,
                string.clone(),
                if flow.discord_personal {
                    Value::Null
                } else {
                    json!("1")
                },
            ),
            (CHANNEL, string, Value::Null),
            (ENABLE, Descriptor::Boolean, json!(false)),
            (TEST, Descriptor::Action, Value::Null),
        ]
        .into_iter()
        .map(|(key, descriptor, value)| crate::settings::Entry {
            key: key.into(),
            descriptor,
            value,
            who: Who::User,
            confirm: None,
            writable: true,
            ..base.clone()
        })
        .collect();
        let host = Arc::new(Host(MemorySettings::new(doc), AtomicUsize::new(0)));
        let stage = Stage::new("fr");
        let wf = Workflows::with(
            stage.clone(),
            Arc::new(flow),
            vec![Arc::new(Def { host: host.clone() })],
            std::time::Duration::from_secs(600),
        );
        (host, stage, wf)
    }

    #[tokio::test]
    async fn saved_token_offers_private_account_and_room_only_to_the_user() {
        let mut flow = FakeHost::default();
        flow.discord_personal = true;
        let (host, stage, wf) = setup(flow);
        wf.start("setup_discord_bot", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-account")
        );
        assert!(!wf.interpreter_view().await.to_string().contains("Alice"));
        assert!(
            serde_json::to_string(&stage.scene().unwrap())
                .unwrap()
                .contains("@Alice")
        );
        let _ = wf.press_spoken("confirm").await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert!(host.0.value(USER).is_null());
        click(&stage, "answer", EventName::Change, json!(true)).await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(host.0.value(USER), json!("1".repeat(18)));
        assert!(
            serde_json::to_string(&stage.scene().unwrap())
                .unwrap()
                .contains("#abc")
        );
        assert!(!wf.interpreter_view().await.to_string().contains("#abc"));
        click(
            &stage,
            "settings-discord",
            EventName::Change,
            json!({"key":CHANNEL,"value":"2".repeat(18)}),
        )
        .await;
        assert_eq!(host.0.value(CHANNEL), json!("2".repeat(18)));
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-enable")
        );
        assert!(
            !crate::settings::compact(&host.0.document().await)
                .to_string()
                .contains(&"2".repeat(18))
        );
        assert!(stage.host_rejections().is_empty());
    }
    #[tokio::test]
    async fn a_portal_draft_waits_for_continue_and_only_a_checked_click_saves() {
        let flow = FakeHost::default();
        let token = "x".repeat(64);
        *flow.portal.lock().unwrap() = [
            json!({"state":"form"}),
            json!({"state":"terms"}),
            json!({"state":"submitted"}),
            json!({"state":"created","app":"1".repeat(18)}),
            json!({"state":"issued","token":token}),
        ]
        .into();
        let (host, stage, wf) = setup(flow);
        wf.start("setup_discord_bot", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        for _ in 0..80 {
            if wf
                .status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-token")
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let status = wf.status().await.unwrap().to_string();
        assert!(status.contains("discord-token") && !status.contains(&token));
        assert!(
            !serde_json::to_string(&stage.scene().unwrap())
                .unwrap()
                .contains(&token)
        );
        assert!(!wf.interpreter_view().await.to_string().contains(&token));
        assert_eq!(host.0.document().await.revision, 1);
        let next = tr!(Lang::French, settings_stage::discord::NEXT);
        wf.spoken(&next).await.unwrap();
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-save")
        );
        assert_eq!(host.0.document().await.revision, 1);
        click(&stage, "answer", EventName::Press, json!("cancel")).await;
        click(&stage, "answer", EventName::Select, json!("next")).await;
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-save")
        );
        click(&stage, "answer", EventName::Change, json!(true)).await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(host.0.document().await.revision, 2);
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-install")
        );
        assert!(stage.host_rejections().is_empty());
    }

    #[tokio::test]
    async fn setup_keeps_credentials_out_of_slots_and_requires_a_checked_test_click() {
        let (host, stage, wf) = setup(FakeHost::default());
        assert!(
            wf.interpreter_view().await["capabilities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == "setup_discord_bot" && c["params"].is_null())
        );
        wf.start("setup_discord_bot", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        wf.fill_spoken(&Map::from_iter([("value".into(), json!(true))]))
            .await;
        assert_eq!(host.0.document().await.revision, 1);
        click(
            &stage,
            "settings-discord",
            EventName::Change,
            json!({"key":TOKEN,"value":"fake-secret"}),
        )
        .await;
        assert!(
            !wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("fake-secret")
        );
        for _ in 0..3 {
            click(&stage, "answer", EventName::Select, json!("next")).await;
        }
        click(
            &stage,
            "settings-discord",
            EventName::Change,
            json!({"key":CHANNEL,"value":"2"}),
        )
        .await;
        click(
            &stage,
            "settings-discord",
            EventName::Change,
            json!({"key":ENABLE,"value":true}),
        )
        .await;
        assert_eq!(host.0.value(ENABLE), json!(true));
        click(
            &stage,
            "settings-discord",
            EventName::Press,
            json!({"key":TEST}),
        )
        .await;
        let _ = wf.press_spoken("confirm").await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(host.1.load(Ordering::SeqCst), 0);
        click(&stage, "answer", EventName::Change, json!(true)).await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(host.1.load(Ordering::SeqCst), 1);
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-test")
        );
        click(
            &stage,
            "settings-discord",
            EventName::Press,
            json!({"key":TEST}),
        )
        .await;
        click(&stage, "answer", EventName::Change, json!(true)).await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(host.1.load(Ordering::SeqCst), 2);
        assert!(
            wf.status()
                .await
                .unwrap()
                .to_string()
                .contains("discord-sent")
        );
        assert!(stage.host_rejections().is_empty());
    }
}
