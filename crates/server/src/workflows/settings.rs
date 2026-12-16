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

//! Settings navigation and drafts; only validated stage events grant user rights.
pub mod discord;
use super::params::{Param, Ty};
use super::{Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::settings::{Actor, Descriptor, Document, SettingsHost};
use crate::stage::protocol::Node;
use async_trait::async_trait;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub const GROUPS: &[&str] = &[
    "assistant",
    "voice",
    "models",
    "privacy",
    "connections",
    "advanced",
];
static PARAMS: &[Param] = &[
    Param::new("group", Ty::Choice, "settings").options(GROUPS),
    Param::new("key", Ty::Choice, "settings"),
    Param::new("click_required", Ty::Flag, "settings"),
    Param::new("value", Ty::Choice, "edit"),
];
pub struct Def {
    pub host: Arc<dyn SettingsHost>,
}
#[async_trait]
impl WorkflowDef for Def {
    fn name(&self) -> &'static str {
        "settings"
    }
    fn description(&self) -> String {
        mt!(workflows::settings::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::settings::ARGS)
    }
    fn params(&self) -> &'static [Param] {
        PARAMS
    }
    fn navigable(&self) -> bool {
        true
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let mut view = Settings::new(self.host.clone(), self.host.document().await, ctx.lang);
        view.draft(args)?;
        Ok(Box::new(view))
    }
}
#[derive(Clone)]
struct Settings {
    host: Arc<dyn SettingsHost>,
    doc: Document,
    lang: Lang,
    group: String,
    advanced: bool,
    focus: Option<String>,
    pending: Option<Value>,
    notice: Option<String>,
}
fn group_label(lang: Lang, group: &str) -> String {
    use cs_lang::texts::settings_stage::groups as g;
    cs_lang::text(
        lang,
        match group {
            "assistant" => g::ASSISTANT,
            "voice" => g::VOICE,
            "models" => g::MODELS,
            "privacy" => g::PRIVACY,
            "connections" => g::CONNECTIONS,
            _ => g::ADVANCED,
        },
        &[],
    )
}
impl Settings {
    fn new(host: Arc<dyn SettingsHost>, doc: Document, lang: Lang) -> Self {
        Self {
            host,
            doc,
            lang,
            group: "assistant".into(),
            advanced: false,
            focus: None,
            pending: None,
            notice: None,
        }
    }

    fn draft(&mut self, values: &Map<String, Value>) -> Result<(), String> {
        let invalid = || mt!(workflows::settings::INVALID);
        if let Some(group) = values.get("group") {
            let group = group
                .as_str()
                .filter(|g| GROUPS.contains(g))
                .ok_or_else(invalid)?;
            self.group = group.into();
            self.advanced = false;
            self.focus = None;
        }
        if let Some(key) = values.get("key") {
            let key = key.as_str().ok_or_else(invalid)?;
            let section = self
                .doc
                .sections
                .iter()
                .find(|s| s.settings.iter().any(|e| e.key == key))
                .ok_or_else(invalid)?;
            self.group = section.group.clone().unwrap_or_else(|| "advanced".into());
            self.advanced = section.advanced || section.advanced_keys.iter().any(|k| k == key);
            self.focus = Some(key.into());
        }
        if let Some(key) = &self.focus {
            let entry = self.doc.entry(key).ok_or_else(invalid)?;
            self.notice = (!entry.who.allows(Actor::Assistant)
                || values.get("click_required") == Some(&Value::Bool(true)))
            .then(|| tr!(self.lang, settings_stage::USER_ONLY));
            if let Some(value) = values.get("value") {
                // Drafts never carry secrets or restricted option values from a model.
                if !entry.who.allows(Actor::Assistant)
                    || matches!(entry.descriptor, Descriptor::Secret { .. })
                {
                    return Ok(());
                }
                let value = match &entry.descriptor {
                    Descriptor::Boolean
                    | Descriptor::Integer { .. }
                    | Descriptor::Number { .. } => value
                        .as_str()
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .unwrap_or_else(|| value.clone()),
                    Descriptor::Enum { .. } if key.ends_with(".language") => value
                        .as_str()
                        .and_then(super::language_code_of)
                        .map(Value::from)
                        .unwrap_or_else(|| value.clone()),
                    _ => value.clone(),
                };
                crate::settings::check(entry, &value, Actor::Assistant).map_err(|_| invalid())?;
                for section in &mut self.doc.sections {
                    if let Some(e) = section.settings.iter_mut().find(|e| &e.key == key) {
                        e.value = value.clone();
                    }
                }
                self.notice = Some(tr!(self.lang, settings_stage::REVIEW));
            }
        }
        Ok(())
    }
    async fn save(&mut self, event: Value) -> Result<(), String> {
        let key = event["key"]
            .as_str()
            .ok_or_else(|| mt!(workflows::settings::INVALID))?;
        if let Some(value) = event.get("value") {
            let result = self
                .host
                .update(Map::from_iter([(key.into(), value.clone())]), Actor::User)
                .await
                .map_err(|e| e.message)?;
            self.doc = result.document;
            if !result.applied {
                return Err(result
                    .results
                    .values()
                    .find_map(|r| r.message.clone())
                    .unwrap_or_default());
            }
        } else {
            self.host.action(key).await.map_err(|e| e.message)?;
            self.doc = self.host.document().await;
        }
        self.notice = Some(tr!(self.lang, settings_stage::SAVED));
        Ok(())
    }
}
#[async_trait]
impl Workflow for Settings {
    fn step(&self) -> Step {
        let title = tr!(self.lang, settings_stage::TITLE);
        if let Some(event) = &self.pending {
            let mut step = Step::new(
                "confirm",
                title.clone(),
                tr!(self.lang, settings_stage::REVIEW),
                Expect::Confirm {
                    title,
                    check: tr!(self.lang, settings_stage::REVIEW),
                    confirm: tr!(self.lang, settings_stage::CONFIRM),
                    cancel: tr!(self.lang, settings_stage::TITLE),
                    decline: true,
                    alt: None,
                },
            );
            if let Some(e) = event["key"].as_str().and_then(|k| self.doc.entry(k)) {
                let mut entry = e.clone();
                if !matches!(entry.descriptor, Descriptor::Secret { .. })
                    && let Some(v) = event.get("value")
                {
                    entry.value = v.clone();
                }
                step.body
                    .push(Node::trusted("settings-review", "settings").prop(
                        "document",
                        json!({"id":"review", "label":"", "settings":[entry]}),
                    ));
            }
            return step;
        }
        // Opened on one setting (a request that needs it, "show the X
        // setting"): its section alone, without the groups nor the other
        // sections, so nothing else competes with it.
        let focused = self.focus.as_deref().and_then(|key| {
            self.doc
                .sections
                .iter()
                .position(|s| s.settings.iter().any(|e| e.key == key))
        });
        let mut step = Step::new(
            if self.focus.is_some() {
                "edit"
            } else {
                "settings"
            },
            title,
            tr!(self.lang, settings_stage::SAY),
            Expect::Choice {
                options: if focused.is_some() {
                    Vec::new()
                } else {
                    GROUPS
                        .iter()
                        .map(|g| Opt::new(g, group_label(self.lang, g)))
                        .collect()
                },
            },
        );
        step.notice = self.notice.clone();
        step.notice_done =
            self.notice.as_deref() == Some(tr!(self.lang, settings_stage::SAVED).as_str());
        if let Some(i) = focused {
            // One setting, applied as it changes: OK closes, Cancel stays;
            // there is no step to go back to.
            step.can_back = false;
            step.can_finish = true;
            // The section's advanced settings stay hidden, but for the one
            // asked.
            let mut shown = self.doc.sections[i].clone();
            let advanced = shown.advanced_keys.clone();
            shown.settings.retain(|e| {
                Some(e.key.as_str()) == self.focus.as_deref() || !advanced.contains(&e.key)
            });
            step.after.push(
                Node::trusted(format!("settings-{i}"), "settings")
                    .prop("document", json!(shown))
                    .prop("editable", true)
                    .prop("focus", self.focus.clone().unwrap_or_default()),
            );
            return step;
        }
        step.after.push(
            Node::trusted("act-advanced", "button")
                .prop("label", tr!(self.lang, settings_stage::ADVANCED)),
        );
        for (i, section) in self.doc.sections.iter().enumerate() {
            let group = section
                .group
                .as_deref()
                .filter(|g| GROUPS.contains(g))
                .unwrap_or("advanced");
            if group != self.group || (section.advanced && !self.advanced) {
                continue;
            }
            let mut shown = section.clone();
            shown
                .settings
                .retain(|e| self.advanced || !section.advanced_keys.contains(&e.key));
            if shown.settings.is_empty() {
                continue;
            }
            step.after.push(
                Node::trusted(format!("settings-{i}"), "settings")
                    .prop("document", json!(shown))
                    .prop("editable", true)
                    .prop("focus", self.focus.clone().unwrap_or_default()),
            );
        }
        step
    }
    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        match input {
            Input::Choice(g) if GROUPS.contains(&g.as_str()) => {
                self.group = g;
                self.advanced = false;
                self.focus = None;
                self.notice = None;
            }
            // OK: what was changed is already saved; the view closes.
            Input::Action(a) if a == super::DONE_ACTION => {
                return Ok(Next::Done(json!({"status": "done"})));
            }
            Input::Action(a) if a == "advanced" => self.advanced = !self.advanced,
            Input::Action(a) if a == "decline" => self.pending = None,
            Input::Settings(event) => {
                let key = event["key"]
                    .as_str()
                    .ok_or_else(|| mt!(workflows::settings::INVALID))?;
                let fresh = self.host.document().await;
                let e = fresh
                    .entry(key)
                    .ok_or_else(|| mt!(workflows::settings::INVALID))?;
                let needs_confirm = e.confirm.is_some()
                    || matches!(e.descriptor, Descriptor::Action)
                    || matches!(&e.descriptor, Descriptor::Enum { options, .. } if options.iter().any(|o| json!(o.value) == event["value"] && o.confirm.is_some()));
                if needs_confirm {
                    self.doc = fresh;
                    self.pending = Some(event);
                } else {
                    self.save(event).await?;
                }
            }
            Input::Confirm(Some(_)) => {
                if let Some(event) = self.pending.take() {
                    self.save(event).await?;
                }
            }
            _ => return Err(mt!(workflows::settings::INVALID)),
        }
        Ok(Next::Show)
    }
    async fn fill(
        &mut self,
        _ctx: &Ctx<'_>,
        values: &Map<String, Value>,
    ) -> Result<Vec<String>, String> {
        let mut next = self.clone();
        next.doc = self.host.document().await;
        next.draft(values)?;
        *self = next;
        Ok(values.keys().cloned().collect())
    }
    fn slots(&self) -> Value {
        // Only navigation identifiers: never values or secrets in a model-facing view.
        json!({"group": self.group, "key": self.focus})
    }
    fn place_args(&self) -> Map<String, Value> {
        Map::from_iter([("group".into(), self.group.clone().into())])
    }
    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }
    fn back(&mut self) -> bool {
        let changed = self.pending.take().is_some() | self.focus.take().is_some();
        if changed {
            self.notice = None;
        }
        changed
    }
    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{MemorySettings, SettingsHost};
    use crate::stage::{
        Stage,
        protocol::{ClientMsg, EventName},
    };
    use crate::workflows::{Origin, Workflows, fake::FakeHost};

    async fn setup() -> (Arc<Stage>, Arc<Workflows>, Arc<MemorySettings>) {
        let mut doc = MemorySettings::sample();
        doc.sections[0].group = Some("assistant".into());
        doc.sections[0].advanced_keys = vec!["localApi.port".into()];
        let settings = Arc::new(MemorySettings::new(doc));
        let stage = Stage::new("en");
        let wf = Workflows::with(
            stage.clone(),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                host: settings.clone(),
            })],
            std::time::Duration::from_secs(600),
        );
        wf.start("settings", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        (stage, wf, settings)
    }
    pub(super) async fn click(stage: &Arc<Stage>, id: &str, name: EventName, value: Value) {
        stage.on_client(ClientMsg::Event {
            rev: stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    }
    #[tokio::test]
    async fn settings_clicks_are_trusted_but_model_answers_never_save() {
        let (stage, wf, settings) = setup().await;
        let scene = serde_json::to_value(stage.scene().unwrap()).unwrap();
        assert!(!scene.to_string().contains(r#""key":"localApi.port""#));
        assert!(stage.host_rejections().is_empty());
        click(
            &stage,
            "settings-0",
            EventName::Change,
            json!({"key":"localApi.port","value":50000}),
        )
        .await;
        assert_eq!(settings.value("localApi.port"), json!(47615));
        click(&stage, "act-advanced", EventName::Press, Value::Null).await;
        click(
            &stage,
            "settings-0",
            EventName::Change,
            json!({"key":"localApi.port","value":50000}),
        )
        .await;
        assert_eq!(settings.value("localApi.port"), json!(50000));
        wf.fill_spoken(&Map::from_iter([
            ("key".into(), json!("owner.voiceGate")),
            ("value".into(), json!(false)),
        ]))
        .await;
        assert_eq!(settings.value("owner.voiceGate"), json!(true));
        click(
            &stage,
            "settings-0",
            EventName::Change,
            json!({"key":"owner.voiceGate","value":false}),
        )
        .await;
        assert_eq!(settings.value("owner.voiceGate"), json!(false));
    }

    /// Opened on one setting: its section alone (its advanced settings
    /// hidden but for that one), no groups, no other section.
    #[tokio::test]
    async fn a_setting_asked_shows_its_section_alone() {
        let (stage, wf, _settings) = setup().await;
        wf.fill_spoken(&Map::from_iter([("key".into(), json!("owner.voiceGate"))]))
            .await;
        let scene = stage.scene().unwrap();
        let text = serde_json::to_value(&scene).unwrap().to_string();
        assert!(text.contains("owner.voiceGate"), "{text}");
        assert!(!text.contains(r#""key":"localApi.port""#), "{text}");
        assert!(scene.find("act-advanced").is_none());
        let status = wf.status().await.unwrap();
        assert_eq!(status["step"]["expects"]["options"], json!([]));
        // Applied as it changes: OK and Cancel, no Back, no Continue.
        assert!(scene.find("wf-done").is_some(), "{text}");
        assert!(scene.find("back").is_none(), "{text}");
        click(&stage, "wf-done", EventName::Press, json!(null)).await;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(wf.status().await.is_none());
    }
    #[tokio::test]
    async fn settings_drafts_prefill_without_applying_and_focus_reveals_advanced() {
        let (stage, wf, settings) = setup().await;
        wf.fill_spoken(&Map::from_iter([
            ("key".into(), json!("assistant.speak")),
            ("value".into(), json!("false")),
        ]))
        .await;
        assert_eq!(settings.value("assistant.speak"), json!(true));
        let text = serde_json::to_value(stage.scene().unwrap())
            .unwrap()
            .to_string();
        assert!(text.contains(&tr!(Lang::English, settings_stage::REVIEW)));
        wf.fill_spoken(&Map::from_iter([("key".into(), json!("localApi.port"))]))
            .await;
        assert!(
            serde_json::to_value(stage.scene().unwrap())
                .unwrap()
                .to_string()
                .contains("localApi.port")
        );
        assert_eq!(settings.document().await.revision, 1);
    }
    #[tokio::test]
    async fn back_leaves_the_settings_root() {
        let (_, _, host) = setup().await;
        let mut settings = Settings {
            doc: host.document().await,
            host,
            lang: Lang::English,
            group: "assistant".into(),
            advanced: false,
            focus: Some("assistant.speak".into()),
            pending: None,
            notice: None,
        };
        assert!(settings.back());
        assert!(!settings.back());
    }

    #[tokio::test]
    async fn settings_scene_fixture() {
        let (stage, _, _) = setup().await;
        let scene = json!({"type":"scene", "rev":1, "root":stage.scene().unwrap()});
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/stage_fixtures/server/settings.json");
        if std::env::var_os("STAGE_FIXTURES_WRITE").is_some() {
            std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap() + "\n").unwrap();
        } else {
            let saved: Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            assert_eq!(saved, scene);
        }
    }
    #[tokio::test]
    async fn a_forbidden_tool_patch_opens_the_control_and_applies_nothing() {
        let (stage, wf, settings) = setup().await;
        let dir = tempfile::tempdir().unwrap();
        let tools =
            crate::workflows::fake::stage_tools(stage.clone(), wf, &dir.path().join("queue"))
                .with_settings(settings.clone());
        let result = tools
            .run(
                "update_settings",
                json!({"changes":{"owner.voiceGate":false,"assistant.speak":false}})
                    .as_object()
                    .cloned(),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert_eq!(settings.value("owner.voiceGate"), json!(true));
        assert_eq!(settings.value("assistant.speak"), json!(true));
        assert!(
            serde_json::to_value(stage.scene().unwrap())
                .unwrap()
                .to_string()
                .contains(r#""focus":"owner.voiceGate""#)
        );
    }

    #[tokio::test]
    async fn a_declared_confirmation_requires_the_checked_click() {
        let mut doc = MemorySettings::sample();
        doc.sections[0].group = Some("assistant".into());
        doc.sections[0]
            .settings
            .iter_mut()
            .find(|e| e.key == "owner.voiceGate")
            .unwrap()
            .confirm = Some(crate::settings::Confirm::new(
            "settings.localApi.enabled.confirm",
            "",
        ));
        let settings = Arc::new(MemorySettings::new(doc));
        let stage = Stage::new("en");
        let wf = Workflows::with(
            stage.clone(),
            Arc::new(FakeHost::default()),
            vec![Arc::new(Def {
                host: settings.clone(),
            })],
            std::time::Duration::from_secs(600),
        );
        wf.start("settings", &Map::new(), Origin::Voice)
            .await
            .unwrap();
        click(
            &stage,
            "settings-0",
            EventName::Change,
            json!({"key":"owner.voiceGate","value":false}),
        )
        .await;
        assert_eq!(settings.value("owner.voiceGate"), json!(true));
        let _ = wf.press_spoken("confirm").await;
        assert_eq!(settings.value("owner.voiceGate"), json!(true));
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(settings.value("owner.voiceGate"), json!(true));
        click(&stage, "answer", EventName::Change, json!(true)).await;
        click(&stage, "answer", EventName::Press, json!("confirm")).await;
        assert_eq!(settings.value("owner.voiceGate"), json!(false));
        assert!(stage.host_rejections().is_empty());
    }
    #[tokio::test]
    async fn a_restricted_option_explains_the_click_even_when_the_entry_allows_assistant_changes() {
        let (stage, wf, settings) = setup().await;
        let dir = tempfile::tempdir().unwrap();
        let tools =
            crate::workflows::fake::stage_tools(stage.clone(), wf, &dir.path().join("queue"))
                .with_settings(settings.clone());
        let result = tools
            .run(
                "update_settings",
                json!({"changes":{"assistant.provider":"anthropic"}})
                    .as_object()
                    .cloned(),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert_eq!(settings.value("assistant.provider"), json!("local"));
        assert!(
            serde_json::to_value(stage.scene().unwrap())
                .unwrap()
                .to_string()
                .contains(&tr!(Lang::English, settings_stage::USER_ONLY))
        );
    }
}
