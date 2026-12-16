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

//! End-to-end tests for the `outreach` campaign workflow and batch runner with
//! fake hosts:
//! - CSV parsing (`,` and `;`, header detection, empty / unreadable refusal).
//! - One-time tool-less template drafting (no contact data reaches the drafter
//!   or `slots()`), placeholder filling in code.
//! - Default mode: per-contact discussion open, editable filled message,
//!   hand-over to `send_voice_message` (voice) or `outreach-text-confirm`
//!   (text), nothing sent without a trusted click, and "Next" / "Skip" / "Stop".
//! - Batch mode: bounds (20 default, 100 max) and pace (>= 2 min) verified
//!   with a paused Tokio clock; work strip progress and Stop; cancellation.
//! - Security refusals: voice, model arguments, model answers/actions,
//!   unticked clicks, MCP tools, settings, and model-injected file paths are
//!   all refused; `resumable()` is false.
//! - Project hand-over: starting a WhatsApp project to contact people from a
//!   CSV file hands over to `outreach` with `goal` and `site` filled.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cs_engine::{ModelId, VoiceMeta};
use cs_server::brains::{
    Access, BrainChoice, BrainEntry, BrainModel, BrainsHost, BrainsReport, READY, SwitchOrigin,
};
use cs_server::outreach::{
    BATCH_CONTACTS_DEFAULT, BATCH_PACE_MIN_SECS, BatchGrant, BatchProgress, BatchSendError,
    BatchSender, BatchSink, BatchSpec, BatchStopReason, Contact, CsvError, OutreachForm,
    OutreachHost, TemplateRequest, build_template_prompt, fill_template, parse_contacts_csv,
    read_contacts_csv, run_batch,
};
use cs_server::projects::{Project, ProjectStore};
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::stage::{Consent, Stage};
use cs_server::studio::ApiResult;
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::new_project::{self, ProjectsHost};
use cs_server::workflows::selection::{Item, Kind, Selection};
use cs_server::workflows::voice_message::{
    Form, MessageTarget, MessageVoice, NotSent, Sent, VoiceMessageHost,
};
use cs_server::workflows::{Origin, WorkflowDef, Workflows, outreach, voice_message};
use cs_server::{SwitchOutcome, TOOL_NAMES};
use serde_json::{Map, Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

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

fn msg_voice(id: &str, name: &str) -> MessageVoice {
    MessageVoice {
        id: id.into(),
        name: name.into(),
        someone_else: false,
        model: None,
    }
}

#[derive(Default)]
struct FakeMessages {
    voices: Vec<MessageVoice>,
    calls: Mutex<Vec<String>>,
}

impl FakeMessages {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl VoiceMessageHost for FakeMessages {
    async fn target(&self, _r: Option<&str>, _c: Option<&str>) -> ApiResult<MessageTarget> {
        Ok(MessageTarget {
            site: "web.whatsapp.com".into(),
            url: "https://web.whatsapp.com/".into(),
            chat: Some("Alice Taylor".into()),
            record_pin: "pin-rec".into(),
            chat_pin: Some("pin-chat".into()),
            box_pin: Some("pin-box".into()),
        })
    }
    async fn voices(&self) -> Vec<MessageVoice> {
        self.voices.clone()
    }
    async fn session_voice(&self) -> Option<String> {
        None
    }
    async fn generate(&self, voice_id: &str, text: &str) -> ApiResult<f64> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("gen:{voice_id}:{text}"));
        Ok(3.5)
    }
    async fn show_stage(&self, _on: bool) {}
    async fn send(
        &self,
        _target: &MessageTarget,
        _send_label: Option<&str>,
        form: Form,
        _consent: &Consent,
        _stop: CancellationToken,
    ) -> Result<Sent, NotSent> {
        self.calls.lock().unwrap().push(format!("send:{form:?}"));
        Ok(Sent {
            secs: 3.5,
            verified: true,
        })
    }
    async fn discard(&self) {}
}

struct FakeOutreachHost {
    stage: Arc<Stage>,
    template_reply: Mutex<String>,
    draft_requests: Mutex<Vec<TemplateRequest>>,
    text_sends: Mutex<Vec<(String, String, String)>>,
    batch_started: Mutex<Vec<(BatchSpec, u32, u64)>>,
    captured_grant: Mutex<Option<BatchGrant>>,
    running: AtomicBool,
}

impl FakeOutreachHost {
    fn new(stage: Arc<Stage>, reply: &str) -> Self {
        Self {
            stage,
            template_reply: Mutex::new(reply.into()),
            draft_requests: Mutex::new(Vec::new()),
            text_sends: Mutex::new(Vec::new()),
            batch_started: Mutex::new(Vec::new()),
            captured_grant: Mutex::new(None),
            running: AtomicBool::new(false),
        }
    }

    fn batch_count(&self) -> usize {
        self.batch_started.lock().unwrap().len()
    }

    fn take_grant(&self) -> BatchGrant {
        self.captured_grant
            .lock()
            .unwrap()
            .take()
            .expect("trusted click must have produced a BatchGrant")
    }
}

#[async_trait]
impl OutreachHost for FakeOutreachHost {
    async fn draft_template(
        &self,
        req: &TemplateRequest,
        _stop: &CancellationToken,
    ) -> Result<String, String> {
        self.draft_requests.lock().unwrap().push(req.clone());
        Ok(self.template_reply.lock().unwrap().clone())
    }

    async fn send_text(
        &self,
        site: &str,
        discussion: &str,
        text: &str,
        _consent: &Consent,
        _stop: &CancellationToken,
    ) -> Result<(), String> {
        self.text_sends.lock().unwrap().push((
            site.to_string(),
            discussion.to_string(),
            text.to_string(),
        ));
        Ok(())
    }

    async fn start_batch(&self, spec: BatchSpec, grant: BatchGrant) -> ApiResult<()> {
        self.running.store(true, Ordering::SeqCst);
        let site_label = cs_server::messaging_sites::label(&spec.site);
        let limit = (spec.contacts.len() as u32).min(grant.max_contacts());
        self.stage.set_work_with_stop(
            Some(format!("Outreach: 0 / {limit} ({site_label})")),
            Some(0.0),
            Some("Stop".into()),
        );
        self.batch_started
            .lock()
            .unwrap()
            .push((spec, grant.max_contacts(), grant.pace_secs()));
        *self.captured_grant.lock().unwrap() = Some(grant);
        Ok(())
    }

    async fn stop_batch(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.stage.set_work_with_stop(None, None, None);
    }

    async fn is_batch_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct FakeBrains;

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
    async fn opened(&self, _project: &Project) {}
    fn open_projects(&self) {}
}

struct Env {
    _dir: tempfile::TempDir,
    stage: Arc<Stage>,
    _host: Arc<FakeHost>,
    msgs: Arc<FakeMessages>,
    outreach: Arc<FakeOutreachHost>,
    wf: Arc<Workflows>,
}

fn setup(lang: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let store = ProjectStore::new(dir.path());
    let stage = Stage::new(lang);
    let host = Arc::new(FakeHost::default());
    *host.chats.lock().unwrap() = Some(vec![
        "Alice Taylor".into(),
        "Bob Miller".into(),
        "Carol Smith".into(),
    ]);
    *host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    *host.more_voices.lock().unwrap() =
        vec![voice_meta("v-bob", "Bob"), voice_meta("v-carol", "Carol")];
    let msgs = Arc::new(FakeMessages {
        voices: vec![msg_voice("v-bob", "Bob"), msg_voice("v-carol", "Carol")],
        ..Default::default()
    });
    let outreach_host = Arc::new(FakeOutreachHost::new(
        stage.clone(),
        "Hello {first_name}, would you like to learn about our product at Acme?",
    ));
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(outreach::Def::new(outreach_host.clone())),
            Arc::new(voice_message::Def::new(msgs.clone())),
            Arc::new(new_project::Def {
                brains: Arc::new(FakeBrains),
                host: Arc::new(FakeProjectsHost { store }),
            }),
        ],
        Duration::from_secs(600),
    );
    Env {
        _dir: dir,
        stage,
        _host: host,
        msgs,
        outreach: outreach_host,
        wf,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
}

impl Env {
    fn write_csv(&self, name: &str, content: &str) -> PathBuf {
        let p = self._dir.path().join(name);
        std::fs::write(&p, content).unwrap();
        p
    }

    fn select_file(&self, path: &std::path::Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.stage.set_selection(Some(Selection::new(vec![Item {
            path: path.to_path_buf(),
            name,
            kind: Kind::Text,
            size: Some(64),
            duration: None,
        }])));
    }

    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
    }

    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }

    async fn wait_for_step(&self, want: &str) -> Value {
        for _ in 0..100 {
            let refused = self.stage.host_rejections();
            assert!(refused.is_empty(), "{refused:?}");
            if let Some(st) = self.wf.status().await
                && st["step"]["id"].as_str() == Some(want)
            {
                return st;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!(
            "timed out waiting for step {want:?}, current: {:?}",
            self.wf.status().await
        );
    }

    fn scene_json(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }

    fn voice_sends(&self) -> usize {
        self.msgs
            .calls()
            .iter()
            .filter(|c| c.starts_with("send"))
            .count()
    }
}

#[test]
fn csv_parsing_handles_delimiters_headers_and_refusals() {
    let comma = "First Name,Last Name,Phone,Handle,Site,Company\n\
                 Alice,Taylor,+33 6 00 00 00 01,@alice,WhatsApp,Acme\n\
                 Bob,Miller,+33 6 00 00 00 02,@bob,whatsapp,ExampleCorp\n";
    let parsed = parse_contacts_csv(comma, cs_lang::Lang::English).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].greeting_name(), "Alice");
    assert_eq!(parsed[0].full_name(), "Alice Taylor");
    assert_eq!(parsed[0].phone, "+33 6 00 00 00 01");
    assert_eq!(parsed[0].handle, "@alice");
    assert_eq!(parsed[0].site.as_deref(), Some("web.whatsapp.com"));

    let semi = "Prénom;Nom;Téléphone;Site\n\
                Alice;Taylor;+33 6 00 00 00 01;WhatsApp\n\
                Bob;Miller;+33 6 00 00 00 02;WhatsApp\n";
    let parsed_fr = parse_contacts_csv(semi, cs_lang::Lang::French).unwrap();
    assert_eq!(parsed_fr.len(), 2);
    assert_eq!(parsed_fr[0].first_name, "Alice");
    assert_eq!(parsed_fr[0].last_name, "Taylor");
    assert_eq!(parsed_fr[0].name, "Alice Taylor");

    assert_eq!(
        parse_contacts_csv("", cs_lang::Lang::English),
        Err(CsvError::Empty)
    );
    assert_eq!(
        parse_contacts_csv("name,phone\n,\n", cs_lang::Lang::English),
        Err(CsvError::Empty)
    );
    assert_eq!(
        read_contacts_csv(
            std::path::Path::new("/definitely/missing/contacts.csv"),
            cs_lang::Lang::English
        ),
        Err(CsvError::Unreadable)
    );
}

#[test]
fn placeholders_filled_in_code_and_prompt_holds_no_contact_data() {
    let req = TemplateRequest {
        lang: cs_lang::Lang::English,
        goal: "Introduce our Acme product and ask if they have questions".into(),
        form: OutreachForm::Voice,
        has_company: true,
    };
    let (sys, user) = build_template_prompt(&req);
    assert!(sys.contains("{first_name}"));
    assert!(user.contains("Acme"));
    assert!(!user.contains("Alice"));
    assert!(!user.contains("+33 6 00 00 00 01"));

    let alice = Contact {
        name: "Alice Taylor".into(),
        first_name: "Alice".into(),
        last_name: "Taylor".into(),
        phone: "+33 6 00 00 00 01".into(),
        handle: "@alice".into(),
        site: Some("web.whatsapp.com".into()),
        company: "ExampleCo".into(),
    };
    let filled = fill_template("Hi {first_name} from {company}, this is Acme!", &alice);
    assert_eq!(filled, "Hi Alice from ExampleCo, this is Acme!");
}

#[tokio::test]
async fn default_voice_mode_sends_nothing_without_click_and_supports_skip_and_stop() {
    let e = setup("en");
    let csv = e.write_csv(
        "contacts.csv",
        "First Name,Last Name,Phone,Site\n\
         Alice,Taylor,+33 6 00 00 00 01,WhatsApp\n\
         Bob,Miller,+33 6 00 00 00 02,WhatsApp\n\
         Carol,Smith,+33 6 00 00 00 03,WhatsApp\n",
    );
    e.select_file(&csv);

    let start = json!({
        "selection": true,
        "site": "whatsapp",
        "form": "voice",
        "voice": "Bob",
        "goal": "Introduce Acme products",
    });
    e.wf.start(outreach::NAME, start.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("outreach-goal"));

    // Confirm goal -> tool-less template drafted with NO contact data.
    let _ = e.wf.spoken("yes").await.expect("goal confirmed");
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-template"));
    assert_eq!(e.outreach.draft_requests.lock().unwrap().len(), 1);
    let slots = e.wf.status().await.unwrap().to_string();
    assert!(
        !slots.contains("Alice"),
        "slots must never leak contact names: {slots}"
    );
    assert!(
        !slots.contains("+33 6 00 00 00 01"),
        "slots must never leak phones"
    );

    // Edit template and start contact-by-contact review.
    e.click(
        "answer",
        EventName::Submit,
        json!({"template": "Hi {first_name}, interested in Acme?"}),
    )
    .await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-contact"));
    let contact_scene = e.scene_json();
    assert!(contact_scene.contains("Hi Alice, interested in Acme?"));
    assert_eq!(e.voice_sends(), 0, "opening contact must not send");

    // Click "Send as a voice message" -> hands over to send_voice_message confirm.
    e.click(
        "answer",
        EventName::Submit,
        json!({"message": "Hi Alice, interested in Acme?"}),
    )
    .await;
    e.wait_for_step("vm-confirm").await;
    assert_eq!(
        e.voice_sends(),
        0,
        "hand-over must not send before trusted click"
    );

    // Unticked confirm click refuses.
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.voice_sends(), 0);

    // Ticked confirm click sends Alice's voice message and returns to outreach for Bob.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    e.wait_for_step("outreach-contact").await;
    assert_eq!(e.voice_sends(), 1);
    assert!(e.scene_json().contains("Hi Bob, interested in Acme?"));

    // Skip Bob -> moves to Carol without sending.
    e.click("act-skip", EventName::Press, Value::Null).await;
    settle().await;
    assert_eq!(e.voice_sends(), 1);
    assert_eq!(e.step().await.as_deref(), Some("outreach-contact"));
    assert!(e.scene_json().contains("Hi Carol, interested in Acme?"));

    // Stop on Carol -> ends campaign without sending Carol.
    e.click("act-stop", EventName::Press, Value::Null).await;
    assert_eq!(e.step().await, None);
    assert_eq!(e.voice_sends(), 1);
}

#[tokio::test]
async fn default_text_mode_requires_trusted_confirm_click() {
    let e = setup("en");
    let csv = e.write_csv(
        "contacts.csv",
        "First Name,Phone,Site\nAlice,+33 6 00 00 00 01,WhatsApp\n",
    );
    e.select_file(&csv);

    let start = json!({
        "selection": true,
        "site": "whatsapp",
        "form": "text",
        "goal": "Introduce Acme",
    });
    e.wf.start(outreach::NAME, start.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    let _ = e.wf.spoken("yes").await.unwrap();
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-template"));

    e.click(
        "answer",
        EventName::Submit,
        json!({"template": "Hello {first_name}!"}),
    )
    .await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-contact"));

    // Clicking Send text opens the trusted confirm step without sending.
    e.click(
        "answer",
        EventName::Submit,
        json!({"message": "Hello Alice!"}),
    )
    .await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-text-confirm"));
    assert!(e.outreach.text_sends.lock().unwrap().is_empty());

    // Spoken "yes", model answer, and unticked click all refuse.
    let _ = e.wf.spoken("yes").await;
    let _ =
        e.wf.answer_from_model(
            None,
            Some("outreach-text-confirm"),
            Some(&json!("confirm")),
            None,
            None,
        )
        .await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert!(e.outreach.text_sends.lock().unwrap().is_empty());

    // Only box-ticked confirm click sends.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    let sends = e.outreach.text_sends.lock().unwrap().clone();
    assert_eq!(sends.len(), 1);
    assert_eq!(sends[0].2, "Hello Alice!");
    assert_eq!(e.step().await, None);
}

#[tokio::test]
async fn batch_mode_refuses_voice_model_mcp_and_path_injection_and_requires_trusted_click() {
    let e = setup("en");
    let def = outreach::Def::new(e.outreach.clone());

    // Never resumable; batch_consent and text_consent are user_only; files has no Source::Args.
    assert!(!def.resumable());
    assert!(
        def.params()
            .iter()
            .any(|p| p.key == "batch_consent" && p.user_only)
    );
    assert!(
        def.params()
            .iter()
            .any(|p| p.key == "text_consent" && p.user_only)
    );
    assert!(
        !TOOL_NAMES
            .iter()
            .any(|n| n.contains("outreach") || n.contains("batch")),
        "no MCP tool may switch outreach batch mode on"
    );

    // 1. Model cannot pass a file path or batch consent at start.
    let csv = e.write_csv(
        "contacts.csv",
        "First Name,Phone,Site\nAlice,+33 6 00 00 00 01,WhatsApp\nBob,+33 6 00 00 00 02,WhatsApp\n",
    );
    let model_args = json!({
        "files": [csv.to_string_lossy()],
        "path": csv.to_string_lossy(),
        "site": "whatsapp",
        "form": "text",
        "goal": "Introduce Acme",
        "batch": true,
        "batch_consent": true,
    });
    e.wf.start(
        outreach::NAME,
        model_args.as_object().unwrap(),
        Origin::Model,
    )
    .await
    .unwrap();
    // Must open on the file picker because model paths are refused.
    assert_eq!(e.step().await.as_deref(), Some("outreach-file"));
    assert_eq!(e.outreach.batch_count(), 0);
    let _ = e.wf.cancel_spoken().await;

    // 2. Trusted picker selection reaches template -> batch confirm.
    e.select_file(&csv);
    let start = json!({
        "selection": true,
        "site": "whatsapp",
        "form": "voice",
        "voice": "Bob",
        "goal": "Introduce Acme",
    });
    e.wf.start(outreach::NAME, start.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    let _ = e.wf.spoken("yes").await.unwrap();
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-template"));

    e.click("act-batch", EventName::Press, Value::Null).await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-batch-confirm"));
    let scene = e.scene_json();
    assert!(scene.contains("Contacts in file: 2"));
    assert!(scene.contains("20"));
    assert!(scene.contains("2 min"));

    // Voice, model answer, model press, and unticked click are all refused.
    let _ = e.wf.spoken("yes").await;
    let _ = e.wf.spoken("start batch mode").await;
    let _ =
        e.wf.answer_from_model(
            None,
            Some("outreach-batch-confirm"),
            Some(&json!("confirm")),
            None,
            None,
        )
        .await;
    let _ =
        e.wf.answer_from_model(
            None,
            Some("outreach-batch-confirm"),
            None,
            None,
            Some("confirm"),
        )
        .await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await.as_deref(), Some("outreach-batch-confirm"));
    assert_eq!(e.outreach.batch_count(), 0);

    // Adjust bounds: +5 contacts (20 -> 25) and +1 min pace (2 -> 3 min).
    e.click("act-max-more", EventName::Press, Value::Null).await;
    e.click("act-pace-more", EventName::Press, Value::Null)
        .await;
    assert_eq!(e.outreach.batch_count(), 0);

    // Trusted box-ticked confirm click starts batch mode and shows strip with Stop.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.step().await, None);
    assert_eq!(e.outreach.batch_count(), 1);
    let started = e.outreach.batch_started.lock().unwrap();
    assert_eq!(started[0].1, 25);
    assert_eq!(started[0].2, 180);
    assert_eq!(e.stage.current_work_stop().as_deref(), Some("Stop"));
}

#[derive(Default)]
struct FakeBatchSender {
    sent: Mutex<Vec<(String, String, Instant)>>,
}

#[async_trait]
impl BatchSender for FakeBatchSender {
    async fn send_contact(
        &self,
        _spec: &BatchSpec,
        contact: &Contact,
        filled_message: &str,
        _consent: &Consent,
        _stop: &CancellationToken,
    ) -> Result<(), BatchSendError> {
        self.sent.lock().unwrap().push((
            contact.display_name(),
            filled_message.to_string(),
            Instant::now(),
        ));
        Ok(())
    }
}

struct FakeBatchSink {
    stage: Arc<Stage>,
    progress: Mutex<Vec<BatchProgress>>,
}

#[async_trait]
impl BatchSink for FakeBatchSink {
    async fn on_progress(&self, _spec: &BatchSpec, p: &BatchProgress) {
        self.progress.lock().unwrap().push(p.clone());
        self.stage.set_work_with_stop(
            Some(format!("Outreach: {} / {}", p.done, p.limit)),
            Some(if p.limit > 0 {
                p.done as f32 / p.limit as f32
            } else {
                0.0
            }),
            Some("Stop".into()),
        );
    }

    async fn on_stopped(&self, _spec: &BatchSpec, _outcome: &cs_server::outreach::BatchOutcome) {
        self.stage.set_work_with_stop(None, None, None);
    }
}

#[tokio::test(start_paused = true)]
async fn batch_runner_enforces_count_cap_two_minute_pace_and_stop() {
    let e = setup("en");
    let csv = e.write_csv(
        "contacts.csv",
        "First Name,Phone\nAlice,+33 6 00 00 00 01\n",
    );
    e.select_file(&csv);

    // Obtain a genuine BatchGrant through the trusted confirm click, stepping
    // max contacts down from 20 -> 5 (3 clicks of -5) and keeping pace at 2 min.
    let start = json!({
        "selection": true,
        "site": "whatsapp",
        "form": "text",
        "goal": "Introduce Acme",
    });
    e.wf.start(outreach::NAME, start.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    let _ = e.wf.spoken("yes").await.unwrap();
    settle().await;
    e.click("act-batch", EventName::Press, Value::Null).await;
    for _ in 0..3 {
        e.click("act-max-less", EventName::Press, Value::Null).await;
    }
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    let grant = e.outreach.take_grant();
    assert_eq!(grant.max_contacts(), BATCH_CONTACTS_DEFAULT - 15);
    assert_eq!(grant.pace_secs(), BATCH_PACE_MIN_SECS);

    // Run against 8 contacts: must stop at 5 with >= 120 s between sends.
    let contacts: Vec<Contact> = (1..=8)
        .map(|i| Contact {
            name: format!("Contact{i}"),
            first_name: format!("Contact{i}"),
            phone: format!("+33 6 00 00 00 {i:02}"),
            site: Some("web.whatsapp.com".into()),
            ..Default::default()
        })
        .collect();
    let spec = BatchSpec {
        site: "web.whatsapp.com".into(),
        contacts: contacts.clone(),
        template: "Hello {first_name}!".into(),
        form: OutreachForm::Text,
        voice_id: None,
        voice_name: None,
        lang: cs_lang::Lang::English,
    };
    let sender = FakeBatchSender::default();
    let sink = FakeBatchSink {
        stage: e.stage.clone(),
        progress: Mutex::new(Vec::new()),
    };
    let outcome = run_batch(
        spec.clone(),
        grant,
        &sender,
        &sink,
        CancellationToken::new(),
    )
    .await;
    assert_eq!(outcome.sent, 5);
    assert_eq!(outcome.failed, 0);
    assert_eq!(outcome.reason, BatchStopReason::LimitReached);

    let sent = sender.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 5);
    assert_eq!(sent[0].1, "Hello Contact1!");
    assert_eq!(sent[4].1, "Hello Contact5!");
    for pair in sent.windows(2) {
        let gap = pair[1].2.saturating_duration_since(pair[0].2);
        assert!(
            gap >= Duration::from_secs(BATCH_PACE_MIN_SECS),
            "2-minute pace violated: {gap:?}"
        );
    }
    assert_eq!(e.stage.current_work(), None, "strip cleared on stop");

    // Cancelling during the pace wait stops immediately after 1 contact.
    e.wf.start(outreach::NAME, start.as_object().unwrap(), Origin::Click)
        .await
        .unwrap();
    let _ = e.wf.spoken("yes").await.unwrap();
    settle().await;
    e.click("act-batch", EventName::Press, Value::Null).await;
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    let grant2 = e.outreach.take_grant();

    let stop = CancellationToken::new();
    let stop_later = stop.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        stop_later.cancel();
    });
    let sender2 = FakeBatchSender::default();
    let outcome2 = run_batch(spec, grant2, &sender2, &sink, stop).await;
    assert_eq!(outcome2.reason, BatchStopReason::UserStopped);
    assert_eq!(outcome2.sent, 1);
    assert_eq!(e.stage.current_work(), None);
}

#[tokio::test]
async fn starting_from_project_hands_over_to_outreach_with_goal_and_site() {
    let e = setup("en");
    let req = "start a WhatsApp project and contact the people of contacts.csv as a salesperson for Acme, ask whether they would be interested in our product and answer their questions";
    e.wf.start_for(new_project::NAME, &Map::new(), Origin::Voice, req)
        .await
        .unwrap();

    // Must have handed over to `outreach` and opened on `outreach-file`
    // (never trusting "contacts.csv" from speech as a file path).
    let status = e.wait_for_step("outreach-file").await;
    assert_eq!(status["workflow"], outreach::NAME);
    assert_eq!(status["values"]["site"], true);
    assert_eq!(status["values"]["goal"], true);

    // Selecting a CSV file skips site (already WhatsApp) and lands on goal pre-filled!
    let csv = e.write_csv(
        "contacts.csv",
        "First Name,Phone\nAlice,+33 6 00 00 00 01\n",
    );
    e.select_file(&csv);
    let _ = e.wf.cancel_spoken().await;

    let mut args = Map::new();
    args.insert("selection".into(), true.into());
    args.insert("form".into(), "text".into());
    e.wf.start_for(outreach::NAME, &args, Origin::Click, req)
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("outreach-goal"));
    let scene = e.scene_json();
    assert!(
        scene.contains("salesperson for Acme"),
        "goal from project request must be pre-filled: {scene}"
    );
}
