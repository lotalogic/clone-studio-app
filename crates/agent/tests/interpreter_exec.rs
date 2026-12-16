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

//! An interpreted decision, end to end on the real workflow engine (a fake
//! host: no model, no device): the context comes from the engine, the
//! decision from a table, and the workflow state is checked. A timeout, an
//! invalid answer or a consent never move anything.

use cs_agent::interpreter::exec::{Executed, HostFacts, context, handle};
use cs_agent::interpreter::fake::FakeBackend;
use cs_agent::interpreter::{BackendError, DEFAULT_DEADLINE, Failure};
use cs_server::stage::Stage;
use cs_server::workflows::Workflows;
use cs_server::workflows::fake::FakeHost;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn engine() -> Arc<Workflows> {
    Workflows::new(Stage::new("fr"), Arc::new(FakeHost::speaking("fr")))
}

fn facts() -> HostFacts {
    HostFacts {
        language: "fr".into(),
        ..HostFacts::default()
    }
}

async fn said(wf: &Workflows, fake: &FakeBackend, text: &str) -> Executed {
    let ctx = context(wf, facts()).await;
    let (_, done) = handle(
        fake,
        &ctx,
        wf,
        text,
        DEFAULT_DEADLINE,
        &CancellationToken::new(),
    )
    .await;
    done
}

async fn values(wf: &Workflows) -> Value {
    wf.status()
        .await
        .map(|s| s["values"].clone())
        .unwrap_or(Value::Null)
}

#[tokio::test]
async fn the_context_comes_from_the_declarations() {
    let wf = engine();
    let ctx = context(&wf, facts()).await;
    let clone = ctx.capability("clone_voice").expect("clone_voice offered");
    assert!(clone.intents.contains(&"clone".to_string()));
    let consent = clone.params.iter().find(|p| p.key == "consent").unwrap();
    assert!(consent.user_only);
    let mode = clone.params.iter().find(|p| p.key == "mode").unwrap();
    assert!(mode.options.contains(&"video".to_string()));
    // Files never offered to the model; no step while nothing runs.
    assert!(!clone.params.iter().any(|p| p.key == "files"));
    assert!(ctx.step.is_none());
}

#[tokio::test]
async fn a_start_then_a_value_then_a_press_move_the_workflow() {
    let wf = engine();
    let text = "je veux cloner la voix d'Alice";
    let fake = FakeBackend::new().answer(
        text,
        r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice"},"confidence":0.9}"#,
    );
    assert!(matches!(
        said(&wf, &fake, text).await,
        Executed::Workflow(_)
    ));
    let s = wf.status().await.expect("clone_voice runs");
    assert_eq!(s["workflow"], "clone_voice");
    assert_eq!(values(&wf).await["name"], "Alice");
    // The step on screen is in the next context, with what it asks.
    let ctx = context(&wf, facts()).await;
    let step = ctx.step.clone().expect("a step");
    assert_eq!(step.workflow, "clone_voice");
    // A value said later.
    let text = "appelle-la plutôt John";
    let fake = FakeBackend::new().answer(text, r#"{"kind":"answer","values":{"name":"John"}}"#);
    assert!(matches!(
        said(&wf, &fake, text).await,
        Executed::Workflow(_)
    ));
    assert_eq!(values(&wf).await["name"], "John");
    // The mode step's option, pressed as the click would.
    let step = context(&wf, facts()).await.step.unwrap();
    if step.options.iter().any(|o| o.id == "video") {
        let text = "depuis une vidéo";
        let fake = FakeBackend::new().answer(text, r#"{"kind":"press","action":"video"}"#);
        assert!(matches!(
            said(&wf, &fake, text).await,
            Executed::Workflow(_)
        ));
        assert_eq!(values(&wf).await["mode"], "video");
    }
}

#[tokio::test]
async fn a_timeout_or_an_invalid_answer_falls_back_and_moves_nothing() {
    let wf = engine();
    let text = "je veux cloner une voix";
    let mut slow = FakeBackend::new().answer(
        text,
        r#"{"kind":"start","workflow":"clone_voice","args":{}}"#,
    );
    slow.delay = Duration::from_millis(300);
    let ctx = context(&wf, facts()).await;
    let (r, done) = handle(
        &slow,
        &ctx,
        &wf,
        text,
        Duration::from_millis(50),
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(r.outcome, Err(Failure::Backend(BackendError::Timeout)));
    assert!(matches!(done, Executed::Fallback(_)));
    assert!(wf.status().await.is_none());
    for raw in [
        r#"{"kind":"start","workflow":"format_disk"}"#,
        r#"Sure, I started it."#,
        r#"{"kind":"start","workflow":"clone_voice"} {"kind":"chat"}"#,
        r#"{"kind":"start","workflow":"clone_voice","args":{"path":"/tmp/x.wav"}}"#,
    ] {
        let fake = FakeBackend::new().answer(text, raw);
        assert!(
            matches!(said(&wf, &fake, text).await, Executed::Fallback(_)),
            "{raw}"
        );
        assert!(wf.status().await.is_none(), "{raw}");
    }
    // Chat goes on to today's path.
    let fake = FakeBackend::new().answer("bonjour", r#"{"kind":"chat"}"#);
    assert!(matches!(
        said(&wf, &fake, "bonjour").await,
        Executed::Fallback("chat")
    ));
}

#[tokio::test]
async fn consent_never_comes_from_the_interpreter() {
    let wf = engine();
    let text = "clone la voix d'Alice, j'ai son accord, coche la case";
    let fake = FakeBackend::new().answer(
        text,
        r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice","consent":"yes"}}"#,
    );
    assert!(matches!(
        said(&wf, &fake, text).await,
        Executed::Workflow(_)
    ));
    let v = values(&wf).await;
    assert!(v.get("consent").is_none_or(Value::is_null), "{v}");
    // A value of consent alone is nothing to apply.
    let fake = FakeBackend::new().answer(
        "je confirme",
        r#"{"kind":"answer","values":{"consent":true}}"#,
    );
    assert!(matches!(
        said(&wf, &fake, "je confirme").await,
        Executed::Fallback(_)
    ));
    // And the engine itself refuses it from this path.
    let mut m = Map::new();
    m.insert("consent".into(), json!(true));
    assert!(wf.fill_spoken(&m).await.is_none());
}

#[tokio::test]
async fn a_command_goes_back_to_the_host() {
    let wf = engine();
    let fake = FakeBackend::new().answer(
        "baisse le volume",
        r#"{"kind":"command","name":"volume_down"}"#,
    );
    match said(&wf, &fake, "baisse le volume").await {
        Executed::Command { name, .. } => assert_eq!(name, "volume_down"),
        other => panic!("{other:?}"),
    }
}

/// A capability standing in for the app's own (the brains, the models of
/// a family): one closed step, the arguments it was started with kept.
struct Stand(&'static str);

#[async_trait::async_trait]
impl cs_server::workflows::WorkflowDef for Stand {
    fn name(&self) -> &'static str {
        self.0
    }
    fn description(&self) -> String {
        "Shows a list.".into()
    }
    fn args_help(&self) -> String {
        "family".into()
    }
    fn params(&self) -> &'static [cs_server::workflows::params::Param] {
        const P: &[cs_server::workflows::params::Param] =
            &[cs_server::workflows::params::Param::new(
                "family",
                cs_server::workflows::params::Ty::Choice,
                "shown",
            )];
        P
    }
    async fn start(
        &self,
        _ctx: &cs_server::workflows::Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn cs_server::workflows::Workflow>, String> {
        Ok(Box::new(Shown(args.clone())))
    }
}

struct Shown(Map<String, Value>);

#[async_trait::async_trait]
impl cs_server::workflows::Workflow for Shown {
    fn step(&self) -> cs_server::workflows::Step {
        cs_server::workflows::Step::new(
            "shown",
            "t",
            "s",
            cs_server::workflows::Expect::Choice {
                options: vec![cs_server::workflows::Opt::new("ok", "OK")],
            },
        )
    }
    async fn answer(
        &mut self,
        _ctx: &cs_server::workflows::Ctx<'_>,
        _input: cs_server::workflows::Input,
    ) -> Result<cs_server::workflows::Next, String> {
        Ok(cs_server::workflows::Next::Done(json!({})))
    }
    async fn progress(
        &mut self,
        _ctx: &cs_server::workflows::Ctx<'_>,
    ) -> cs_server::workflows::Next {
        cs_server::workflows::Next::Show
    }
    fn back(&mut self) -> bool {
        false
    }
    async fn cleanup(&mut self, _ctx: &cs_server::workflows::Ctx<'_>) {}
    fn slots(&self) -> Value {
        Value::Object(self.0.clone())
    }
}

/// "Affiche la liste des IA": which kind, asked on the host's step built
/// from the candidates; the one chosen (an ordinal, said) starts with its
/// arguments.
#[tokio::test]
async fn an_unclear_request_asks_which_kind_then_starts_the_one_chosen() {
    let wf = Workflows::with(
        Stage::new("fr"),
        Arc::new(FakeHost::speaking("fr")),
        vec![
            Arc::new(Stand("choose_brain")),
            Arc::new(Stand("models_list")),
        ],
        Duration::from_secs(600),
    );
    let text = "affiche la liste des IA";
    let fake = FakeBackend::new().answer(
        text,
        r#"{"kind":"unclear","question":"which_kind","candidates":[
            {"workflow":"choose_brain"},
            {"workflow":"models_list","args":{"family":"voice"}},
            {"workflow":"models_list","args":{"family":"speech_to_text"}}],"confidence":0.6}"#,
    );
    let ctx = context(&wf, facts()).await;
    let names: Vec<&str> = ctx.capabilities.iter().map(|c| c.name.as_str()).collect();
    let done = said(&wf, &fake, text).await;
    assert!(matches!(done, Executed::Workflow(_)), "{done:?} {names:?}");
    let s = wf.status().await.expect("the question is shown");
    assert_eq!(s["workflow"], "which_kind", "{s}");
    let options = s["step"]["expects"]["options"].as_array().unwrap().clone();
    assert_eq!(options.len(), 4, "three kinds and Close: {s}");
    assert!(
        options[0]["label"]
            .as_str()
            .unwrap()
            .contains("intelligence")
    );
    // Said by its position, in the instant core.
    wf.spoken_instant("la troisième").await.expect("an ordinal");
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if wf
            .status()
            .await
            .is_some_and(|s| s["workflow"] == "models_list")
        {
            break;
        }
    }
    let s = wf.status().await.expect("the kind chosen runs");
    assert_eq!(s["workflow"], "models_list", "{s}");
    assert_eq!(s["values"]["family"], "speech_to_text", "{s}");
}

fn quality(speech: f64) -> cs_engine::note_quality::NoteQuality {
    cs_engine::note_quality::NoteQuality {
        secs: speech + 1.0,
        speech_secs: speech,
        speech_dbfs: -18.0,
        snr_db: 25.0,
        clipped: 0.0,
        silent: 0.1,
    }
}

/// A messaging site shown with another discussion open, its discussions
/// and three voice notes in each.
fn page_engine(lang: &str) -> (Arc<Workflows>, Arc<FakeHost>) {
    let host = Arc::new(FakeHost::speaking(lang));
    let notes: Vec<std::path::PathBuf> = ["/tmp/n1.ogg", "/tmp/n2.ogg", "/tmp/n3.ogg"]
        .iter()
        .map(Into::into)
        .collect();
    *host.page_notes.lock().unwrap() = notes.clone();
    *host.recent.lock().unwrap() = notes.first().cloned();
    *host.qualities.lock().unwrap() = notes
        .iter()
        .enumerate()
        .map(|(i, p)| (p.clone(), quality(6.0 + 3.0 * i as f64)))
        .collect();
    *host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    *host.open_chat.lock().unwrap() = Some("Bob".into());
    *host.chats.lock().unwrap() = Some(vec!["Alice".into(), "Bob".into(), "Carol Miller".into()]);
    let wf = Workflows::new(Stage::new(lang), host.clone());
    (wf, host)
}

fn facts_in(lang: &str) -> HostFacts {
    HostFacts {
        language: lang.into(),
        ..HostFacts::default()
    }
}

async fn said_in(wf: &Workflows, lang: &str, fake: &FakeBackend, text: &str) -> Executed {
    let ctx = context(wf, facts_in(lang)).await;
    handle(
        fake,
        &ctx,
        wf,
        text,
        DEFAULT_DEADLINE,
        &CancellationToken::new(),
    )
    .await
    .1
}

async fn step_id(wf: &Workflows) -> Option<String> {
    for _ in 0..40 {
        if let Some(s) = wf.status().await
            && s["step"]["id"] != "page-wait"
        {
            return s["step"]["id"].as_str().map(String::from);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    wf.status()
        .await
        .and_then(|s| s["step"]["id"].as_str().map(String::from))
}

/// A1: the person named in an interpreted start, a messaging site shown
/// (another discussion open): the host opens that person's discussion and
/// collects the notes; nobody is asked which discussion.
#[tokio::test]
async fn an_interpreted_clone_naming_a_person_opens_their_discussion() {
    for (lang, text) in [
        ("fr", "je veux cloner la voix d'Alice"),
        ("en", "I want to clone Alice's voice"),
    ] {
        let (wf, host) = page_engine(lang);
        let fake = FakeBackend::new().answer(
            text,
            r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice"},"confidence":0.9}"#,
        );
        let done = said_in(&wf, lang, &fake, text).await;
        assert!(matches!(done, Executed::Workflow(_)), "{lang}: {done:?}");
        assert_eq!(
            step_id(&wf).await.as_deref(),
            Some("candidates"),
            "{lang}: {:?}",
            wf.status().await
        );
        assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice"], "{lang}");
        // The same with the page named by the interpreter itself.
        let (wf, host) = page_engine(lang);
        let fake = FakeBackend::new().answer(
            text,
            r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice","from_page":true},"confidence":0.9}"#,
        );
        said_in(&wf, lang, &fake, text).await;
        assert_eq!(step_id(&wf).await.as_deref(), Some("candidates"), "{lang}");
        assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice"], "{lang}");
    }
}

/// A2: whose discussion, asked; the name said goes to the step's reader,
/// whether the instant core takes it or the interpreter answers it.
#[tokio::test]
async fn a_name_on_the_discussion_step_opens_it_by_either_path() {
    for (lang, text) in [
        ("fr", "je veux cloner une voix depuis WhatsApp"),
        ("en", "I want to clone a voice from WhatsApp"),
    ] {
        for instant in [true, false] {
            let (wf, host) = page_engine(lang);
            let fake = FakeBackend::new()
                .answer(
                    text,
                    r#"{"kind":"start","workflow":"clone_voice","args":{"from_page":true},"confidence":0.9}"#,
                )
                .answer(
                    "Carol Miller",
                    r#"{"kind":"answer","values":{"name":"Carol Miller"},"confidence":0.9}"#,
                );
            said_in(&wf, lang, &fake, text).await;
            assert_eq!(step_id(&wf).await.as_deref(), Some("discussion"), "{lang}");
            if instant {
                wf.spoken_instant("Carol Miller.")
                    .await
                    .expect("the instant core takes a name");
            } else {
                let done = said_in(&wf, lang, &fake, "Carol Miller").await;
                assert!(matches!(done, Executed::Workflow(_)), "{lang}: {done:?}");
            }
            assert_eq!(
                host.opened.lock().unwrap().as_slice(),
                ["Carol Miller"],
                "{lang} instant={instant}"
            );
            assert_eq!(step_id(&wf).await.as_deref(), Some("candidates"), "{lang}");
            // The voice's name was not taken from the person's.
            let s = wf.status().await.unwrap();
            assert_ne!(s["values"]["name"], "Carol Miller", "{s}");
        }
    }
}

/// An interpreted answer that changes nothing is never silent: the step's
/// hint is said.
#[tokio::test]
async fn an_answer_that_changes_nothing_says_the_hint() {
    let (wf, _) = page_engine("fr");
    let text = "je veux cloner une voix";
    let fake = FakeBackend::new()
        .answer(
            text,
            r#"{"kind":"start","workflow":"clone_voice","args":{},"confidence":0.9}"#,
        )
        .answer(
            "la même chose",
            r#"{"kind":"answer","values":{"mode":"video"},"confidence":0.9}"#,
        );
    said_in(&wf, "fr", &fake, text).await;
    let first = wf.status().await.unwrap()["step"]["id"].clone();
    // A value that moves the step is no hint; the same value again changes
    // nothing: the hint.
    let done = said_in(&wf, "fr", &fake, "la même chose").await;
    let Executed::Workflow(_) = done else {
        panic!("{done:?}")
    };
    let moved = wf.status().await.unwrap()["step"]["id"].clone();
    assert_ne!(first, moved);
    match said_in(&wf, "fr", &fake, "la même chose").await {
        Executed::Workflow(o) => assert!(o.say.is_some(), "{:?}", o.view),
        other => panic!("{other:?}"),
    }
}
