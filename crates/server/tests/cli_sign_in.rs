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

//! Signing in to a vendor's program from the brain choice, end to end on
//! the stage with a scripted host (no real program runs): the vendor's
//! methods as choices, the host-run sign-in with its link and one-time
//! code, the code the vendor's page gives typed into the step's field and
//! handed to the host only, what a model may not do there, and a program
//! that is installed but is not a brain.

use async_trait::async_trait;
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows, choose_brain};
use cs_server::{
    ApiResult, BrainChoice, BrainsHost, BrainsReport, CliCheck, CliSignIn, CliSignInMethod,
    CliSignInView, CliSignInWay, SwitchOrigin, SwitchOutcome,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A code as a vendor's page would give it; it must reach the host and
/// nothing else.
const PAGE_CODE: &str = "4/0AbCdEf-page-code";
const LINK: &str = "https://login.example.org/device?state=abc";

#[derive(Default)]
struct Host {
    signed_in: Mutex<bool>,
    /// What a sign-in shows once started.
    script: Mutex<CliSignInView>,
    view: Mutex<Option<CliSignInView>>,
    started: Mutex<Vec<String>>,
    codes: Mutex<Vec<String>>,
    stops: Mutex<u32>,
    terminals: Mutex<Vec<String>>,
    settings: Mutex<u32>,
    switched: Mutex<Vec<String>>,
    /// The code signs the user in.
    code_signs_in: bool,
    /// The program's status command concluded nothing.
    status_unknown: bool,
}

const NOT_SIGNED_IN: &str =
    "Antigravity CLI is installed but not signed in, and cannot be the brain yet.";

fn methods() -> Vec<CliSignInMethod> {
    let m = |id: &str, label: &str, way| CliSignInMethod {
        id: id.into(),
        label: label.into(),
        way,
    };
    vec![
        m(
            "chatgpt",
            "Sign in with ChatGPT",
            CliSignInWay::Terminal("codex login".into()),
        ),
        m("device", "Sign in with Device Code", CliSignInWay::Here),
        m("other", "Sign in another way", CliSignInWay::Settings),
    ]
}

#[async_trait]
impl BrainsHost for Host {
    async fn brains(&self) -> BrainsReport {
        BrainsReport {
            brains: vec![],
            pending: None,
        }
    }
    async fn switch(&self, c: &BrainChoice, _: SwitchOrigin) -> ApiResult<SwitchOutcome> {
        self.switched.lock().unwrap().push(c.provider.clone());
        Ok(SwitchOutcome {
            status: "switched".into(),
            provider: c.provider.clone(),
            provider_name: "Codex".into(),
            model: String::new(),
            effort: None,
            say_now: String::new(),
        })
    }
    async fn configure(&self, c: &BrainChoice) -> ApiResult<SwitchOutcome> {
        if c.provider == "grok-cli" {
            // Installed, yet not a brain: nothing is selected.
            return Ok(SwitchOutcome {
                status: "installed".into(),
                provider: c.provider.clone(),
                provider_name: "Grok CLI".into(),
                model: String::new(),
                effort: None,
                say_now: "Grok CLI is installed, but cannot be the brain yet.".into(),
            });
        }
        if c.provider == "agy-cli" {
            // Not a brain either, but its signed-in state is known (or
            // not): the outcome says it, and nothing is selected.
            let say = if self.status_unknown {
                "Antigravity CLI is installed, but cannot be the brain yet."
            } else if *self.signed_in.lock().unwrap() {
                "Antigravity CLI is signed in, but cannot be the brain yet."
            } else {
                NOT_SIGNED_IN
            };
            return Ok(SwitchOutcome {
                status: "installed".into(),
                provider: c.provider.clone(),
                provider_name: "Antigravity CLI".into(),
                model: String::new(),
                effort: None,
                say_now: say.into(),
            });
        }
        self.switch(c, SwitchOrigin::Direct).await
    }
    fn open_settings(&self) {
        *self.settings.lock().unwrap() += 1;
    }
    async fn cli_check(&self, c: &BrainChoice) -> ApiResult<CliCheck> {
        let signed_out = !*self.signed_in.lock().unwrap();
        match c.provider.as_str() {
            "codex-cli" if signed_out => Ok(CliCheck::SignIn(CliSignIn {
                name: "Codex".into(),
                command: "codex login".into(),
                methods: methods(),
                left: None,
                terminal: false,
                setup: false,
            })),
            // A status that concludes nothing is not a reason to ask.
            "agy-cli" if signed_out && !self.status_unknown => {
                let m = |id: &str, label: &str, way| CliSignInMethod {
                    id: id.into(),
                    label: label.into(),
                    way,
                };
                Ok(CliCheck::SignIn(CliSignIn {
                    name: "Antigravity CLI".into(),
                    command: "agy".into(),
                    methods: vec![
                        m("google", "Google OAuth", CliSignInWay::Here),
                        m(
                            "cloud",
                            "Use a Google Cloud project",
                            CliSignInWay::Terminal("agy".into()),
                        ),
                    ],
                    left: Some(NOT_SIGNED_IN.into()),
                    terminal: false,
                    setup: false,
                }))
            }
            _ => Ok(CliCheck::Ready),
        }
    }
    async fn open_sign_in_method(&self, _: &BrainChoice, method: &str) -> ApiResult<()> {
        self.terminals.lock().unwrap().push(method.into());
        Ok(())
    }
    async fn sign_in_start(&self, _: &BrainChoice, method: &str) -> ApiResult<()> {
        self.started.lock().unwrap().push(method.into());
        *self.view.lock().unwrap() = Some(self.script.lock().unwrap().clone());
        Ok(())
    }
    async fn sign_in_view(&self, _: &BrainChoice) -> Option<CliSignInView> {
        self.view.lock().unwrap().clone()
    }
    async fn sign_in_code(&self, _: &BrainChoice, code: &str) -> ApiResult<()> {
        self.codes.lock().unwrap().push(code.into());
        if self.code_signs_in {
            *self.signed_in.lock().unwrap() = true;
            // The program ends by itself once signed in.
            if let Some(v) = self.view.lock().unwrap().as_mut() {
                v.running = false;
            }
        }
        Ok(())
    }
    fn sign_in_stop(&self) {
        *self.stops.lock().unwrap() += 1;
        *self.view.lock().unwrap() = None;
    }
}

struct Env {
    stage: Arc<Stage>,
    wf: Arc<Workflows>,
    host: Arc<Host>,
}

fn env(host: Host) -> Env {
    let stage = Stage::new("en");
    let host = Arc::new(host);
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::speaking("en")),
        vec![Arc::new(choose_brain::Def {
            brains: host.clone(),
        })],
        Duration::from_secs(600),
    );
    Env { stage, wf, host }
}

impl Env {
    async fn start(&self) {
        let args = json!({"setup": true}).as_object().unwrap().clone();
        self.wf
            .start("choose_brain", &args, Origin::Click)
            .await
            .unwrap();
        self.until("setup-provider").await;
    }

    async fn event(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
    }

    async fn step(&self) -> Option<String> {
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        Some(
            self.wf.status().await?["step"]["id"]
                .as_str()
                .unwrap()
                .to_string(),
        )
    }

    /// Waits for the step `id` (the sign-in steps poll the host).
    async fn until(&self, id: &str) {
        for _ in 0..400 {
            if self.step().await.as_deref() == Some(id) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("step {id:?} never came: {:?}", self.step().await);
    }

    async fn pick(&self, option: &str, then: &str) {
        self.event("answer", EventName::Select, json!(option)).await;
        self.until(then).await;
    }

    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene().unwrap()).unwrap()
    }

    /// Everything the stage and the engine keep that could persist or be
    /// read back: the scene, the resync, the workflow's status.
    async fn kept(&self) -> String {
        format!(
            "{}\n{}\n{:?}",
            self.scene(),
            self.stage.resync().join("\n"),
            self.wf.status().await
        )
    }
}

fn device_script() -> CliSignInView {
    CliSignInView {
        running: true,
        link: Some(LINK.into()),
        refused_link: false,
        code: Some("ABCD-12345".into()),
        wants_code: false,
    }
}

#[tokio::test]
async fn the_vendors_methods_are_choices_and_the_device_code_is_shown() {
    let e = env(Host {
        script: Mutex::new(device_script()),
        ..Default::default()
    });
    e.start().await;
    e.pick("codex-cli", "sign-in-method").await;
    let scene = e.scene();
    // The vendor's order, with its words.
    let at = |s: &str| scene.find(s).unwrap_or_else(|| panic!("{s}: {scene}"));
    assert!(at("Sign in with ChatGPT") < at("Sign in with Device Code"));
    assert!(at("Sign in with Device Code") < at("Sign in another way"));
    assert!(e.host.started.lock().unwrap().is_empty(), "nothing ran yet");

    // An API key is the user's, in Settings: never typed on the stage.
    e.event("answer", EventName::Select, json!("other")).await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(e.step().await.as_deref(), Some("sign-in-method"));
    assert_eq!(*e.host.settings.lock().unwrap(), 1);
    assert!(e.host.started.lock().unwrap().is_empty());

    // A method with no command the app may run: its command, a terminal.
    e.pick("chatgpt", "sign-in").await;
    assert!(e.scene().contains("codex login"));
    assert!(!e.scene().contains("sign-in-now"), "{}", e.scene());
    e.event("answer", EventName::Select, json!("open-terminal"))
        .await;
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert_eq!(*e.host.terminals.lock().unwrap(), ["chatgpt"]);
    assert!(e.host.started.lock().unwrap().is_empty());
    e.event("back", EventName::Press, json!(null)).await;
    e.until("setup-provider").await;

    // The device code: the host's sign-in starts on that click.
    e.pick("codex-cli", "sign-in-method").await;
    e.pick("device", "sign-in-live").await;
    assert_eq!(*e.host.started.lock().unwrap(), ["device"]);
    let scene = e.scene();
    assert!(
        scene.contains("ABCD-12345") && scene.contains(LINK),
        "{scene}"
    );
    assert!(!scene.contains("\"form\""), "no field without a prompt");

    // Not signed in yet while the program runs: the step stays.
    e.event("answer", EventName::Select, json!("check")).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    e.until("sign-in-live").await;
    assert!(e.scene().contains("Not signed in yet"), "{}", e.scene());
    assert_eq!(*e.host.stops.lock().unwrap(), 0);

    // Signed in on the vendor's page: the brain is set up, the program
    // stopped.
    *e.host.signed_in.lock().unwrap() = true;
    e.host.view.lock().unwrap().as_mut().unwrap().running = false;
    e.event("answer", EventName::Select, json!("check")).await;
    for _ in 0..200 {
        if e.wf.status().await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(e.wf.status().await.is_none(), "{:?}", e.step().await);
    assert_eq!(*e.host.switched.lock().unwrap(), ["codex-cli"]);
    assert!(*e.host.stops.lock().unwrap() >= 1);
}

#[tokio::test]
async fn the_page_s_code_goes_to_the_program_once_and_is_kept_nowhere() {
    let e = env(Host {
        script: Mutex::new(CliSignInView {
            code: None,
            wants_code: true,
            ..device_script()
        }),
        ..Default::default()
    });
    e.start().await;
    e.pick("codex-cli", "sign-in-method").await;
    e.pick("device", "sign-in-live").await;
    let scene = e.stage.scene().unwrap();
    let field = &scene.find("answer").unwrap().props["fields"][0];
    assert_eq!(field["id"], "code");
    assert!(field["pasteLabel"].is_string(), "the Paste button: {field}");

    // A model may not answer the step, give its value, or press on it.
    let answer = json!({"code": PAGE_CODE});
    let by_model =
        e.wf.answer_from_model(None, None, Some(&answer), None, None)
            .await;
    assert!(by_model.is_err(), "{by_model:?}");
    let by_values =
        e.wf.answer_from_model(None, None, None, answer.as_object(), None)
            .await;
    assert!(by_values.is_err(), "{by_values:?}");
    let by_press =
        e.wf.answer_from_model(None, None, None, None, Some("check"))
            .await;
    assert!(by_press.is_err(), "{by_press:?}");
    assert!(e.host.codes.lock().unwrap().is_empty());

    // The user's own submit: the code reaches the host once.
    e.event("answer", EventName::Submit, json!({"code": PAGE_CODE}))
        .await;
    for _ in 0..100 {
        if !e.host.codes.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(*e.host.codes.lock().unwrap(), [PAGE_CODE]);
    // Still signed out (a wrong code): the step comes back, its field
    // empty, and nothing kept holds the code.
    tokio::time::sleep(Duration::from_millis(200)).await;
    e.until("sign-in-live").await;
    let kept = e.kept().await;
    assert!(!kept.contains(PAGE_CODE), "{kept}");
    assert_eq!(*e.host.codes.lock().unwrap(), [PAGE_CODE], "sent once");

    // An empty field is only a check: nothing is sent.
    e.event("answer", EventName::Submit, json!({"code": "  "}))
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    e.until("sign-in-live").await;
    assert_eq!(e.host.codes.lock().unwrap().len(), 1);

    // Back leaves the sign-in: its program is stopped.
    e.event("back", EventName::Press, json!(null)).await;
    e.until("setup-provider").await;
    assert_eq!(*e.host.stops.lock().unwrap(), 1);
}

#[tokio::test]
async fn a_code_that_signs_in_sets_the_brain_up() {
    let e = env(Host {
        script: Mutex::new(CliSignInView {
            code: None,
            wants_code: true,
            ..device_script()
        }),
        code_signs_in: true,
        ..Default::default()
    });
    e.start().await;
    e.pick("codex-cli", "sign-in-method").await;
    e.pick("device", "sign-in-live").await;
    e.event("answer", EventName::Submit, json!({"code": PAGE_CODE}))
        .await;
    for _ in 0..200 {
        if e.wf.status().await.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(e.wf.status().await.is_none(), "{:?}", e.step().await);
    assert_eq!(*e.host.codes.lock().unwrap(), [PAGE_CODE]);
    assert_eq!(*e.host.switched.lock().unwrap(), ["codex-cli"]);
}

#[tokio::test]
async fn an_unknown_link_or_a_program_that_shows_nothing_leads_to_the_terminal() {
    // A link the host does not know: not opened, the sign-in stopped.
    let e = env(Host {
        script: Mutex::new(CliSignInView {
            running: true,
            refused_link: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    e.start().await;
    e.pick("codex-cli", "sign-in-method").await;
    e.event("answer", EventName::Select, json!("device")).await;
    for _ in 0..200 {
        if *e.host.stops.lock().unwrap() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    e.until("sign-in-method").await;
    assert_eq!(*e.host.stops.lock().unwrap(), 1);
    let scene = e.scene();
    assert!(scene.contains("does not recognise"), "{scene}");
    assert!(scene.contains("terminal"), "{scene}");

    // A program that ends without showing anything, still signed out.
    let e = env(Host {
        script: Mutex::new(CliSignInView::default()),
        ..Default::default()
    });
    e.start().await;
    e.pick("codex-cli", "sign-in-method").await;
    e.event("answer", EventName::Select, json!("device")).await;
    for _ in 0..200 {
        if *e.host.stops.lock().unwrap() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    e.until("sign-in-method").await;
    assert!(e.scene().contains("showed nothing"), "{}", e.scene());
}

#[tokio::test]
async fn a_program_that_is_not_a_brain_is_never_a_made_choice() {
    let e = env(Host::default());
    e.start().await;
    e.event("answer", EventName::Select, json!("grok-cli"))
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Still on the cards, with why; nothing was selected.
    assert_eq!(e.step().await.as_deref(), Some("setup-provider"));
    assert!(
        e.scene().contains("cannot be the brain yet"),
        "{}",
        e.scene()
    );
    assert!(e.host.switched.lock().unwrap().is_empty());
}

/// A program that is not a brain but has a sign-in: signed out, the same
/// sign-in steps; signed in, the cards say so and nothing is selected.
#[tokio::test]
async fn a_program_that_is_not_a_brain_is_signed_in_from_the_stage() {
    let e = env(Host {
        script: Mutex::new(CliSignInView {
            code: None,
            wants_code: true,
            ..device_script()
        }),
        code_signs_in: true,
        ..Default::default()
    });
    e.start().await;
    e.pick("agy-cli", "sign-in-method").await;
    let scene = e.scene();
    assert!(scene.contains("Google OAuth"), "{scene}");
    assert!(scene.contains("Use a Google Cloud project"), "{scene}");

    // Left without signing in: the cards say where that leaves it.
    e.event("back", EventName::Press, json!(null)).await;
    e.until("setup-provider").await;
    assert!(e.scene().contains(NOT_SIGNED_IN), "{}", e.scene());

    // The host-run sign-in, then the code its page gives.
    e.pick("agy-cli", "sign-in-method").await;
    e.pick("google", "sign-in-live").await;
    assert_eq!(*e.host.started.lock().unwrap(), ["google"]);
    e.event("answer", EventName::Submit, json!({"code": PAGE_CODE}))
        .await;
    e.until("setup-provider").await;
    assert_eq!(*e.host.codes.lock().unwrap(), [PAGE_CODE]);
    let kept = e.kept().await;
    assert!(!kept.contains(PAGE_CODE), "{kept}");
    assert!(
        kept.contains("Antigravity CLI is signed in, but cannot be the brain yet."),
        "{kept}"
    );
    // Signed in, yet nothing selected, and the workflow still asks.
    assert!(e.host.switched.lock().unwrap().is_empty());
    assert!(*e.host.stops.lock().unwrap() >= 1, "its program stopped");

    // Picked again, already signed in: straight to the same outcome.
    e.event("answer", EventName::Select, json!("agy-cli")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(e.step().await.as_deref(), Some("setup-provider"));
    assert!(e.scene().contains("is signed in"), "{}", e.scene());
    assert_eq!(e.host.started.lock().unwrap().len(), 1, "no second sign-in");
}

/// A status command that concludes nothing: no sign-in is asked, the
/// plain outcome.
#[tokio::test]
async fn an_unknown_signed_in_state_asks_nothing() {
    let e = env(Host {
        status_unknown: true,
        ..Default::default()
    });
    e.start().await;
    e.event("answer", EventName::Select, json!("agy-cli")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(e.step().await.as_deref(), Some("setup-provider"));
    let scene = e.scene();
    assert!(
        scene.contains("Antigravity CLI is installed, but cannot be the brain yet."),
        "{scene}"
    );
    assert!(e.host.started.lock().unwrap().is_empty());
    assert!(e.host.switched.lock().unwrap().is_empty());
}
