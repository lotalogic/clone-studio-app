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

//! `edit_watch`: started when the user clicks Edit on the active discussion
//! watch / automatic-reply strip on the stage.
//!
//! Lets the user edit the reply instructions (prompt) and/or pick a different
//! voice in place without stopping the watcher or changing the discussion,
//! site, or automatic-reply bounds. Started by the user's trusted strip click
//! only (`requested_by_user = false`, never callable by a model).

use std::sync::Arc;

use async_trait::async_trait;
use cs_engine::VoiceMeta;
use cs_lang::{Lang, mt, tr};
use serde_json::{Map, Value, json};

use super::{Ctx, Expect, Field, Input, Next, Opt, Step, Workflow, WorkflowDef};
use crate::discussion_watch::{WatchHost, WatchUpdate};
use crate::stage::protocol::Node;

pub const NAME: &str = "edit_watch";

pub struct Def {
    pub watch: Arc<dyn WatchHost>,
}

fn order_voices(voices: Vec<VoiceMeta>, current_id: &str) -> Vec<VoiceMeta> {
    crate::current::ordered(
        voices,
        &[(crate::current::Role::InUse, &|v: &VoiceMeta| {
            v.id == current_id
        })],
    )
}

#[async_trait]
impl WorkflowDef for Def {
    /// Started by the host's Edit button on the work strip only; never by a model.
    fn requested_by_user(&self) -> bool {
        false
    }
    async fn model_start(&self) -> crate::ApiResult<()> {
        Err(crate::ApiError::invalid(mt!(
            workflows::edit_watch::USER_ONLY
        )))
    }
    fn recorded(&self) -> bool {
        false
    }
    fn name(&self) -> &'static str {
        NAME
    }
    fn description(&self) -> String {
        mt!(workflows::edit_watch::DESCRIPTION)
    }
    fn args_help(&self) -> String {
        mt!(workflows::edit_watch::ARGS)
    }
    async fn start(
        &self,
        ctx: &Ctx<'_>,
        _args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        let lang = ctx.lang;
        let Some(spec) = self.watch.active_spec().await else {
            return Err(tr!(lang, watch_discussion::edit::INACTIVE));
        };
        let assistant = ctx.host.assistant_voice().await;
        let voices = order_voices(ctx.host.voices().await, &spec.voice_id);
        let assistant_model = assistant
            .as_deref()
            .and_then(|id| voices.iter().find(|v| v.id == id))
            .map(|v| v.model);
        let voice_guard = super::VoiceModelGuard::for_models(
            &**ctx.host,
            assistant_model,
            voices.iter().map(|v| v.model),
        );
        Ok(Box::new(Run {
            watch: self.watch.clone(),
            lang,
            discussion: spec.discussion,
            site: spec.site,
            voice_id: spec.voice_id,
            voice_name: spec.voice_name,
            context: spec.context,
            voices,
            voice_guard,
            at: At::Edit,
            notice: None,
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Edit,
    Voice,
}

struct Run {
    watch: Arc<dyn WatchHost>,
    lang: Lang,
    discussion: String,
    site: String,
    voice_id: String,
    voice_name: String,
    context: String,
    voices: Vec<VoiceMeta>,
    voice_guard: super::VoiceModelGuard,
    at: At,
    notice: Option<String>,
}

impl Run {
    fn voice_options(&self) -> Vec<Opt> {
        let multi_name = |name: &str| {
            let key = cs_engine::voices::voice_name_key(name);
            self.voices
                .iter()
                .filter(|v| cs_engine::voices::voice_name_key(&v.name) == key)
                .count()
                > 1
        };
        let mut pool: Vec<&VoiceMeta> = self.voices.iter().collect();
        pool.sort_by_key(|v| !self.voice_guard.allows(v.model));
        let disabled_reason = self.voice_guard.disabled_reason(self.lang);
        pool.into_iter()
            .map(|v| {
                let mut o = Opt::new(&v.id, &v.name);
                let allowed = self.voice_guard.allows(v.model);
                if multi_name(&v.name) || !allowed {
                    o = o.describe(v.model.display_name());
                }
                if v.id == self.voice_id {
                    o = o.current(crate::current::Role::InUse);
                }
                if !allowed {
                    o = o.disabled(disabled_reason.clone());
                }
                o
            })
            .collect()
    }
}

#[async_trait]
impl Workflow for Run {
    fn step(&self) -> Step {
        let lang = self.lang;
        let title = tr!(lang, watch_discussion::edit::TITLE);
        match self.at {
            At::Edit => {
                let field = Field::text("context", tr!(lang, watch_discussion::CONTEXT_LABEL))
                    .value(self.context.clone());
                let mut s = Step::new(
                    "ew-edit",
                    title,
                    tr!(lang, watch_discussion::edit::SAY),
                    Expect::Form {
                        fields: vec![field],
                        submit: tr!(lang, watch_discussion::edit::SAVE),
                    },
                );
                s.can_back = false;
                s.uses_page = true;
                s.dictation = true;
                s.notice = self.notice.clone();
                let site_label = crate::messaging_sites::label(&self.site);
                s.body.push(
                    Node::trusted("ew-discussion", "text")
                        .prop(
                            "text",
                            tr!(
                                lang,
                                watch_discussion::auto::FACT_DISCUSSION,
                                name = self.discussion,
                                site = site_label
                            ),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                s.body.push(
                    Node::trusted("ew-voice", "text")
                        .prop(
                            "text",
                            tr!(
                                lang,
                                watch_discussion::auto::FACT_VOICE,
                                voice = self.voice_name
                            ),
                        )
                        .prop("tone", "muted")
                        .prop("size", "sm"),
                );
                if !self.voices.is_empty() {
                    s.after.push(
                        Node::trusted("ew-actions", "stack")
                            .prop("direction", "row")
                            .prop("gap", "sm")
                            .child(
                                Node::trusted("act-voice", "button")
                                    .prop("label", tr!(lang, watch_discussion::edit::CHANGE_VOICE))
                                    .prop("tone", "secondary"),
                            ),
                    );
                }
                s
            }
            At::Voice => {
                let mut s = Step::new(
                    "ew-voice-pick",
                    title,
                    tr!(lang, watch_discussion::VOICE),
                    Expect::Choice {
                        options: self.voice_options(),
                    },
                );
                s.can_back = true;
                s.uses_page = true;
                s.notice = self.notice.clone();
                s
            }
        }
    }

    async fn answer(&mut self, _ctx: &Ctx<'_>, input: Input) -> Result<Next, String> {
        let lang = self.lang;
        self.notice = None;
        match (self.at, input) {
            (At::Edit, Input::Action(a)) if a == "voice" => {
                self.at = At::Voice;
                Ok(Next::Show)
            }
            (At::Edit, Input::Form(values)) => {
                let next_ctx = values
                    .get("context")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("")
                    .chars()
                    .take(600)
                    .collect::<String>();
                let context = if next_ctx.is_empty() {
                    self.context.clone()
                } else {
                    next_ctx
                };
                self.context = context.clone();
                let update = WatchUpdate {
                    voice_id: self.voice_id.clone(),
                    voice_name: self.voice_name.clone(),
                    context,
                };
                self.watch
                    .update_watch(update)
                    .await
                    .map_err(|e| e.shown(lang))?;
                Ok(Next::Done(json!({
                    "updated": true,
                    "say": tr!(lang, watch_discussion::edit::SAVED),
                })))
            }
            (At::Edit, Input::Text(raw)) => {
                let t = raw.trim();
                if !t.is_empty() {
                    self.context = t.chars().take(600).collect();
                }
                Ok(Next::Show)
            }
            (At::Voice, Input::Choice(id)) => {
                if let Some(v) = self.voices.iter().find(|v| v.id == id) {
                    if !self.voice_guard.allows(v.model) {
                        return Err(self.voice_guard.refused_reason(lang));
                    }
                    self.voice_id = v.id.clone();
                    self.voice_name = v.name.clone();
                    let current = self.voice_id.clone();
                    self.voices = order_voices(std::mem::take(&mut self.voices), &current);
                }
                self.at = At::Edit;
                Ok(Next::Show)
            }
            _ => Ok(Next::Show),
        }
    }

    fn back(&mut self) -> bool {
        if self.at == At::Voice {
            self.at = At::Edit;
            true
        } else {
            false
        }
    }

    fn uses_page(&self) -> bool {
        true
    }

    async fn progress(&mut self, _: &Ctx<'_>) -> Next {
        Next::Show
    }

    async fn cleanup(&mut self, _: &Ctx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ApiResult;
    use crate::discussion_watch::{AutoReplyGrant, WatchSpec};
    use crate::stage::Stage;
    use crate::stage::protocol::{ClientMsg, EventName};
    use crate::workflows::{Origin, Workflows};
    use cs_engine::{ModelId, VoiceMeta};
    use std::sync::Mutex;
    use std::time::Duration;

    struct FakeWatch {
        spec: Mutex<Option<WatchSpec>>,
    }

    #[async_trait]
    impl WatchHost for FakeWatch {
        async fn start_watch(&self, spec: WatchSpec) -> ApiResult<()> {
            *self.spec.lock().unwrap() = Some(spec);
            Ok(())
        }
        async fn start_auto_watch(&self, spec: WatchSpec, _g: AutoReplyGrant) -> ApiResult<()> {
            *self.spec.lock().unwrap() = Some(spec);
            Ok(())
        }
        async fn active_spec(&self) -> Option<WatchSpec> {
            self.spec.lock().unwrap().clone()
        }
        async fn update_watch(&self, update: WatchUpdate) -> ApiResult<()> {
            let mut g = self.spec.lock().unwrap();
            let s = g.as_mut().unwrap();
            s.voice_id = update.voice_id;
            s.voice_name = update.voice_name;
            s.context = update.context;
            Ok(())
        }
        async fn stop_watch(&self) {}
        async fn is_watching(&self) -> bool {
            self.spec.lock().unwrap().is_some()
        }
    }

    fn fake_voice(id: &str, name: &str, created_unix: u64) -> VoiceMeta {
        VoiceMeta {
            id: id.into(),
            name: name.into(),
            language: "fr".into(),
            model: ModelId::default(),
            ref_text: String::new(),
            ref_text_source: cs_engine::RefTextSource::None,
            created_unix,
            engine: String::new(),
            source: None,
            cleaning: None,
            conditions: None,
            tuning: None,
            reference_level: None,
            output_level: None,
            original: None,
            clone_secs: None,
            original_dropped: false,
        }
    }

    #[tokio::test]
    async fn edits_voice_and_prompt_in_place_without_changing_discussion() {
        let watch = Arc::new(FakeWatch {
            spec: Mutex::new(Some(WatchSpec {
                site: "web.whatsapp.com".into(),
                discussion: "Alice".into(),
                voice_id: "v1".into(),
                voice_name: "Voice One".into(),
                context: "Old prompt".into(),
                lang: Lang::French,
            })),
        });
        let stage = Stage::new("fr");
        let host = Arc::new(crate::workflows::fake::FakeHost::default());
        *host.more_voices.lock().unwrap() = vec![
            fake_voice("v1", "Voice One", 1),
            fake_voice("v2", "Voice Two", 2),
        ];
        let wf = Workflows::with(
            stage.clone(),
            host,
            vec![Arc::new(Def {
                watch: watch.clone(),
            })],
            Duration::from_secs(60),
        );
        // Never callable by a model.
        assert!(
            wf.start(NAME, &Map::new(), Origin::Model).await.is_err(),
            "model must not start edit_watch"
        );
        let out = wf.start(NAME, &Map::new(), Origin::Click).await.unwrap();
        assert_eq!(out.view["step"]["id"], "ew-edit");

        let click = |id: &str, name: EventName, value: Value| {
            stage.on_client(ClientMsg::Event {
                rev: stage.rev(),
                id: id.into(),
                name,
                value: Some(value),
            });
        };
        // Open voice picker, choose v2, return to edit form.
        click("act-voice", EventName::Press, Value::Null);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(wf.status().await.unwrap()["step"]["id"], "ew-voice-pick");
        click("answer", EventName::Select, json!("v2"));
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(wf.status().await.unwrap()["step"]["id"], "ew-edit");

        // Submit updated instructions.
        click(
            "answer",
            EventName::Submit,
            json!({"context": "Be brief and polite."}),
        );
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert!(wf.status().await.is_none());

        let updated = watch.spec.lock().unwrap().clone().unwrap();
        assert_eq!(updated.discussion, "Alice");
        assert_eq!(updated.site, "web.whatsapp.com");
        assert_eq!(updated.voice_id, "v2");
        assert_eq!(updated.voice_name, "Voice Two");
        assert_eq!(updated.context, "Be brief and polite.");
    }
}
