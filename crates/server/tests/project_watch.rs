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

//! End-to-end tests for starting and resuming a messaging project through
//! `new_project` -> `watch_discussion` with fake hosts:
//! - a WhatsApp project request offers to hand over to `watch_discussion` with
//!   site, person, voice, and goal resolved in code by `params`;
//! - an ambiguous person is asked on `wd-who` with a pre-filled input field
//!   and matching discussion buttons, and the discussion name is never saved
//!   on the project;
//! - "reply for me" / "reply with my voice automatically" preselects automatic
//!   replies leading to `wd-auto-confirm`, where nothing switches on until the
//!   trusted box-ticked confirm click (and a model cannot inject site/auto);
//! - resuming the WhatsApp project restarts `watch_discussion` with the saved
//!   site, voice id, and goal, asking the confirm click again for automatic
//!   replies;
//! - declining the watch offer continues as a standard intelligence project.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cs_engine::{ModelId, VoiceMeta};
use cs_server::SwitchOutcome;
use cs_server::brains::{
    Access, BrainChoice, BrainEntry, BrainModel, BrainsHost, BrainsReport, READY, SwitchOrigin,
};
use cs_server::discussion_watch::{AutoReplyGrant, WatchHost, WatchSpec};
use cs_server::projects::{Project, ProjectStore, ProjectWatch};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::studio::ApiResult;
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::new_project::{self, ProjectsHost};
use cs_server::workflows::{Origin, Workflows, watch_discussion};
use serde_json::{Map, Value, json};

fn voice_meta(id: &str, name: &str) -> VoiceMeta {
    VoiceMeta {
        id: id.into(),
        name: name.into(),
        language: "en".into(),
        model: ModelId::default(),
        ref_text: String::new(),
        ref_text_source: cs_engine::RefTextSource::None,
        created_unix: 0,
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

#[derive(Default)]
struct FakeBrains {
    switched: Mutex<Vec<BrainChoice>>,
}

#[async_trait]
impl BrainsHost for FakeBrains {
    async fn brains(&self) -> BrainsReport {
        BrainsReport {
            brains: vec![BrainEntry {
                provider: "claude-cli".into(),
                name: "Claude Code".into(),
                runs_on: "Anthropic's servers".into(),
                access: Access::Subscription,
                state: READY.into(),
                why: None,
                user_must: None,
                quota_resets_at: None,
                current: true,
                model: "sonnet".into(),
                effort: None,
                models_from: "claude-code-table".into(),
                models: vec![BrainModel {
                    id: "sonnet".into(),
                    name: Some("Claude Sonnet".into()),
                    note: None,
                    current: true,
                    efforts: Vec::new(),
                    default_effort: None,
                    recommended: true,
                    recommended_effort: None,
                    installed: None,
                    disk_bytes: None,
                    memory_bytes: None,
                    fit: None,
                    available_bytes: None,
                    unavailable: None,
                    earlier: false,
                    variants: Vec::new(),
                }],
            }],
            pending: None,
        }
    }

    async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        self.switched.lock().unwrap().push(c.clone());
        Ok(SwitchOutcome {
            provider: c.provider.clone(),
            provider_name: "Claude Code".into(),
            model: c.model.clone().unwrap_or_default(),
            effort: None,
            status: "switched".into(),
            say_now: String::new(),
        })
    }

    fn open_settings(&self) {}
}

struct FakeProjectsHost {
    store: ProjectStore,
    opened: Mutex<Vec<Project>>,
}

#[async_trait]
impl ProjectsHost for FakeProjectsHost {
    fn store(&self) -> &ProjectStore {
        &self.store
    }

    async fn developer_repository(&self) -> Option<PathBuf> {
        None
    }

    fn codes_with(&self, provider: &str) -> bool {
        matches!(provider, "codex-cli" | "claude-cli" | "agy-cli")
    }

    async fn opened(&self, project: &Project) {
        self.opened.lock().unwrap().push(project.clone());
    }

    fn open_projects(&self) {}
}

#[derive(Default)]
struct FakeWatchHost {
    active: AtomicBool,
    auto: AtomicBool,
    started: Mutex<Vec<WatchSpec>>,
    auto_started: Mutex<Vec<(WatchSpec, u32, u32)>>,
}

impl FakeWatchHost {
    fn auto_count(&self) -> usize {
        self.auto_started.lock().unwrap().len()
    }
}

#[async_trait]
impl WatchHost for FakeWatchHost {
    async fn start_watch(&self, spec: WatchSpec) -> ApiResult<()> {
        self.active.store(true, Ordering::SeqCst);
        self.auto.store(false, Ordering::SeqCst);
        self.started.lock().unwrap().push(spec);
        Ok(())
    }

    async fn start_auto_watch(&self, spec: WatchSpec, grant: AutoReplyGrant) -> ApiResult<()> {
        self.active.store(true, Ordering::SeqCst);
        self.auto.store(true, Ordering::SeqCst);
        self.auto_started
            .lock()
            .unwrap()
            .push((spec, grant.duration_mins(), grant.max_replies()));
        Ok(())
    }

    async fn stop_watch(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.auto.store(false, Ordering::SeqCst);
    }

    async fn is_watching(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    async fn is_auto_replying(&self) -> bool {
        self.auto.load(Ordering::SeqCst)
    }
}

struct Env {
    _dir: tempfile::TempDir,
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    projects: Arc<FakeProjectsHost>,
    watch: Arc<FakeWatchHost>,
    wf: Arc<Workflows>,
}

fn setup_lang(lang: &str, chats: Vec<&str>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = ProjectStore::new(dir.path());
    let stage = Stage::new(lang);
    let host = Arc::new(FakeHost::default());
    *host.chats.lock().unwrap() = Some(chats.into_iter().map(String::from).collect());
    *host.more_voices.lock().unwrap() = vec![
        voice_meta("v-bob", "Bob"),
        voice_meta("v-carol", "Carol"),
        voice_meta("v-john", "John"),
    ];
    let brains = Arc::new(FakeBrains::default());
    let projects = Arc::new(FakeProjectsHost {
        store: store.clone(),
        opened: Mutex::new(Vec::new()),
    });
    let watch = Arc::new(FakeWatchHost::default());
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(new_project::Def {
                brains,
                host: projects.clone(),
            }),
            Arc::new(watch_discussion::Def {
                watch: watch.clone(),
                projects: Some(store),
            }),
        ],
        Duration::from_secs(600),
    );
    Env {
        _dir: dir,
        stage,
        host,
        projects,
        watch,
        wf,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

impl Env {
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
    }

    async fn status(&self) -> Option<Value> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf.status().await
    }

    async fn step(&self) -> Option<String> {
        self.status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }

    async fn wait_for_step(&self, want: &str) -> Value {
        for _ in 0..100 {
            if let Some(st) = self.status().await
                && st["step"]["id"].as_str() == Some(want)
            {
                return st;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!(
            "timed out waiting for step {want:?}, current: {:?}",
            self.status().await
        );
    }

    fn scene_json(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
}

#[tokio::test]
async fn whatsapp_project_request_hands_over_to_watch_with_resolved_values() {
    let e = setup_lang("en", vec!["Alice", "Bob"]);
    let utterance = "Start a project: go to WhatsApp, use the voice of Bob, open the discussion with Alice, tell her I am busy until 6pm";

    let start =
        e.wf.start_for(new_project::NAME, &Map::new(), Origin::Voice, utterance)
            .await
            .unwrap();
    assert_eq!(start.view["step"]["id"], "project-watch", "{}", start.view);

    // Accepting the offer by voice hands over to watch_discussion with all resolved params.
    let accepted = e.wf.spoken("yes").await.expect("watch offer accepted");
    assert_eq!(accepted.view["done"], true, "{}", accepted.view);
    assert_eq!(accepted.view["result"]["watch"], true);

    // watch_discussion opens WhatsApp + Alice, matches Bob, and lands on wd-context
    // with ConfirmField pre-filled from the project's goal.
    let ctx_step = e.wait_for_step("wd-context").await;
    let prefilled = ctx_step["step"]["expects"]["fields"][0]["value"]
        .as_str()
        .unwrap();
    assert!(
        prefilled.contains("busy until 6pm"),
        "expected goal in context ConfirmField, got {prefilled:?}"
    );
    assert_eq!(
        *e.host.shown_site.lock().unwrap(),
        Some("web.whatsapp.com".into())
    );
    assert_eq!(*e.host.opened.lock().unwrap(), vec!["Alice".to_string()]);

    // Confirming context starts draft-only watching (no automatic replies).
    let done = e.wf.spoken("yes").await.expect("context confirmed");
    assert_eq!(done.view["done"], true, "{}", done.view);
    assert_eq!(e.watch.auto_count(), 0);
    let started = e.watch.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].site, "web.whatsapp.com");
    assert_eq!(started[0].discussion, "Alice");
    assert_eq!(started[0].voice_id, "v-bob");

    // Project recorded the site and voice id, never the discussion name.
    let saved = e.projects.store.find_named("WhatsApp").await.unwrap();
    assert_eq!(
        saved.watch,
        Some(ProjectWatch {
            site: "web.whatsapp.com".into(),
            voice_id: Some("v-bob".into()),
            prefer_auto: false,
        })
    );
}

#[tokio::test]
async fn ambiguous_person_asks_with_prefilled_field_and_never_saves_discussion_name() {
    let e = setup_lang("en", vec!["Alice Miller", "Alice Taylor", "Carol"]);
    let utterance = "Start a project: go to WhatsApp, use the voice of Bob, open the discussion with Alice, tell her I am busy";

    let start =
        e.wf.start_for(new_project::NAME, &Map::new(), Origin::Voice, utterance)
            .await
            .unwrap();
    assert_eq!(start.view["step"]["id"], "project-watch", "{}", start.view);

    e.click("answer", EventName::Select, json!("watch")).await;

    // Ambiguous "Alice" lands on wd-who with the input pre-filled with "Alice"
    // and buttons for the matching discussions.
    let who = e.wait_for_step("wd-who").await;
    assert_eq!(
        who["step"]["expects"]["value"], "Alice",
        "expected pre-filled understood name: {who}"
    );
    assert!(
        who["step"]["notice"]
            .as_str()
            .is_some_and(|n| !n.is_empty()),
        "expected ambiguity notice: {who}"
    );
    let scene = e.scene_json();
    assert!(scene.contains("Alice Miller"), "{scene}");
    assert!(scene.contains("Alice Taylor"), "{scene}");

    // Clicking the first match opens Alice Miller and moves straight to wd-context.
    e.click("act-row-0", EventName::Press, Value::Null).await;
    let ctx_step = e.wait_for_step("wd-context").await;
    assert_eq!(ctx_step["step"]["id"], "wd-context");

    let done = e.wf.spoken("yes").await.expect("context confirmed");
    assert_eq!(done.view["done"], true, "{}", done.view);
    let started = e.watch.started.lock().unwrap().clone();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].discussion, "Alice Miller");
    assert_eq!(started[0].voice_id, "v-bob");

    // Verify the project JSON on disk records site and voice id, never "Alice Miller".
    let saved = e.projects.store.find_named("WhatsApp").await.unwrap();
    let json_text = serde_json::to_string(&saved).unwrap();
    assert!(
        !json_text.contains("Alice Miller"),
        "discussion name must never be persisted on the project: {json_text}"
    );
    assert_eq!(
        saved.watch,
        Some(ProjectWatch {
            site: "web.whatsapp.com".into(),
            voice_id: Some("v-bob".into()),
            prefer_auto: false,
        })
    );
}

#[tokio::test]
async fn reply_for_me_leads_to_trusted_confirm_and_resuming_restarts_watch_reasking_confirm() {
    let e = setup_lang("en", vec!["Alice", "Bob"]);

    // 0. A model's guess without user words must never trigger a watch or auto-reply.
    let model_args = json!({
        "goal": "find real-estate listings",
        "site": "web.whatsapp.com",
        "auto_reply": true,
    });
    let non_msg =
        e.wf.start_for(
            new_project::NAME,
            model_args.as_object().unwrap(),
            Origin::Model,
            "Start a project: find real-estate listings",
        )
        .await
        .unwrap();
    assert_eq!(
        non_msg.view["step"]["id"], "project-name",
        "model args must not hijack a non-messaging project: {}",
        non_msg.view
    );
    e.wf.cancel(None).await.unwrap();

    // 1. User starts a WhatsApp project asking to reply for them.
    let utterance = "Start a project: go to WhatsApp, use the voice of Bob, open the discussion with Alice, reply for me, tell her I am busy until 6pm";
    let start =
        e.wf.start_for(new_project::NAME, &Map::new(), Origin::Voice, utterance)
            .await
            .unwrap();
    assert_eq!(start.view["step"]["id"], "project-watch", "{}", start.view);
    e.click("answer", EventName::Select, json!("watch")).await;

    // Lands on wd-context with automatic replies preselected (notice shown, nothing active yet).
    let _ = e.wait_for_step("wd-context").await;
    assert_eq!(e.watch.auto_count(), 0);
    assert!(!e.watch.is_watching().await);

    // Confirming context moves to wd-auto-confirm; nothing is on yet.
    let confirm = e.wf.spoken("yes").await.expect("context confirmed");
    assert_eq!(
        confirm.view["step"]["id"], "wd-auto-confirm",
        "{}",
        confirm.view
    );
    assert_eq!(e.watch.auto_count(), 0);
    assert!(!e.watch.is_watching().await);

    // Spoken confirmation, model answers, and unticked confirm clicks all refuse.
    let _ = e.wf.spoken("yes").await;
    let _ = e.wf.spoken("start automatic replies").await;
    let _ =
        e.wf.answer_from_model(
            None,
            Some("wd-auto-confirm"),
            Some(&json!("confirm")),
            None,
            None,
        )
        .await;
    let _ =
        e.wf.answer_from_model(None, Some("wd-auto-confirm"), None, None, Some("confirm"))
            .await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("wd-auto-confirm"));
    assert_eq!(e.watch.auto_count(), 0);
    assert!(!e.watch.is_watching().await);

    // Only a trusted click with the box ticked enables automatic replies.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await, None);
    assert_eq!(e.watch.auto_count(), 1);
    assert!(e.watch.is_auto_replying().await);

    let saved = e.projects.store.find_named("WhatsApp").await.unwrap();
    assert_eq!(
        saved.watch,
        Some(ProjectWatch {
            site: "web.whatsapp.com".into(),
            voice_id: Some("v-bob".into()),
            prefer_auto: true,
        })
    );

    // 2. Stop watching, keep WhatsApp open to Alice, and resume the WhatsApp project.
    e.watch.stop_watch().await;
    *e.host.open_chat.lock().unwrap() = Some("Alice".into());
    let resumed =
        e.wf.start_for(
            new_project::NAME,
            &Map::new(),
            Origin::Voice,
            "resume the WhatsApp project",
        )
        .await
        .unwrap();
    assert_eq!(resumed.view["done"], true, "{}", resumed.view);
    assert_eq!(resumed.view["result"]["status"], "resumed");
    assert_eq!(resumed.view["result"]["watch"], true);

    // watch_discussion restarts with the same voice (v-bob skipped!) and saved context.
    let ctx_again = e.wait_for_step("wd-context").await;
    assert!(
        ctx_again["step"]["expects"]["fields"][0]["value"]
            .as_str()
            .unwrap()
            .contains("busy until 6pm"),
        "{ctx_again}"
    );
    // Still nothing enabled automatically on resume.
    assert_eq!(e.watch.auto_count(), 1);
    assert!(!e.watch.is_watching().await);

    // Confirming context again asks the trusted auto-reply confirm again.
    let confirm_again = e.wf.spoken("yes").await.expect("context confirmed again");
    assert_eq!(confirm_again.view["step"]["id"], "wd-auto-confirm");
    assert_eq!(e.watch.auto_count(), 1);
    assert!(!e.watch.is_watching().await);

    // Trusted box-ticked click starts automatic replies again with the same voice id.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await, None);
    assert_eq!(e.watch.auto_count(), 2);
    let autos = e.watch.auto_started.lock().unwrap();
    assert_eq!(autos[1].0.site, "web.whatsapp.com");
    assert_eq!(autos[1].0.voice_id, "v-bob");
    assert_eq!(autos[1].0.discussion, "Alice");
}

#[tokio::test]
async fn declining_watch_offer_continues_as_standard_project() {
    let e = setup_lang("en", vec!["Alice"]);
    let utterance = "Start a project: go to WhatsApp, build a summary helper";
    let start =
        e.wf.start_for(new_project::NAME, &Map::new(), Origin::Voice, utterance)
            .await
            .unwrap();
    assert_eq!(start.view["step"]["id"], "project-watch", "{}", start.view);

    // Declining hands control back to the standard project-name -> project-brain flow.
    e.click("answer", EventName::Select, json!("brain")).await;
    assert_eq!(e.step().await.as_deref(), Some("project-name"));
    let brain = e.wf.spoken("yes").await.expect("name confirmed");
    assert_eq!(brain.view["step"]["id"], "project-brain");
    let done = e.wf.spoken("Claude Code").await.expect("brain chosen");
    assert_eq!(done.view["done"], true, "{}", done.view);

    let list = e.projects.store.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].watch, None);
    assert!(e.watch.started.lock().unwrap().is_empty());
}

#[tokio::test]
async fn french_request_with_my_voice_asks_the_voice_and_requires_confirm() {
    let e = setup_lang("fr", vec!["Alice", "Bob"]);
    *e.host.assistant.lock().unwrap() = Some("v-john".into());

    let utterance = "Démarre un projet : va sur WhatsApp, réponds avec ma voix automatiquement à chaque message d'Alice, dis-lui que je suis en réunion";
    let start =
        e.wf.start_for(new_project::NAME, &Map::new(), Origin::Voice, utterance)
            .await
            .unwrap();
    assert_eq!(start.view["step"]["id"], "project-watch", "{}", start.view);

    let accepted = e.wf.spoken("oui").await.expect("watch offer accepted");
    assert_eq!(accepted.view["done"], true, "{}", accepted.view);

    // "Avec ma voix": which clone is the user's is not known, the
    // assistant's voice is not taken for it: asked.
    let _ = e.wait_for_step("wd-voice").await;
    e.click("answer", EventName::Select, json!("v-john")).await;
    let _ = e.wait_for_step("wd-context").await;
    let confirm = e.wf.spoken("oui").await.expect("context confirmed");
    assert_eq!(confirm.view["step"]["id"], "wd-auto-confirm");
    assert_eq!(e.watch.auto_count(), 0);

    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await, None);
    assert_eq!(e.watch.auto_count(), 1);
    let autos = e.watch.auto_started.lock().unwrap();
    assert_eq!(autos[0].0.voice_id, "v-john");
    assert_eq!(autos[0].0.discussion, "Alice");
}
