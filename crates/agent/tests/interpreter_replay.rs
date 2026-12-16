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

//! The interpreter's safety net (docs/interpreter.md, "Replayed with
//! fakes"): the requests of a day of driving the app, replayed on the real
//! workflow engine with the decisions the interpreter took then (a scripted
//! backend), fake hosts (no model, no page, no device). Each case checks
//! where the flow lands: the step on screen, what the host opened, what
//! the confirm is about to send. Nothing is ever sent here (the trusted
//! confirm needs a click).

use cs_agent::interpreter::exec::{Executed, HostFacts, context, handle};
use cs_agent::interpreter::fake::FakeBackend;
use cs_agent::interpreter::{DEFAULT_DEADLINE, VoiceEntity};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::voice_message::{self, FakeMessages, MessageVoice};
use cs_server::workflows::{
    Ctx, Expect, Input, Next, Opt, Step, Workflow, WorkflowDef, Workflows, params,
};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A stand-in for a list the app shows (the brains, the models of a
/// family): its own tests are cs-server's; here, only that the
/// interpreter's start reaches it with its arguments.
struct Stand(&'static str);

#[async_trait::async_trait]
impl WorkflowDef for Stand {
    fn name(&self) -> &'static str {
        self.0
    }
    fn description(&self) -> String {
        "Shows a list.".into()
    }
    fn args_help(&self) -> String {
        "family".into()
    }
    fn params(&self) -> &'static [params::Param] {
        const P: &[params::Param] = &[params::Param::new("family", params::Ty::Choice, "shown")];
        P
    }
    async fn start(
        &self,
        _ctx: &Ctx<'_>,
        args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        Ok(Box::new(Shown(args.clone())))
    }
}

struct Shown(Map<String, Value>);

#[async_trait::async_trait]
impl Workflow for Shown {
    fn step(&self) -> Step {
        Step::new(
            "shown",
            "t",
            "s",
            Expect::Choice {
                options: vec![Opt::new("ok", "OK")],
            },
        )
    }
    async fn answer(&mut self, _ctx: &Ctx<'_>, _input: Input) -> Result<Next, String> {
        Ok(Next::Done(json!({})))
    }
    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }
    fn back(&mut self) -> bool {
        false
    }
    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
    fn slots(&self) -> Value {
        Value::Object(self.0.clone())
    }
}

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    msgs: Arc<FakeMessages>,
    wf: Arc<Workflows>,
    _dir: tempfile::TempDir,
    lang: &'static str,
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

/// The app as it was that day: the messaging site shown with a discussion
/// open, its discussions (one of three words, not among the first rows:
/// the host's search finds it), three voice notes, the user's voices Alice
/// and Bob, a folder with a sound to pick.
fn env(lang: &'static str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("note.ogg"), b"x").unwrap();
    let root = root.canonicalize().unwrap();
    let stage = Stage::new(lang);
    let host = Arc::new(FakeHost::speaking(lang));
    *host.start.lock().unwrap() = Some(root);
    *host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    *host.open_chat.lock().unwrap() = Some("Carol Miller".into());
    *host.chats.lock().unwrap() = Some(vec![
        "Alice".into(),
        "Carol Miller".into(),
        "Bob Miller Taylor".into(),
    ]);
    *host.voice_names.lock().unwrap() = vec!["Alice".into(), "Bob".into()];
    let notes: Vec<PathBuf> = ["/tmp/n1.ogg", "/tmp/n2.ogg", "/tmp/n3.ogg"]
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
    let voice = |id: &str, name: &str| MessageVoice {
        id: id.into(),
        name: name.into(),
        someone_else: true,
        model: None,
    };
    let msgs = Arc::new(FakeMessages {
        voices: vec![voice("v-alice", "Alice"), voice("v-bob", "Bob")],
        session: None,
        ..FakeMessages::default()
    });
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(cs_server::workflows::open_files::Def),
            Arc::new(voice_message::Def::new(msgs.clone())),
            Arc::new(cs_server::workflows::clone_voice::Def),
            Arc::new(cs_server::workflows::open_discussion::Def),
            Arc::new(Stand("choose_brain")),
            Arc::new(Stand("models_list")),
        ],
        Duration::from_secs(600),
    );
    Env {
        stage,
        host,
        msgs,
        wf,
        _dir: dir,
        lang,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
}

impl Env {
    fn facts(&self) -> HostFacts {
        let v = |name: &str| VoiceEntity {
            name: name.into(),
            language: self.lang.into(),
            model: "zonos3-mini".into(),
        };
        HostFacts {
            language: self.lang.into(),
            voices: vec![v("Alice"), v("Bob")],
            sites: cs_server::messaging_sites::all()
                .into_iter()
                .map(|s| cs_agent::interpreter::SiteEntity {
                    id: s.id,
                    name: s.name,
                })
                .collect(),
            ..HostFacts::default()
        }
    }
    /// One utterance on the interpreter's path, as the app runs it: the
    /// instant core first, then the scripted decision.
    async fn heard(&self, fake: &FakeBackend, text: &str) -> &'static str {
        if self.wf.spoken_instant(text).await.is_some() {
            settle().await;
            return "instant";
        }
        let ctx = context(&self.wf, self.facts()).await;
        let (_, done) = handle(
            fake,
            &ctx,
            &self.wf,
            text,
            DEFAULT_DEADLINE,
            &CancellationToken::new(),
        )
        .await;
        settle().await;
        match done {
            Executed::Workflow(_) => "executed",
            Executed::Command { .. } => "command",
            Executed::Fallback(why) => why,
        }
    }
    async fn at(&self) -> Option<(String, String)> {
        for _ in 0..40 {
            let s = self.wf.status().await;
            if s.as_ref()
                .is_none_or(|s| s["step"]["id"] != "page-wait" && s["step"]["id"] != "vm-page")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf.status().await.map(|s| {
            (
                s["workflow"].as_str().unwrap_or("").to_string(),
                s["step"]["id"].as_str().unwrap_or("").to_string(),
            )
        })
    }
    async fn values(&self) -> Value {
        self.wf
            .status()
            .await
            .map(|s| s["values"].clone())
            .unwrap_or(Value::Null)
    }
    async fn files(&self, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: "files".into(),
            name: EventName::Press,
            value: Some(value),
        });
        settle().await;
    }
    fn entry(&self, name: &str) -> String {
        let n = self.stage.scene().unwrap();
        let f = n.find("files").expect("the picker").clone();
        f.props["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .unwrap_or_else(|| panic!("{name} not listed"))["id"]
            .as_str()
            .unwrap()
            .to_string()
    }
    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
}

fn pair(w: &str, s: &str) -> Option<(String, String)> {
    Some((w.into(), s.into()))
}

/// "Show the speech recognition models": the models of that family.
#[tokio::test]
async fn the_models_list() {
    for (lang, text) in [
        ("fr", "montre les modèles de reconnaissance vocale"),
        ("en", "show the speech recognition models"),
    ] {
        let e = env(lang);
        let fake = FakeBackend::new().answer(
            text,
            r#"{"kind":"start","workflow":"models_list","args":{"family":"speech_to_text"},"confidence":0.9}"#,
        );
        assert_eq!(e.heard(&fake, text).await, "executed", "{lang}");
        assert_eq!(e.at().await, pair("models_list", "shown"), "{lang}");
        assert_eq!(e.values().await["family"], "speech_to_text");
    }
}

/// "Which brain can I use": the brain chooser.
#[tokio::test]
async fn the_brains_list() {
    let e = env("fr");
    let text = "affiche les cerveaux disponibles";
    let fake = FakeBackend::new().answer(
        text,
        r#"{"kind":"start","workflow":"choose_brain","confidence":0.9}"#,
    );
    assert_eq!(e.heard(&fake, text).await, "executed");
    assert_eq!(e.at().await, pair("choose_brain", "shown"));
}

/// "Show the list of AIs": which kind, asked; the one chosen starts.
#[tokio::test]
async fn which_kind_then_the_one_chosen() {
    let e = env("fr");
    let text = "affiche la liste des IA";
    let fake = FakeBackend::new().answer(
        text,
        r#"{"kind":"unclear","question":"which_kind","candidates":[
            {"workflow":"choose_brain"},
            {"workflow":"models_list","args":{"family":"voice"}},
            {"workflow":"models_list","args":{"family":"speech_to_text"}}],"confidence":0.6}"#,
    );
    assert_eq!(e.heard(&fake, text).await, "executed");
    assert_eq!(
        e.at().await.map(|a| a.0),
        Some(cs_server::workflows::which_kind::NAME.to_string())
    );
    assert_eq!(e.heard(&fake, "la deuxième").await, "instant");
    settle().await;
    assert_eq!(e.at().await, pair("models_list", "shown"));
    assert_eq!(e.values().await["family"], "voice");
}

/// "Send a voice message to <a discussion of three words> with the voice
/// of Alice": the discussion opened by the host (not among the rows shown:
/// found by its search), only the text asked, then the trusted confirm
/// with that discussion and that voice; nothing sent without the click.
#[tokio::test]
async fn a_send_to_a_discussion_found_by_search_with_a_named_voice() {
    let e = env("fr");
    let text = "envoie un message vocal à Bob Miller Taylor avec la voix d'Alice";
    let fake = FakeBackend::new()
        .answer(
            text,
            r#"{"kind":"start","workflow":"send_voice_message","args":{"to":"Bob Miller Taylor","voice":"Alice","site":"whatsapp"},"confidence":0.9}"#,
        )
        .answer(
            "je serai là à huit heures",
            r#"{"kind":"answer","values":{"text":"je serai là à huit heures"},"confidence":0.9}"#,
        );
    assert_eq!(e.heard(&fake, text).await, "executed");
    assert_eq!(e.at().await, pair("send_voice_message", "vm-text"));
    assert_eq!(
        e.host.opened.lock().unwrap().as_slice(),
        ["Bob Miller Taylor"]
    );
    // The text, dictated by the instant core.
    assert_eq!(e.heard(&fake, "je serai là à huit heures").await, "instant");
    assert!(e.scene().contains("je serai là à huit heures"));
    assert_eq!(e.heard(&fake, "continuer").await, "instant");
    settle().await;
    assert_eq!(e.at().await, pair("send_voice_message", "vm-confirm"));
    assert!(
        e.msgs
            .calls()
            .iter()
            .any(|c| c == "generate v-alice je serai là à huit heures"),
        "{:?}",
        e.msgs.calls()
    );
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("send")));
    // The developer driver's view of the confirm: what is about to be sent
    // (the voice, the text) and the node to press.
    #[cfg(debug_assertions)]
    {
        let v = e.wf.dev_view().expect("a step");
        assert!(v["confirm"].is_string(), "{v}");
        let texts = v["trusted_texts"].to_string();
        assert!(texts.contains("je serai là à huit heures"), "{v}");
        assert!(texts.contains("Alice"), "{v}");
    }
}

/// The file picker, a file selected, then "send it as a voice message to
/// <the discussion open>": straight to the confirm (no file, recipient or
/// form asked).
#[tokio::test]
async fn a_picked_file_sent_as_a_voice_message_to_the_open_discussion() {
    let e = env("fr");
    let text = "ouvre un fichier";
    let fake = FakeBackend::new()
        .answer(
            text,
            r#"{"kind":"start","workflow":"open_files","confidence":0.9}"#,
        )
        .answer(
            "envoie-le comme message vocal à Carol Miller",
            r#"{"kind":"start","workflow":"send_voice_message","args":{"to":"Carol Miller","form":"voice_message"},"confidence":0.9}"#,
        );
    assert_eq!(e.heard(&fake, text).await, "executed");
    assert_eq!(e.at().await, pair("open_files", "of-pick"));
    let id = e.entry("note.ogg");
    e.files(json!({"action": "select", "entry": id, "how": "one"}))
        .await;
    e.files(json!({"action": "confirm"})).await;
    assert_eq!(e.at().await, pair("open_files", "of-picked"));
    // Read by the instant core (the step's own "send" option, said) or by
    // the interpreter (a start of the send): the same landing.
    let how = e
        .heard(&fake, "envoie-le comme message vocal à Carol Miller")
        .await;
    assert!(how == "instant" || how == "executed", "{how}");
    assert_eq!(e.at().await, pair("send_voice_message", "vm-confirm"));
    // The open discussion is the recipient: nothing searched.
    assert!(e.host.asked.lock().unwrap().is_empty());
    assert!(
        e.msgs.calls().iter().any(|c| c.starts_with("use_file")),
        "{:?}",
        e.msgs.calls()
    );
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("send")));
}

/// "I want to clone Alice's voice" with the site shown and another
/// discussion open: her discussion opened by the host, the notes collected
/// and offered; nobody asked which discussion.
#[tokio::test]
async fn a_clone_from_the_page_with_the_person_named() {
    for (lang, text) in [
        ("fr", "je veux cloner la voix d'Alice"),
        ("en", "I want to clone Alice's voice"),
    ] {
        let e = env(lang);
        let fake = FakeBackend::new().answer(
            text,
            r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice"},"confidence":0.9}"#,
        );
        assert_eq!(e.heard(&fake, text).await, "executed", "{lang}");
        assert_eq!(e.at().await, pair("clone_voice", "candidates"), "{lang}");
        assert_eq!(
            e.host.opened.lock().unwrap().as_slice(),
            ["Alice"],
            "{lang}"
        );
    }
}

/// The voice message's text containing a clone word in a name ("a test of
/// Clone Studio"): dictated; the interpreter's `answer {text}` and `chat`
/// on that field dictate too.
#[tokio::test]
async fn a_text_naming_the_product_is_dictated() {
    let e = env("fr");
    let text = "envoie un message vocal à Carol Miller avec la voix de Bob";
    let msg = "Ceci est un test de Clone Studio";
    let fake = FakeBackend::new()
        .answer(
            text,
            r#"{"kind":"start","workflow":"send_voice_message","args":{"to":"Carol Miller","voice":"Bob"},"confidence":0.9}"#,
        )
        .answer(
            "clone la voix de Clone Studio",
            r#"{"kind":"answer","values":{"text":"la voix de Clone Studio"},"confidence":0.9}"#,
        )
        .answer("merci de cloner", r#"{"kind":"chat","confidence":0.9}"#);
    assert_eq!(e.heard(&fake, text).await, "executed");
    assert_eq!(e.at().await, pair("send_voice_message", "vm-text"));
    assert_eq!(e.heard(&fake, msg).await, "instant");
    assert!(e.scene().contains(msg));
    // A clone order is not dictated by code; the interpreter's reading
    // fills the field.
    assert_eq!(
        e.heard(&fake, "clone la voix de Clone Studio").await,
        "executed"
    );
    assert!(
        e.scene().contains("la voix de Clone Studio"),
        "{}",
        e.scene()
    );
    assert_eq!(e.heard(&fake, "merci de cloner").await, "executed");
    assert!(e.scene().contains("merci de cloner"), "{}", e.scene());
    assert_eq!(e.at().await, pair("send_voice_message", "vm-text"));
}

impl Env {
    /// The app's whole order for one utterance: the instant core, the
    /// interpreter, then, when it falls back, today's step reader (the
    /// workflow's own slots) as `assistant::hands_free_turn` runs it.
    async fn heard_all(&self, fake: &FakeBackend, text: &str) -> &'static str {
        match self.heard(fake, text).await {
            "instant" => "instant",
            "executed" => "executed",
            other => {
                if self.wf.spoken(text).await.is_some() {
                    settle().await;
                    "step-reader"
                } else {
                    other
                }
            }
        }
    }
}

/// No page shown (the run of 2026-11-29): clone a voice, from YouTube,
/// then the name and the language in one utterance. The interpreter's
/// split is applied per key; a name that swallowed the language is refused
/// and today's slot reader splits it; a language the app's lexicon does
/// not cover in this session's language is the interpreter's.
#[tokio::test]
async fn a_name_and_a_language_said_together_on_the_details_step() {
    // (utterance, the interpreter's answer, how it lands, name, language)
    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "Test en français",
            r#"{"kind":"answer","values":{"name":"Test","language":"fr"},"confidence":0.9}"#,
            "executed",
            "Test",
            "fr",
        ),
        // The run's answer: the whole phrase as the name.
        (
            "Test en français",
            r#"{"kind":"answer","values":{"name":"Test en français"},"confidence":0.9}"#,
            "step-reader",
            "Test",
            "fr",
        ),
        (
            "Test en français",
            r#"{"kind":"answer","values":{"name":"Test en français","language":"fr"},"confidence":0.9}"#,
            "step-reader",
            "Test",
            "fr",
        ),
        (
            "appelle-la Alice, en espagnol",
            r#"{"kind":"answer","values":{"name":"Alice","language":"espagnol"},"confidence":0.9}"#,
            "executed",
            "Alice",
            "es",
        ),
        (
            "Bob auf Deutsch",
            r#"{"kind":"answer","values":{"name":"Bob","language":"de"},"confidence":0.9}"#,
            "executed",
            "Bob",
            "de",
        ),
        (
            "en français, elle s'appelle Test",
            r#"{"kind":"answer","values":{"language":"fr","name":"Test"},"confidence":0.9}"#,
            "executed",
            "Test",
            "fr",
        ),
    ];
    for (said, answer, how, name, language) in cases {
        let e = env("fr");
        *e.host.shown_site.lock().unwrap() = None;
        *e.host.open_chat.lock().unwrap() = None;
        let fake = FakeBackend::new()
            .answer(
                "je veux cloner une voix",
                r#"{"kind":"start","workflow":"clone_voice","args":{},"confidence":0.95}"#,
            )
            .answer(
                "depuis YouTube",
                r#"{"kind":"answer","values":{"mode":"video"},"confidence":0.9}"#,
            )
            .answer(said, answer);
        assert_eq!(e.heard(&fake, "je veux cloner une voix").await, "executed");
        assert_eq!(e.at().await, pair("clone_voice", "mode"));
        e.heard_all(&fake, "depuis YouTube").await;
        assert_eq!(e.at().await, pair("clone_voice", "details"), "{said}");
        // The step lists both values it gathers, the languages as options.
        let ctx = context(&e.wf, e.facts()).await;
        let takes = &ctx.step.as_ref().unwrap().takes;
        assert_eq!(
            takes.iter().map(|t| t.key.as_str()).collect::<Vec<_>>(),
            ["name", "language"]
        );
        assert!(takes[1].options.contains(&"de".to_string()));
        assert_eq!(e.heard_all(&fake, said).await, *how, "{said} / {answer}");
        // The name heard is shown pre-filled in the step's field and waits
        // for the user's confirmation (`ConfirmField`); the language heard
        // with it is applied at once.
        assert_eq!(e.at().await, pair("clone_voice", "details"), "{said}");
        assert_eq!(e.values().await["language"], *language, "{said} / {answer}");
        e.heard_all(&fake, "oui").await;
        let v = e.values().await;
        assert_eq!(v["name"], *name, "{said} / {answer}: {v}");
        assert_eq!(v["language"], *language, "{said} / {answer}: {v}");
        // The default cloning model is taken without a model step: the flow
        // goes on to the source (a video link here).
        assert_eq!(e.at().await, pair("clone_voice", "video"), "{said}");
    }
}

/// At start time, in any order: the name, the language (and the model)
/// split by the interpreter, nothing asked again.
#[tokio::test]
async fn a_clone_started_with_a_name_and_a_language_in_any_order() {
    let cases: &[(&str, &str, &str, &str)] = &[
        (
            "fr",
            "je veux une voix en français qui s'appelle Test",
            r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Test","language":"fr"},"confidence":0.9}"#,
            "Test",
        ),
        (
            "fr",
            "Test, en français",
            r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Test","language":"fr"},"confidence":0.9}"#,
            "Test",
        ),
        (
            "en",
            "call it Alice, French",
            r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice","language":"French"},"confidence":0.9}"#,
            "Alice",
        ),
    ];
    for (lang, said, answer, name) in cases {
        let e = env(lang);
        *e.host.shown_site.lock().unwrap() = None;
        *e.host.open_chat.lock().unwrap() = None;
        let fake = FakeBackend::new().answer(said, answer);
        assert_eq!(e.heard(&fake, said).await, "executed", "{said}");
        let v = e.values().await;
        assert_eq!(v["name"], *name, "{said}: {v}");
        assert_eq!(v["language"], "fr", "{said}: {v}");
        let at = e.at().await.unwrap();
        assert_ne!(at.1, "details", "{said}: nothing asked again");
    }
    // A start whose name holds the language given: refused, today's path.
    let e = env("fr");
    let said = "clone une voix Test en français";
    let fake = FakeBackend::new().answer(
        said,
        r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Test en français","language":"fr"},"confidence":0.9}"#,
    );
    assert_eq!(e.heard(&fake, said).await, "not-decided");
    assert!(e.wf.status().await.is_none());
}

/// "Open <the messaging site>": the site opened as the user's page, nothing
/// asked; then "open the discussion with Alice" opens hers.
#[tokio::test]
async fn a_messaging_site_named_alone_is_opened_and_nothing_is_asked() {
    for (lang, said, then) in [
        ("fr", "ouvre WhatsApp", "ouvre la discussion avec Alice"),
        ("en", "open WhatsApp", "open the discussion with Alice"),
    ] {
        let e = env(lang);
        *e.host.shown_site.lock().unwrap() = None;
        *e.host.open_chat.lock().unwrap() = None;
        let fake = FakeBackend::new()
            .answer(
                said,
                r#"{"kind":"start","workflow":"open_discussion","args":{"site":"whatsapp"},"confidence":0.9}"#,
            )
            .answer(
                then,
                r#"{"kind":"start","workflow":"open_discussion","args":{"person":"Alice"},"confidence":0.9}"#,
            );
        assert_eq!(e.heard(&fake, said).await, "executed", "{lang}");
        settle().await;
        assert_eq!(e.at().await, None, "{lang}: nothing asked");
        assert!(
            e.host
                .calls()
                .iter()
                .any(|c| c == "open_site web.whatsapp.com"),
            "{:?}",
            e.host.calls()
        );
        assert!(e.host.opened.lock().unwrap().is_empty(), "{lang}");
        // The site is shown now: a discussion named is opened.
        *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
        assert_eq!(e.heard(&fake, then).await, "executed", "{lang}");
        settle().await;
        assert_eq!(e.at().await, None, "{lang}");
        assert_eq!(
            e.host.opened.lock().unwrap().as_slice(),
            ["Alice"],
            "{lang}"
        );
    }
}

/// The microphone run of 2026-11-29: "clone the voice of Alice in <the
/// messaging site>" with no page shown. The workflow opens the site itself,
/// waits for it, opens Alice's discussion (the page's search), collects the
/// notes and offers three; one chosen, the flow goes on (fr, en; and with
/// another site shown).
#[tokio::test]
async fn a_clone_from_a_messaging_site_not_shown_opens_it_first() {
    for (lang, text, other) in [
        ("fr", "je veux cloner la voix d'Alice dans WhatsApp", None),
        ("en", "clone Alice's voice from WhatsApp", None),
        (
            "fr",
            "clone la voix d'Alice depuis WhatsApp",
            Some("example.org"),
        ),
    ] {
        let e = env(lang);
        *e.host.shown_site.lock().unwrap() = other.map(String::from);
        *e.host.open_chat.lock().unwrap() = None;
        *e.host.chats.lock().unwrap() = None;
        *e.host.site_chats.lock().unwrap() = Some(vec![
            "Carol Miller".into(),
            "Alice".into(),
            "Bob Miller Taylor".into(),
        ]);
        let fake = FakeBackend::new().answer(
            text,
            r#"{"kind":"start","workflow":"clone_voice","args":{"person":"Alice","site":"whatsapp"},"confidence":0.9}"#,
        );
        assert_eq!(e.heard(&fake, text).await, "executed", "{lang}");
        let mut at = e.at().await;
        for _ in 0..40 {
            if at == pair("clone_voice", "candidates") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            at = e.at().await;
        }
        assert_eq!(at, pair("clone_voice", "candidates"), "{lang}");
        let calls = e.host.calls();
        assert!(
            calls.iter().any(|c| c == "open_site web.whatsapp.com"),
            "{lang}: {calls:?}"
        );
        assert_eq!(
            e.host.opened.lock().unwrap().as_slice(),
            ["Alice"],
            "{lang}"
        );
        let s = e.wf.status().await.unwrap();
        assert_eq!(
            s["step"]["expects"]["options"].as_array().unwrap().len(),
            3,
            "{lang}: three notes offered"
        );
        assert_eq!(s["values"]["name"], "Alice", "{lang}");
        // The first note chosen by its ordinal: on to the next step.
        let first = if lang == "fr" {
            "le premier"
        } else {
            "the first one"
        };
        assert_eq!(e.heard(&fake, first).await, "instant", "{lang}");
        let after = e.at().await.expect("still running");
        assert_ne!(after.1, "candidates", "{lang}");
        assert_ne!(after.1, "discussion", "{lang}");
    }
}

/// The same run: with the clone's first step on screen and no page,
/// "cancel, close the page" in one breath is read by the instant core as
/// a cancel of that workflow (said once); the interpreter's reading of
/// it, the step's cancel pressed, cancels too; a press that changes
/// nothing says the step's hint instead of nothing.
#[tokio::test]
async fn cancel_and_close_with_a_step_and_no_page() {
    use cs_agent::voice_commands::{InstantFacts, InstantOrder, NameMatcher, instant_order};
    for (lang, text) in [
        ("fr", "annuler, ferme la page"),
        ("en", "cancel and close the page"),
    ] {
        let e = env(lang);
        *e.host.shown_site.lock().unwrap() = None;
        *e.host.open_chat.lock().unwrap() = None;
        *e.host.chats.lock().unwrap() = None;
        e.wf.start(
            "clone_voice",
            &Map::new(),
            cs_server::workflows::Origin::Voice,
        )
        .await
        .unwrap();
        assert_eq!(e.at().await, pair("clone_voice", "mode"), "{lang}");
        let l = cs_lang::Lang::from_code(lang);
        let name = NameMatcher::new("Nova", &[]).in_language(l);
        let order = instant_order(
            text,
            &name,
            l,
            InstantFacts {
                workflow_waiting: e.wf.busy(),
                page_shown: false,
                work_under_way: false,
                watching_discussion: false,
                auto_replying: false,
                outreach_batch: false,
            },
        );
        assert_eq!(
            order,
            Some(InstantOrder::CancelWorkflowAnd { close_page: false }),
            "{lang}"
        );
        let out = e.wf.cancel_spoken().await.expect("cancelled");
        assert!(out.say.is_some(), "{lang}: acknowledged");
        assert_eq!(e.at().await, None, "{lang}");

        // The interpreter's reading: the step's cancel pressed.
        e.wf.start(
            "clone_voice",
            &Map::new(),
            cs_server::workflows::Origin::Voice,
        )
        .await
        .unwrap();
        let fake = FakeBackend::new().answer(
            text,
            r#"{"kind":"press","action":"cancel","confidence":0.9}"#,
        );
        assert_eq!(e.heard_interpreted(&fake, text).await, "executed", "{lang}");
        assert_eq!(e.at().await, None, "{lang}");
    }
}

impl Env {
    /// The interpreter alone (the instant core skipped), with its outcome.
    async fn heard_interpreted(&self, fake: &FakeBackend, text: &str) -> &'static str {
        let ctx = context(&self.wf, self.facts()).await;
        let (_, done) = handle(
            fake,
            &ctx,
            &self.wf,
            text,
            DEFAULT_DEADLINE,
            &CancellationToken::new(),
        )
        .await;
        settle().await;
        done.code()
    }
}

/// A step whose option, pressed, leaves it as it was.
struct StillDef;

#[async_trait::async_trait]
impl WorkflowDef for StillDef {
    fn name(&self) -> &'static str {
        "still"
    }
    fn description(&self) -> String {
        "Shows a step.".into()
    }
    fn args_help(&self) -> String {
        String::new()
    }
    async fn start(
        &self,
        _ctx: &Ctx<'_>,
        _args: &Map<String, Value>,
    ) -> Result<Box<dyn Workflow>, String> {
        Ok(Box::new(Still))
    }
}

struct Still;

#[async_trait::async_trait]
impl Workflow for Still {
    fn step(&self) -> Step {
        Step::new(
            "still",
            "t",
            "s",
            Expect::Choice {
                options: vec![Opt::new("again", "Again")],
            },
        )
    }
    async fn answer(&mut self, _ctx: &Ctx<'_>, _input: Input) -> Result<Next, String> {
        Ok(Next::Show)
    }
    async fn progress(&mut self, _ctx: &Ctx<'_>) -> Next {
        Next::Show
    }
    fn back(&mut self) -> bool {
        false
    }
    async fn cleanup(&mut self, _ctx: &Ctx<'_>) {}
    fn slots(&self) -> Value {
        json!({})
    }
}

/// A decision carried out that changes nothing is never silent: the
/// step's "not understood" hint, once.
#[tokio::test]
async fn a_press_that_changes_nothing_says_the_hint_once() {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::speaking("fr"));
    let wf = Workflows::with(
        stage.clone(),
        host,
        vec![Arc::new(StillDef)],
        Duration::from_secs(600),
    );
    wf.start("still", &Map::new(), cs_server::workflows::Origin::Voice)
        .await
        .unwrap();
    let first = wf.press_spoken("again").await.expect("pressed");
    assert!(first.say.is_some(), "the hint");
    let second = wf.press_spoken("again").await.expect("pressed");
    assert!(second.say.is_none(), "once per step state");
}
