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

//! The brain choice's first-run setup on the stage, end to end with the
//! fake workflow host: the vendors' programs first (installed on top; an old
//! copy that cannot be used is not "installed"), the other options folded,
//! the install question with its exact command before anything runs, "No"
//! leading to the commands to run by hand, the sign-in step, then the model
//! selector on the recommended model; and
//! the JSON fixtures of those steps for the stage page's checks and the
//! browser preview of the setup wizard
//! (`tests/stage_fixtures/server/choose_brain/`).

use async_trait::async_trait;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows, choose_brain};
use cs_server::{
    ApiResult, BrainChoice, BrainEntry, BrainModel, BrainsHost, BrainsReport, CliCheck, CliInstall,
    CliInstallPlan, CliManual, CliManualOs, CliPresence, CliSignIn, CliStale, SwitchOrigin,
    SwitchOutcome,
};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn model(id: &str, name: &str, recommended: bool) -> BrainModel {
    BrainModel {
        id: id.into(),
        name: Some(name.into()),
        note: None,
        current: false,
        efforts: vec!["low".into(), "high".into()],
        default_effort: None,
        recommended,
        recommended_effort: recommended.then(|| "low".into()),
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

fn entry(provider: &str, name: &str, state: &str, models: Vec<BrainModel>) -> BrainEntry {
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
        user_must: (state != "ready").then(|| "Ajoutez la clé API dans les réglages.".into()),
        quota_resets_at: None,
        current: false,
        model: String::new(),
        effort: None,
        models_from: "suggested".into(),
        models,
    }
}

fn report() -> BrainsReport {
    let mut gemma = model("gemma-4-12b-it-q4_k_m", "Gemma 4 12B", true);
    gemma.installed = Some(false);
    gemma.memory_bytes = Some(9_500_000_000);
    gemma.fit = Some("does_not_fit".into());
    let mut local = entry("local", "Modèle local", "model_not_installed", vec![gemma]);
    local.user_must = Some("Installez le modèle local dans les réglages.".into());
    BrainsReport {
        brains: vec![
            local,
            entry(
                "anthropic",
                "Claude (Anthropic)",
                "needs_key",
                vec![model("claude-opus-5-5", "Claude Opus 5.5", false)],
            ),
            entry(
                "openai",
                "ChatGPT (OpenAI)",
                "needs_key",
                vec![model("gpt-6", "GPT-6", false)],
            ),
            entry(
                "claude-cli",
                "Claude Code",
                "ready",
                vec![
                    model("haiku", "Claude Haiku 5.5", true),
                    model("sonnet", "Claude Sonnet 5.5", false),
                    model("opus", "Claude Opus 5.5", false),
                ],
            ),
            entry(
                "codex-cli",
                "Codex",
                "not_signed_in",
                vec![model("gpt-6-luna", "GPT-6 Luna", true)],
            ),
        ],
        pending: None,
    }
}

fn old_codex() -> CliStale {
    CliStale {
        path: "/Users/user/.nvm/versions/node/v20.19.5/bin/codex".into(),
        version: Some("0.115.0".into()),
        minimum: Some("0.163.0".into()),
        broken: true,
        untested: None,
        uninstall: Some(
            "PATH=\"/Users/user/.nvm/versions/node/v20.19.5/bin:$PATH\" npm uninstall -g @openai/codex"
                .into(),
        ),
    }
}

/// Claude Code is installed and signed in; Codex is missing (or only an old
/// copy that does not run is found), then installed but signed out.
#[derive(Default)]
struct Brains {
    switched: Mutex<Vec<BrainChoice>>,
    installs: Mutex<u32>,
    old_codex: Mutex<bool>,
}

#[async_trait]
impl BrainsHost for Brains {
    async fn brains(&self) -> BrainsReport {
        report()
    }
    async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        self.switched.lock().unwrap().push(c.clone());
        Ok(SwitchOutcome {
            status: "switched".into(),
            provider: c.provider.clone(),
            provider_name: "Claude Code".into(),
            model: c.model.clone().unwrap_or_else(|| "haiku".into()),
            effort: Some("low".into()),
            say_now: String::new(),
        })
    }
    fn open_settings(&self) {}
    async fn clis(&self) -> Vec<(String, CliPresence)> {
        let mut out = vec![("claude-cli".to_string(), CliPresence::Usable)];
        if *self.old_codex.lock().unwrap() {
            out.push(("codex-cli".into(), CliPresence::Unusable(old_codex())));
        }
        out
    }
    async fn cli_check(&self, c: &BrainChoice) -> ApiResult<CliCheck> {
        if c.provider != "codex-cli" {
            return Ok(CliCheck::Ready);
        }
        if *self.installs.lock().unwrap() > 0 {
            return Ok(CliCheck::SignIn(CliSignIn {
                name: "Codex".into(),
                command: "codex login".into(),
                methods: Vec::new(),
                left: None,
                terminal: false,
                setup: false,
            }));
        }
        Ok(CliCheck::Install(Box::new(CliInstall {
            name: "Codex".into(),
            stale: self.old_codex.lock().unwrap().then(old_codex),
            plan: Ok(CliInstallPlan {
                name: "Codex".into(),
                method: "official install script".into(),
                download: Some("https://chatgpt.com/codex/install.sh".into()),
                command: "CODEX_NON_INTERACTIVE=1 /bin/sh install.sh".into(),
                unpack: None,
                docs: "https://github.com/openai/codex#installation".into(),
                skipped: vec![],
            }),
            alt_plan: None,
            manual: CliManual {
                systems: vec![
                    CliManualOs {
                        os: "macOS".into(),
                        this_computer: true,
                        commands: vec![
                            (
                                "official install script".into(),
                                "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into(),
                            ),
                            ("Homebrew".into(), "brew install --cask codex".into()),
                            ("npm".into(), "npm install -g @openai/codex".into()),
                        ],
                    },
                    CliManualOs {
                        os: "Linux".into(),
                        this_computer: false,
                        commands: vec![
                            (
                                "official install script".into(),
                                "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into(),
                            ),
                            ("npm".into(), "npm install -g @openai/codex".into()),
                        ],
                    },
                    CliManualOs {
                        os: "Windows".into(),
                        this_computer: false,
                        commands: vec![
                            (
                                "official install script".into(),
                                "irm https://chatgpt.com/codex/install.ps1 | iex".into(),
                            ),
                            ("npm".into(), "npm install -g @openai/codex".into()),
                        ],
                    },
                ],
                docs: "https://github.com/openai/codex#installation".into(),
                sign_in: Some("codex login".into()),
            },
        })))
    }
}

struct Env {
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
    brains: Arc<Brains>,
}

fn env(language: &str) -> Env {
    let stage = Stage::new(language);
    let brains = Arc::new(Brains::default());
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::speaking(language)),
        vec![Arc::new(choose_brain::Def {
            brains: brains.clone(),
        })],
        Duration::from_secs(600),
    );
    Env { stage, wf, brains }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(60)).await;
}

impl Env {
    async fn start(&self) {
        let args = json!({"setup": true}).as_object().unwrap().clone();
        self.wf
            .start("choose_brain", &args, Origin::Click)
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

    async fn step(&self) -> String {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf.status().await.unwrap()["step"]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn shot(&self, lang: &str, name: &str) -> (String, Value) {
        (
            format!("server/choose_brain/{lang}/{name}.json"),
            serde_json::from_str::<Value>(&self.stage.resync()[0]).unwrap(),
        )
    }
}

/// The provider question could not be said (the slot was taken by a
/// turn), then that turn asked it itself: when the slot frees it is not
/// said a second time.
#[tokio::test]
async fn the_provider_question_a_turn_asked_is_not_said_again() {
    use std::sync::atomic::Ordering;
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::speaking("fr"));
    let wf = Workflows::with(
        stage,
        host.clone(),
        vec![Arc::new(choose_brain::Def {
            brains: Arc::new(Brains::default()),
        })],
        Duration::from_secs(600),
    );
    host.busy.store(true, Ordering::SeqCst);
    let args = json!({"setup": true}).as_object().unwrap().clone();
    wf.start("choose_brain", &args, Origin::Click)
        .await
        .unwrap();
    settle().await;
    assert!(wf.has_deferred());
    // The turn that held the slot asks the question itself.
    let asked = wf.setup_prompt().await.unwrap();
    assert!(!asked.is_empty());
    host.busy.store(false, Ordering::SeqCst);
    wf.say_deferred().await;
    assert!(host.said.lock().unwrap().is_empty(), "{:?}", host.said);
    // Not handed out: the waiting question is said once the slot frees.
    let (stage, host) = (Stage::new("fr"), Arc::new(FakeHost::speaking("fr")));
    let wf = Workflows::with(
        stage,
        host.clone(),
        vec![Arc::new(choose_brain::Def {
            brains: Arc::new(Brains::default()),
        })],
        Duration::from_secs(600),
    );
    host.busy.store(true, Ordering::SeqCst);
    wf.start("choose_brain", &args, Origin::Click)
        .await
        .unwrap();
    settle().await;
    host.busy.store(false, Ordering::SeqCst);
    wf.say_deferred().await;
    assert_eq!(host.said.lock().unwrap().as_slice(), [asked]);
}

#[tokio::test]
async fn the_setup_steps_as_the_stage_shows_them() {
    let mut fixtures = Vec::new();
    for lang in ["fr", "en"] {
        let e = env(lang);
        e.start().await;
        assert_eq!(e.step().await, "setup-provider");
        let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
        // Installed first.
        let claude = scene.find("\"claude-cli\"").unwrap();
        let codex = scene.find("\"codex-cli\"").unwrap();
        assert!(claude < codex, "{scene}");
        fixtures.push(e.shot(lang, "1_providers"));

        e.event("answer", EventName::Select, json!("others")).await;
        assert_eq!(e.step().await, "setup-others");
        fixtures.push(e.shot(lang, "2_others"));
        e.wf.cancel(None).await.unwrap();

        // A missing program: its exact command first, nothing run.
        e.start().await;
        e.event("answer", EventName::Select, json!("codex-cli"))
            .await;
        assert_eq!(e.step().await, "install-cli");
        assert_eq!(*e.brains.installs.lock().unwrap(), 0);
        let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
        assert!(scene.contains("CODEX_NON_INTERACTIVE=1 /bin/sh install.sh"));
        fixtures.push(e.shot(lang, "3_install"));
        // "No, I will do it myself": the commands, not the end.
        e.event("answer", EventName::Press, json!("cancel")).await;
        assert_eq!(e.step().await, "install-manual");
        assert_eq!(*e.brains.installs.lock().unwrap(), 0);
        let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
        assert!(scene.contains("curl -fsSL https://chatgpt.com/codex/install.sh | sh"));
        assert!(scene.contains("\"copy\":true"), "{scene}");
        fixtures.push(e.shot(lang, "3b_manual"));
        e.event("back", EventName::Press, json!(null)).await;
        assert_eq!(e.step().await, "setup-provider");
        e.wf.cancel(None).await.unwrap();

        // The user's case: only an old copy that does not run.
        *e.brains.old_codex.lock().unwrap() = true;
        e.start().await;
        let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
        assert!(scene.contains("0.115.0"), "{scene}");
        fixtures.push(e.shot(lang, "1b_providers_old_codex"));
        e.event("answer", EventName::Select, json!("codex-cli"))
            .await;
        assert_eq!(e.step().await, "install-cli");
        e.wf.cancel(None).await.unwrap();
        *e.brains.old_codex.lock().unwrap() = false;

        *e.brains.installs.lock().unwrap() = 1;
        e.start().await;
        e.event("answer", EventName::Select, json!("codex-cli"))
            .await;
        assert_eq!(e.step().await, "sign-in");
        fixtures.push(e.shot(lang, "4_sign_in"));
        e.wf.cancel(None).await.unwrap();

        // Ready: the model selector, on the recommended model.
        e.start().await;
        e.event("answer", EventName::Select, json!("claude-cli"))
            .await;
        assert_eq!(e.step().await, "setup-model");
        let scene = e.stage.scene().unwrap();
        let field = &scene.find("answer").unwrap().props["fields"][0];
        assert_eq!(field["value"], "haiku");
        fixtures.push(e.shot(lang, "5_model"));
        // The models declare effort levels: the same step holds the
        // level, which follows the model selected.
        let effort = &scene.find("answer").unwrap().props["fields"][1];
        assert_eq!(
            (&effort["kind"], &effort["follows"]),
            (&json!("steps"), &json!("model"))
        );
        assert_eq!(effort["by"]["haiku"]["value"], "low");
        let mut values = Map::new();
        values.insert("model".into(), "sonnet".into());
        values.insert("effort".into(), "high".into());
        e.event("answer", EventName::Submit, Value::Object(values))
            .await;
        assert!(
            e.wf.status().await.is_none(),
            "done once the model and its effort are chosen"
        );
        let switched = e.brains.switched.lock().unwrap();
        assert_eq!(switched.last().unwrap().model.as_deref(), Some("sonnet"));
        assert_eq!(switched.last().unwrap().effort.as_deref(), Some("high"));
    }
    check_fixtures(fixtures);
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
