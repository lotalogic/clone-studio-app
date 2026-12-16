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

//! The stage with a fake host and a scripted demo, to drive the page
//! without the app: no model, no microphone, no sound.
//!
//! ```sh
//! cargo run -p cs-server --example stage_demo --features cs-engine/metal
//! # then open the URL it prints (the token is in the fragment)
//! ```
//!
//! Options: `--port N` (default 47620), `--en` (English), `--fast` (shorter
//! pauses). `CLONE_STUDIO_STAGE_DIR` points at a built page (default
//! `stage/dist`; a placeholder page otherwise).
//!
//! The script, once a page is connected: the presence states with mic and
//! speech frames and captions; a list (`ui_show`); a choice (`ui_ask`,
//! waiting for a click or 60 s); `clone_voice` driven by scripted clicks;
//! `clone_voice` driven by scripted `workflow_answer` calls, as a model
//! would; an approval card. Consent is always given by a real click on the
//! page (tick the box, then confirm): the demo waits for it.

use async_trait::async_trait;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::stage::{
    Approval, ApprovalHost, AudioSource, Decision, PresenceState, Role, Stage, StaticFiles, Tone,
};
use cs_server::workflows::fake::{FakeHost, stage_tools};
use cs_server::workflows::{Origin, Workflows};
use cs_server::{ApiResult, TokenCell, Tools};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "stage-demo-0000000000000000000000000000000000000000000000000000000";

struct PrintApprovals;

#[async_trait]
impl ApprovalHost for PrintApprovals {
    async fn answer(&self, a: &Approval, d: Decision) -> ApiResult<()> {
        println!("approval {}: {d:?}", a.request_id());
        Ok(())
    }
    async fn listen(&self, a: &Approval) -> ApiResult<()> {
        println!("approval {}: listen", a.request_id());
        Ok(())
    }
}

struct Demo {
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
    tools: Tools,
    pause: Duration,
}

impl Demo {
    async fn pause(&self) {
        tokio::time::sleep(self.pause).await;
    }

    /// A page event, as if the user had clicked.
    async fn click(&self, id: &str, name: EventName, value: Value) {
        println!("  click {id} {} {value}", name.as_str());
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        self.pause().await;
    }

    async fn step(&self) -> Option<String> {
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }

    async fn wait_until_not(&self, step: &str) {
        println!("  waiting for your click on the page (tick the box, then confirm)…");
        while self.step().await.as_deref() == Some(step) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn call(&self, name: &str, args: Value) -> Value {
        let out = self
            .tools
            .run(name, args.as_object().cloned())
            .await
            .expect("a tool");
        println!("  {name}: {}", out.summary);
        out.structured.unwrap_or(Value::Null)
    }

    async fn frames(&self, source: AudioSource, secs: f64) {
        let n = (secs * 30.0) as u32;
        for i in 0..n {
            let level = (128.0 + 110.0 * (f64::from(i) / 4.0).sin()) as u8;
            let mut bands = [0u8; 24];
            for (b, v) in bands.iter_mut().enumerate() {
                *v = level.saturating_sub((b as u8).saturating_mul(7));
            }
            self.stage.audio(source, bands, level);
            tokio::time::sleep(Duration::from_millis(33)).await;
        }
    }

    async fn presence(&self) {
        println!("presence states");
        for s in [PresenceState::Idle, PresenceState::Waiting] {
            self.stage.set_presence(s);
            self.pause().await;
        }
        self.stage.set_presence(PresenceState::Hearing);
        self.frames(AudioSource::Mic, 2.0).await;
        self.stage.caption(Role::User, "Montre-moi mes voix", true);
        for s in [PresenceState::Transcribing, PresenceState::Thinking] {
            self.stage.set_presence(s);
            self.pause().await;
        }
        self.stage.set_presence(PresenceState::Speaking);
        self.stage
            .caption(Role::Assistant, "Voici vos voix.", false);
        self.frames(AudioSource::Speech, 2.0).await;
        self.stage.caption(Role::Assistant, "Voici vos voix.", true);
        for s in [
            PresenceState::Sleeping,
            PresenceState::Paused,
            PresenceState::Blocked,
            PresenceState::Loading,
            PresenceState::Tool,
            PresenceState::Idle,
        ] {
            self.stage.set_presence(s);
            self.pause().await;
        }
        self.stage.toast(
            Tone::Info,
            "Ceci est une notification passagère.",
            Some(4000),
        );
    }

    async fn list_and_choice(&self) {
        println!("ui_show: a list");
        self.call(
            "ui_show",
            json!({"title": "Vos voix", "scene": {"id": "root", "type": "stack", "children": [
                {"id": "h", "type": "heading", "props": {"text": "Vos voix", "level": 2}},
                {"id": "voices", "type": "list", "props": {"items": [
                    {"id": "v1", "title": "Ma voix", "subtitle": "Français · OmniVoice", "badge": "Assistant"},
                    {"id": "v2", "title": "Maman", "subtitle": "Français · ZONOS3-Mini"}]}}]}}),
        )
        .await;
        self.pause().await;
        self.call("ui_patch", json!({"ops": [{"op": "append", "parent": "root", "node": {"id": "n", "type": "notice", "props": {"tone": "info", "text": "Deux voix."}}}]})).await;
        self.pause().await;
        println!("ui_ask: a choice (click one, or wait 60 s)");
        let v = self
            .call(
                "ui_ask",
                json!({"timeout_secs": 60, "scene": {"id": "root", "type": "card", "props": {"title": "Avec quelle voix ?"}, "children": [
                    {"id": "pick", "type": "choice", "props": {"layout": "cards", "options": [
                        {"id": "v1", "label": "Ma voix", "description": "Rapide"},
                        {"id": "v2", "label": "Maman", "description": "Plus lente"}]}}]}}),
            )
            .await;
        println!("  answer: {v}");
        self.call("ui_clear", json!({})).await;
    }

    async fn clone_by_clicks(&self) {
        println!("clone_voice, by clicks");
        self.wf
            .start("clone_voice", &Map::new(), Origin::Click)
            .await
            .expect("start");
        self.pause().await;
        self.click("answer", EventName::Select, json!("script"))
            .await;
        self.click(
            "answer",
            EventName::Submit,
            json!({"name": "Ma voix", "language": "fr"}),
        )
        .await;
        self.click("answer", EventName::Select, json!("omnivoice"))
            .await;
        self.click("answer", EventName::Record, json!("start"))
            .await;
        self.pause().await;
        self.click("answer", EventName::Record, json!("stop")).await;
        self.click("hear", EventName::Play, json!("start")).await;
        self.click("answer", EventName::Select, json!("continue"))
            .await;
        self.click("answer", EventName::Select, json!("cleaned"))
            .await;
        self.wait_until_not("consent").await;
        self.pause().await;
        self.click("answer", EventName::Select, json!("finish"))
            .await;
    }

    async fn clone_by_model(&self) {
        println!("clone_voice, by workflow_answer (as a model)");
        let mut v = self
            .call(
                "workflow_start",
                json!({"name": "clone_voice", "args": {"mode": "file"}}),
            )
            .await;
        let id = v["workflow_id"].clone();
        let answers = [
            json!({"name": "Interview", "language": "fr"}),
            json!("OmniVoice"),
            json!({"path": "/Users/demo/interview.m4a"}),
            json!({"start": 5, "end": 15}),
            json!("continue"),
            json!("original"),
            json!("Bonjour, je teste ma voix pour Clone Studio."),
        ];
        for a in answers {
            self.pause().await;
            println!("  say: {}", v["step"]["say"]);
            v = self
                .call(
                    "workflow_answer",
                    json!({"workflow_id": id, "step_id": v["step"]["id"], "answer": a}),
                )
                .await;
        }
        println!("  say: {}", v["step"]["say"]);
        let refused = self
            .call(
                "workflow_answer",
                json!({"workflow_id": id, "step_id": "consent", "answer": "confirm"}),
            )
            .await;
        println!(
            "  (consent by the model is refused: {})",
            refused["invalid"]
        );
        self.wait_until_not("consent").await;
        self.pause().await;
        let s = self.wf.status().await.unwrap_or_default();
        self.call(
            "workflow_answer",
            json!({"workflow_id": id, "step_id": s["step"]["id"], "answer": "finish"}),
        )
        .await;
    }

    async fn card(&self) {
        println!("an approval card (answer it on the page)");
        self.stage.set_approvals(vec![Approval::Clone {
            request_id: "4be1c09a77d2e5f3".into(),
            name: "Maman".into(),
            language: "fr".into(),
            model: "OmniVoice".into(),
            duration_secs: 8.4,
            by_assistant: false,
        }]);
        while !self.stage.approvals().is_empty() && self.stage.pages() > 0 {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let cards: Value = serde_json::from_str(&self.stage.resync()[1]).unwrap_or_default();
            if cards["cards"].as_array().is_some_and(|c| c.is_empty()) {
                break;
            }
        }
        self.stage.set_approvals(Vec::new());
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse().ok())
        .unwrap_or(47620u16);
    let locale = if args.iter().any(|a| a == "--en") {
        "en"
    } else {
        "fr"
    };
    let pause = if args.iter().any(|a| a == "--fast") {
        Duration::from_millis(700)
    } else {
        Duration::from_millis(2200)
    };
    let stage = Stage::new(locale);
    // The demo shows every message, captions included.
    stage.set_captions(true);
    stage.set_approval_host(Arc::new(PrintApprovals));
    let host = Arc::new(FakeHost::speaking(locale));
    let wf = Workflows::new(stage.clone(), host);
    let dir = std::env::temp_dir().join(format!("stage-demo-{}", std::process::id()));
    let tools = stage_tools(stage.clone(), wf.clone(), &dir);
    let server = cs_server::stage::start(
        stage.clone(),
        port,
        TokenCell::new(TOKEN),
        StaticFiles::from_env(),
        cs_server::stage::Framing::none(),
    )
    .await
    .expect("the stage could not start");
    println!("Stage demo: open {}", server.page_url(TOKEN));
    let demo = Demo {
        stage: stage.clone(),
        wf,
        tools,
        pause,
    };
    loop {
        println!("waiting for a page…");
        while stage.pages() == 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        demo.pause().await;
        demo.presence().await;
        demo.list_and_choice().await;
        demo.clone_by_clicks().await;
        demo.clone_by_model().await;
        demo.card().await;
        println!("done; again in 5 s (Ctrl-C to stop)");
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}
