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

//! `ask_brain`, end to end with a scripted provider: the AI and the
//! question read from the request; a brain that is not ready and the
//! vendors' programs shown disabled with why; the answer page (Markdown
//! transcript with its header) and its follow-ups, the thread bounded; a
//! cancel and a failure going back to the question with why; nothing of
//! the answers in the result; and the JSON fixtures of the steps for the
//! stage page's checks (`tests/stage_fixtures/server/ask_brain/`).

use async_trait::async_trait;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::ask_brain::{Answer, AskError, Def, FakeAsk, MAX_EXCHANGES, NAME};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows};
use cs_server::{
    ApiResult, BrainChoice, BrainEntry, BrainModel, BrainsHost, BrainsReport, SwitchOrigin,
    SwitchOutcome,
};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn model(id: &str, name: &str) -> BrainModel {
    BrainModel {
        id: id.into(),
        name: Some(name.into()),
        note: None,
        current: false,
        efforts: vec![],
        default_effort: None,
        recommended: false,
        recommended_effort: None,
        installed: None,
        disk_bytes: None,
        memory_bytes: None,
        fit: None,
        available_bytes: None,
        unavailable: None,
        earlier: false,
        variants: Vec::new(),
    }
}

fn entry(provider: &str, name: &str, state: &str, m: (&str, &str)) -> BrainEntry {
    BrainEntry {
        provider: provider.into(),
        name: name.into(),
        runs_on: String::new(),
        access: match provider {
            "local" => cs_server::brains::Access::ThisComputer,
            "custom" => cs_server::brains::Access::Endpoint,
            p if p.ends_with("-cli") => cs_server::brains::Access::Subscription,
            _ => cs_server::brains::Access::ApiKey,
        },
        state: state.into(),
        why: None,
        user_must: (state != "ready").then(|| "Add the API key in the settings.".into()),
        quota_resets_at: None,
        current: provider == "claude-cli",
        model: m.0.into(),
        effort: None,
        models_from: "suggested".into(),
        models: vec![model(m.0, m.1)],
    }
}

/// ChatGPT and Gemini are set up; Claude has no key; the assistant runs
/// on Claude Code.
struct Brains;

#[async_trait]
impl BrainsHost for Brains {
    async fn brains(&self) -> BrainsReport {
        BrainsReport {
            brains: vec![
                entry(
                    "local",
                    "Local model",
                    "model_not_installed",
                    ("gemma", "Gemma 4"),
                ),
                entry(
                    "anthropic",
                    "Claude (Anthropic)",
                    "needs_key",
                    ("claude-opus-5-5", "Claude Opus 5.5"),
                ),
                entry("openai", "ChatGPT (OpenAI)", "ready", ("gpt-6", "GPT-6")),
                entry(
                    "google",
                    "Gemini (Google)",
                    "ready",
                    ("gemini-3-pro", "Gemini 3 Pro"),
                ),
                entry(
                    "claude-cli",
                    "Claude Code",
                    "ready",
                    ("sonnet", "Claude Sonnet 5.5"),
                ),
            ],
            pending: None,
        }
    }
    async fn switch(&self, _: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        panic!("asking a brain never switches to it");
    }
    fn open_settings(&self) {}
}

struct Env {
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
    ask: Arc<FakeAsk>,
}

fn env(language: &str) -> Env {
    let stage = Stage::new(language);
    let ask = Arc::new(FakeAsk::default());
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::speaking(language)),
        vec![Arc::new(Def {
            brains: Arc::new(Brains),
            host: ask.clone(),
        })],
        Duration::from_secs(600),
    );
    Env { stage, wf, ask }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

impl Env {
    async fn said(&self, text: &str) {
        self.wf
            .start_for(NAME, &Map::new(), Origin::Click, text)
            .await
            .unwrap();
        settle().await;
    }

    async fn event(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        settle().await;
    }

    async fn type_text(&self, text: &str) {
        self.event("answer", EventName::Submit, json!({ "text": text }))
            .await;
    }

    async fn step(&self) -> (String, Value) {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        let scene = self.stage.scene().unwrap();
        self.stage.check_host_scene(&scene).unwrap();
        let s = self.wf.status().await.unwrap()["step"].clone();
        (s["id"].as_str().unwrap().to_string(), s)
    }

    fn thread(&self) -> Value {
        let scene = self.stage.scene().unwrap();
        serde_json::to_value(&scene.find("ab-thread").expect("the thread").props).unwrap()
    }

    fn asked(&self) -> Vec<(String, usize, String)> {
        self.ask.asked.lock().unwrap().clone()
    }

    fn shot(&self, lang: &str, name: &str) -> (String, Value) {
        (
            format!("server/ask_brain/{lang}/{name}.json"),
            serde_json::from_str::<Value>(&self.stage.resync()[0]).unwrap(),
        )
    }
}

#[tokio::test]
async fn asked_from_the_request_answered_on_a_chat_page() {
    let mut fixtures = Vec::new();
    for (lang, said, question) in [
        (
            "en",
            "Nova, ask ChatGPT to make me a summary of Dune",
            "make me a summary of Dune",
        ),
        (
            "fr",
            "Nova, demande à ChatGPT de me faire un résumé de Dune",
            "me faire un résumé de Dune",
        ),
    ] {
        let e = env(lang);
        e.ask.script.lock().unwrap().push_back(Ok(Answer {
            text: "## Dune\n\n- **Paul** <img src=x onerror=alert(1)>\n\n| a | b |\n|---|---|\n| 1 | 2 |".into(),
            model: "gpt-6".into(),
        }));
        e.said(said).await;
        let (id, s) = e.step().await;
        assert_eq!(id, "ab-answer", "{s}");
        assert_eq!(e.asked(), [("openai".to_string(), 0, question.to_string())]);
        let t = e.thread();
        assert_eq!(t["format"], "markdown");
        assert_eq!(t["name"], "ChatGPT (OpenAI)");
        assert_eq!(t["icon"], "chatgpt");
        assert_eq!(t["model"], "GPT-6");
        assert_eq!(t["turns"][0], json!({"role": "user", "text": question}));
        assert_eq!(t["turns"][1]["role"], "assistant");
        fixtures.push(e.shot(lang, "3_answer"));

        // A follow-up keeps the thread.
        e.event("answer", EventName::Select, json!("follow-up"))
            .await;
        assert_eq!(e.step().await.0, "ab-follow-up");
        fixtures.push(e.shot(lang, "4_follow_up"));
        e.type_text("And the second book?").await;
        assert_eq!(e.step().await.0, "ab-answer");
        assert_eq!(
            e.asked()[1],
            ("openai".into(), 1, "And the second book?".into())
        );
        assert_eq!(e.thread()["turns"].as_array().unwrap().len(), 4);

        // Closed: nothing of the questions or answers in the result.
        let before = e.wf.status().await.unwrap();
        assert!(!before.to_string().contains("Paul"), "{before}");
        e.event("answer", EventName::Select, json!("close")).await;
        assert!(e.wf.status().await.is_none());
    }
    check_fixtures(fixtures);
}

#[tokio::test]
async fn a_brain_not_ready_and_the_vendors_programs_are_shown_disabled() {
    let mut fixtures = Vec::new();
    for lang in ["en", "fr"] {
        let e = env(lang);
        // No key for Claude: its step, with why; nothing sent.
        e.said("ask Claude to explain monads").await;
        let (id, s) = e.step().await;
        assert_eq!(id, "ab-brain");
        assert!(s["notice"].as_str().unwrap().contains("API key"), "{s}");
        let opts = s["expects"]["options"]
            .as_array()
            .unwrap_or_else(|| panic!("{s}"))
            .clone();
        let opt = |p: &str| opts.iter().find(|o| o["id"] == p).unwrap().clone();
        assert!(opt("anthropic")["disabled"] == true, "{opts:?}");
        assert!(opt("claude-cli")["disabled"] == true, "{opts:?}");
        assert!(opt("openai").get("disabled").is_none_or(Value::is_null));
        assert!(e.asked().is_empty());
        fixtures.push(e.shot(lang, "1_brain"));
        // A click on a disabled brain is refused; Gemini takes the question
        // already said.
        e.event("answer", EventName::Select, json!("claude-cli"))
            .await;
        assert_eq!(e.step().await.0, "ab-brain");
        e.event("answer", EventName::Select, json!("google")).await;
        assert_eq!(e.step().await.0, "ab-answer");
        assert_eq!(
            e.asked(),
            [("google".to_string(), 0, "explain monads".to_string())]
        );
        assert_eq!(e.thread()["icon"], "gemini");
        e.event("answer", EventName::Select, json!("close")).await;
        assert!(e.wf.status().await.is_none());
        // Named without a question: asked for it.
        e.said("ask Gemini").await;
        assert_eq!(e.step().await.0, "ab-question");
        fixtures.push(e.shot(lang, "2_question"));
        e.type_text("What is a monad?").await;
        assert_eq!(e.step().await.0, "ab-answer");
        assert_eq!(e.asked()[1].2, "What is a monad?");
        e.wf.cancel(None).await.unwrap();
    }
    check_fixtures(fixtures);
}

#[tokio::test]
async fn the_thread_is_bounded() {
    let e = env("en");
    e.said("ask Gemini what is 1 plus 1").await;
    for i in 0..MAX_EXCHANGES + 2 {
        e.event("answer", EventName::Select, json!("follow-up"))
            .await;
        e.type_text(&format!("and plus {i}?")).await;
        assert_eq!(e.step().await.0, "ab-answer");
    }
    let asked = e.asked();
    assert_eq!(asked.len(), MAX_EXCHANGES + 3);
    assert!(asked.iter().all(|(_, n, _)| *n <= MAX_EXCHANGES));
    assert_eq!(asked.last().unwrap().1, MAX_EXCHANGES);
    let (_, s) = e.step().await;
    assert!(s["notice"].as_str().is_some_and(|n| !n.is_empty()), "{s}");
    assert_eq!(
        e.thread()["turns"].as_array().unwrap().len(),
        MAX_EXCHANGES * 2
    );
}

#[tokio::test]
async fn a_cancel_and_a_failure_go_back_to_the_question_with_why() {
    let e = env("en");
    e.ask.hang.store(true, Ordering::SeqCst);
    let wf = e.wf.clone();
    let h = tokio::spawn(async move {
        wf.start_for(
            NAME,
            &Map::new(),
            Origin::Click,
            "ask ChatGPT to write a poem",
        )
        .await
    });
    settle().await;
    // The workflow is at work (its status waits for it): the page shows
    // the running step and the question.
    let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
    assert!(scene.contains("\"progress\""), "{scene}");
    let t = e.thread();
    assert_eq!(
        t["turns"][0]["text"], "write a poem",
        "the question shows while it runs"
    );
    e.event("answer", EventName::Dismiss, Value::Null).await;
    h.await.unwrap().unwrap();
    settle().await;
    let (id, s) = e.step().await;
    assert_eq!(id, "ab-question");
    assert!(s["notice"].as_str().is_some_and(|n| !n.is_empty()), "{s}");
    assert_eq!(s["expects"]["value"], "write a poem", "the question stays");

    e.ask.hang.store(false, Ordering::SeqCst);
    e.ask.script.lock().unwrap().push_back(Err(AskError::Failed(
        "the service account has no credit left.".into(),
    )));
    e.type_text("write a poem").await;
    let (id, s) = e.step().await;
    assert_eq!(id, "ab-question");
    let notice = s["notice"].as_str().unwrap();
    assert!(notice.contains("ChatGPT (OpenAI)"), "{notice}");
    assert!(notice.contains("no credit left"), "{notice}");
    // Sent again: answered.
    e.type_text("write a poem").await;
    assert_eq!(e.step().await.0, "ab-answer");
}

fn fixtures_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/stage_fixtures")
}

/// Written with `STAGE_FIXTURES_WRITE=1`, compared otherwise.
fn check_fixtures(items: Vec<(String, Value)>) {
    let write = std::env::var_os("STAGE_FIXTURES_WRITE").is_some();
    for (name, v) in items {
        let path = fixtures_dir().join(&name);
        if write {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap() + "\n").unwrap();
            continue;
        }
        let on_disk: Value = serde_json::from_str(
            &std::fs::read_to_string(&path)
                .unwrap_or_else(|_| panic!("{name} missing: run with STAGE_FIXTURES_WRITE=1")),
        )
        .unwrap();
        assert_eq!(on_disk, v, "{name}");
    }
}
