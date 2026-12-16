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

//! The owner's part of the first run and the voice print, end to end with
//! the fake workflow host and the engine's speaker test double (a real
//! `SpeakerService` over a temporary data root): the name by voice, the
//! ready-made voice choice, the six phrases with their quality checks and
//! redo, skip, the self-test, the deletion on a trusted confirm; and the
//! JSON fixtures of the steps for the stage page's checks
//! (`tests/stage_fixtures/server/owner_voice/`).

use async_trait::async_trait;
use cs_engine::speaker::test_double::{self, alice, bob};
use cs_engine::speaker::{ProfileState, SpeakerService, Strictness};
use cs_engine::zonos::audio::Mono;
use cs_server::owner::{
    Enrolled, InitStep, OwnerFacts, OwnerHost, ReadyVoice, ReadyVoices, SelfTest,
};
use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::owner_voice::{self, spoken_name};
use cs_server::workflows::{Origin, Workflows};
use cs_server::{ApiError, ApiResult};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Owner {
    speaker: std::sync::Arc<SpeakerService>,
    name: Mutex<Option<String>>,
    /// The assistant's name (`None`: unnamed, the first run asks it).
    assistant_name: Mutex<Option<String>>,
    steps: Mutex<Vec<(InitStep, bool)>>,
    enrolling: AtomicBool,
    previews: Mutex<Vec<String>>,
    chosen: Mutex<Vec<String>>,
    /// Times the assistant's own voice print was asked for.
    memorised: std::sync::atomic::AtomicUsize,
    /// The speaker model to offer (none: installed).
    download: Mutex<Option<cs_server::owner::ModelDownload>>,
    /// Install calls, with the last fraction reported.
    installs: Mutex<Vec<f32>>,
}

impl Owner {
    fn new(dir: &std::path::Path) -> Self {
        Self {
            speaker: std::sync::Arc::new(SpeakerService::with_registry(
                dir,
                cs_engine::models::ModelStore::new(dir.join("models")),
                vec![&test_double::SPEC],
            )),
            name: Mutex::new(None),
            assistant_name: Mutex::new(Some("Nova".into())),
            steps: Mutex::new(Vec::new()),
            enrolling: AtomicBool::new(false),
            previews: Mutex::new(Vec::new()),
            chosen: Mutex::new(Vec::new()),
            memorised: Default::default(),
            download: Mutex::new(None),
            installs: Mutex::new(Vec::new()),
        }
    }
}

fn mono(s: Vec<f32>) -> Mono {
    Mono {
        samples: s,
        rate: 16_000,
    }
}

#[async_trait]
impl OwnerHost for Owner {
    async fn facts(&self) -> OwnerFacts {
        let present = self.speaker.current().await.profile().is_some();
        OwnerFacts {
            name: self.name.lock().unwrap().clone(),
            voice_profile: if present { "present" } else { "absent" }.into(),
            gate: "off".into(),
            gate_off_why: None,
        }
    }
    async fn memorise_assistant_voice(&self) -> ApiResult<bool> {
        self.memorised.fetch_add(1, Ordering::SeqCst);
        Ok(true)
    }
    async fn set_name(&self, name: &str) -> ApiResult<()> {
        *self.name.lock().unwrap() = Some(name.into());
        Ok(())
    }
    async fn assistant_unnamed(&self) -> bool {
        self.assistant_name.lock().unwrap().is_none()
    }
    /// As the setting's rule: letters only.
    async fn set_assistant_name(&self, name: &str) -> ApiResult<()> {
        if name.chars().any(|c| c.is_ascii_digit()) {
            return Err(ApiError::invalid("a name is letters"));
        }
        *self.assistant_name.lock().unwrap() = Some(name.into());
        Ok(())
    }
    async fn model_download(&self) -> Option<cs_server::owner::ModelDownload> {
        self.download.lock().unwrap().clone()
    }
    /// As the app's: in the shared slot, progress reported, then the model
    /// is there.
    async fn install_model(&self, progress: cs_server::owner::InstallProgress) -> ApiResult<()> {
        progress(0.5);
        progress(1.0);
        self.installs.lock().unwrap().push(1.0);
        *self.download.lock().unwrap() = None;
        Ok(())
    }
    async fn enrol(&self, name: &str, phrases: Vec<Mono>) -> ApiResult<Enrolled> {
        let p = self
            .speaker
            .enrol(name, phrases)
            .await
            .map_err(|e| ApiError::failed(e.to_string()))?;
        Ok(Enrolled {
            ready: !p.mean.is_empty(),
            weak_phrases: p.weak_phrases.len(),
        })
    }
    async fn self_test(&self, audio: Mono) -> ApiResult<Option<SelfTest>> {
        let ProfileState::Ready(p) = self.speaker.current().await else {
            return Ok(None);
        };
        let th = test_double::SPEC
            .policy
            .threshold(f32::INFINITY, Strictness::Balanced);
        let score = self
            .speaker
            .score(&p, audio)
            .await
            .map_err(|e| ApiError::failed(e.to_string()))?;
        Ok(Some(SelfTest {
            recognised: score >= th,
            bar: (score / (2.0 * th)).clamp(0.0, 1.0),
        }))
    }
    async fn delete_print(&self) -> ApiResult<()> {
        self.speaker
            .delete()
            .await
            .map_err(|e| ApiError::failed(e.to_string()))
    }
    async fn init_step(&self, step: InitStep, skipped: bool) {
        self.steps.lock().unwrap().push((step, skipped));
    }
    fn set_enrolling(&self, on: bool) {
        self.enrolling.store(on, Ordering::SeqCst);
    }
    async fn ready_voices(&self, _lang: cs_lang::Lang) -> ReadyVoices {
        ReadyVoices {
            voices: [
                ("af_heart", "Heart", "en", "female"),
                ("ff_siwis", "Siwis", "fr", "female"),
                ("bm_george", "George", "en", "male"),
                ("ef_dora", "Dora", "es", "female"),
            ]
            .iter()
            .map(|(id, name, lang, gender)| ReadyVoice {
                key: format!("kokoro:{id}"),
                label: (*name).into(),
                language: (*lang).into(),
                gender: Some((*gender).into()),
                credit: None,
                limits: None,
                current: false,
            })
            .collect(),
            note: Some("Une seule voix française ici.".into()),
        }
    }
    async fn preview_ready_voice(&self, key: &str) -> ApiResult<()> {
        self.previews
            .lock()
            .unwrap()
            .push(key.trim_start_matches("kokoro:").into());
        Ok(())
    }
    async fn adopt_ready_voice(&self, key: &str) -> ApiResult<String> {
        self.chosen
            .lock()
            .unwrap()
            .push(key.trim_start_matches("kokoro:").into());
        Ok(key.into())
    }
}

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    owner: Arc<Owner>,
    wf: Arc<Workflows>,
    _dir: tempfile::TempDir,
}

fn env() -> Env {
    env_in("fr")
}

/// The fake host's default language is `language`.
fn env_in(language: &str) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::speaking(language));
    let owner = Arc::new(Owner::new(dir.path()));
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![
            Arc::new(owner_voice::Def {
                host: owner.clone(),
            }),
            Arc::new(owner_voice::ForgetDef {
                host: owner.clone(),
            }),
        ],
        Duration::from_secs(600),
    );
    Env {
        stage,
        host,
        owner,
        wf,
        _dir: dir,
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

    async fn step(&self) -> Option<String> {
        // Every step shown so far accepts its own live updates.
        let refused = self.stage.host_rejections();
        assert!(refused.is_empty(), "{refused:?}");
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["id"].as_str().map(String::from))
    }

    async fn notice(&self) -> Option<String> {
        self.wf
            .status()
            .await
            .and_then(|s| s["step"]["notice"].as_str().map(String::from))
    }

    /// One take through the stage's recorder, with `audio` as what was said.
    async fn take(&self, audio: Vec<f32>) {
        self.host.take_audio.lock().unwrap().push_back(audio);
        self.click("answer", EventName::Record, json!("start"))
            .await;
        self.click("answer", EventName::Record, json!("stop")).await;
        settle().await;
    }

    async fn say(&self, text: &str) {
        assert!(
            self.wf.spoken(text).await.is_some(),
            "{text:?} not understood"
        );
        settle().await;
    }

    fn shot(&self, name: &str) -> (String, Value) {
        (
            format!("server/owner_voice/{name}.json"),
            serde_json::from_str::<Value>(&self.stage.resync()[0]).unwrap(),
        )
    }
}

/// The name step's field value, and whether the confirmation (Oui / Non,
/// le corriger / Annuler) is offered.
fn name_shown(e: &Env) -> (String, bool) {
    let scene = e.stage.scene().unwrap();
    let answer = scene.find("answer").unwrap();
    let value = answer.props["fields"][0]["value"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let offered = answer.props["submitLabel"] == "Oui"
        && scene.find("act-correct").is_some()
        && scene.find("act-skip").unwrap().props["label"] == "Annuler";
    (value, offered)
}

fn init() -> Map<String, Value> {
    json!({"init": true}).as_object().unwrap().clone()
}

#[test]
fn names_are_read_in_code() {
    assert_eq!(
        spoken_name(cs_lang::Lang::French, "Je m'appelle john.").as_deref(),
        Some("John")
    );
    assert_eq!(
        spoken_name(cs_lang::Lang::French, "Moi c'est Marie-Claire").as_deref(),
        Some("Marie-Claire")
    );
    assert_eq!(
        spoken_name(cs_lang::Lang::French, "My name is Jo").as_deref(),
        Some("Jo")
    );
    assert_eq!(
        spoken_name(cs_lang::Lang::French, "John").as_deref(),
        Some("John")
    );
    assert_eq!(
        spoken_name(cs_lang::Lang::French, "Je ne sais pas trop quoi dire là"),
        None
    );
    assert_eq!(spoken_name(cs_lang::Lang::French, ""), None);
}

#[tokio::test]
async fn first_run_by_voice_and_clicks_with_redo_quality_and_self_test() {
    let e = env();
    let mut fixtures = Vec::new();
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    assert!(
        e.owner.enrolling.load(Ordering::SeqCst),
        "the gate steps aside"
    );
    assert_eq!(e.step().await.as_deref(), Some("owner-name"));
    // Before a name: the field, Continuer, and Plus tard only.
    let scene = e.stage.scene().unwrap();
    assert!(scene.find("act-correct").is_none());
    assert_eq!(scene.find("act-skip").unwrap().props["label"], "Plus tard");
    assert!(scene.find("cancel").is_none(), "its own way out");
    fixtures.push(e.shot("1_name"));
    // The name said: the same page, the field filled, the three actions.
    e.say("Je m'appelle john").await;
    assert_eq!(e.step().await.as_deref(), Some("owner-name"));
    assert_eq!(name_shown(&e), ("John".to_string(), true));
    fixtures.push(e.shot("2_name_confirm"));
    // "non": the same page, the field focused; the next name replaces it.
    e.say("non").await;
    assert_eq!(e.step().await.as_deref(), Some("owner-name"));
    let scene = e.stage.scene().unwrap();
    assert_eq!(scene.find("answer").unwrap().props["focus"], 1);
    assert!(scene.find("act-correct").is_some(), "the buttons stay");
    e.say("Marie").await;
    assert_eq!(name_shown(&e), ("Marie".to_string(), true));
    // Typed, then Enter: that name, kept at once.
    e.click("answer", EventName::Submit, json!({"text": "John"}))
        .await;
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), Some("John"));
    // The voice choice: French first (Siwis preselected), the other
    // languages folded with their count.
    assert_eq!(e.step().await.as_deref(), Some("owner-voice-choice"));
    let s = e.wf.status().await.unwrap();
    assert_eq!(
        s["step"]["expects"]["options"][0]["label"],
        "Continuer avec Siwis"
    );
    let scene = e.stage.scene().unwrap();
    // One compact line per voice of the user's language.
    let own = &scene.find("act-voices").unwrap().props;
    assert_eq!(own["density"], "compact");
    assert_eq!(own["items"].as_array().unwrap().len(), 1);
    assert_eq!(own["items"][0]["id"], "0");
    assert!(scene.find("act-more-en").is_none(), "English is folded");
    assert_eq!(
        scene.find("act-group-en").unwrap().props["label"],
        "Anglais · 2 voix"
    );
    fixtures.push(e.shot("3_voice_choice"));
    // "Les voix anglaises" unfolds that group, after the French one.
    e.say("montre les voix anglaises").await;
    assert!(e.stage.scene().unwrap().find("act-more-en").is_some());
    e.say("écoute la deuxième").await;
    e.click(
        "act-voices",
        EventName::Press,
        json!({"item": "0", "action": "listen"}),
    )
    .await;
    assert_eq!(*e.owner.previews.lock().unwrap(), ["af_heart", "ff_siwis"]);
    e.say("celle-là").await;
    assert_eq!(*e.owner.chosen.lock().unwrap(), ["ff_siwis"]);
    // The assistant's own voice print was made once, as a step of its own
    // that needs no answer.
    assert_eq!(e.owner.memorised.load(Ordering::SeqCst), 1);
    assert_eq!(e.step().await.as_deref(), Some("owner-intro"));
    fixtures.push(e.shot("4_intro"));
    e.click("answer", EventName::Select, json!("start")).await;
    assert_eq!(e.step().await.as_deref(), Some("owner-phrase"));
    fixtures.push(e.shot("5_phrase"));
    // A take stopped too soon is refused, the phrase stays, and the reason
    // says what happened.
    e.take(alice(0.8, 1)).await;
    assert_eq!(e.step().await.as_deref(), Some("owner-phrase"));
    let n = e.notice().await.unwrap();
    assert!(n.contains("arrêté avant la fin"), "{n}");
    // A quiet one too, with its own reason.
    e.take(alice(5.0, 1).iter().map(|x| x * 0.003).collect())
        .await;
    let n = e.notice().await.unwrap();
    assert!(n.contains("trop faiblement"), "{n}");
    assert!(n.contains("passer cette phrase"), "{n}");
    for i in 0..3 {
        e.take(alice(5.0, i + 1)).await;
    }
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["phrases_recorded"], 3);
    // "Refais": the previous phrase again.
    e.say("refais").await;
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["phrases_recorded"], 2);
    for i in 2..6 {
        e.take(alice(5.0, i + 10)).await;
    }
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("owner-result"));
    fixtures.push(e.shot("6_result"));
    assert!(matches!(
        e.owner.speaker.current().await,
        ProfileState::Ready(_)
    ));
    // Self-test: the owner recognised, then someone else not.
    e.say("essai").await;
    assert_eq!(e.step().await.as_deref(), Some("owner-test"));
    e.take(alice(3.0, 99)).await;
    let scene = e.stage.scene().unwrap();
    let label = scene.find("test-result").unwrap().props["label"].clone();
    assert!(label.as_str().unwrap().starts_with("Reconnu"), "{label}");
    fixtures.push(e.shot("7_test_result"));
    e.click("answer", EventName::Select, json!("test")).await;
    e.take(bob(3.0, 99)).await;
    let scene = e.stage.scene().unwrap();
    assert!(
        scene.find("test-result").unwrap().props["label"]
            .as_str()
            .unwrap()
            .starts_with("Pas reconnu")
    );
    e.click("answer", EventName::Select, json!("done")).await;
    assert!(e.wf.status().await.is_none());
    assert!(!e.owner.enrolling.load(Ordering::SeqCst));
    assert_eq!(
        *e.owner.steps.lock().unwrap(),
        [
            (InitStep::Name, false),
            (InitStep::Voice, false),
            (InitStep::Enrolment, false)
        ]
    );
    check_fixtures(fixtures);
}

/// "Non, c'est Marie" in one utterance replaces the name on the same page;
/// "oui" keeps it. The prompt is said once per state: the confirmation for
/// each new name, never again for the same one.
#[tokio::test]
async fn a_correction_in_one_utterance_and_the_prompt_said_once_per_state() {
    let e = env();
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    let said = |o: Option<cs_server::workflows::Outcome>| o.unwrap().say;
    assert_eq!(
        said(e.wf.spoken("John").await).as_deref(),
        Some("John, c’est bien ça ?")
    );
    assert_eq!(said(e.wf.spoken("John").await), None, "same state");
    assert_eq!(
        said(e.wf.spoken("non, c'est Marie").await).as_deref(),
        Some("Marie, c’est bien ça ?")
    );
    assert_eq!(e.step().await.as_deref(), Some("owner-name"));
    assert_eq!(name_shown(&e), ("Marie".to_string(), true));
    let s = said(e.wf.spoken("non").await).unwrap();
    assert!(s.contains("Dites ou tapez"), "{s}");
    assert_eq!(said(e.wf.spoken("non").await), None, "same state");
    // The page's answers are closed ones (the owner gate's lenient rule).
    for w in [
        "oui",
        "non",
        "c'est ça",
        "annule",
        "plus tard",
        "non c'est Paul",
    ] {
        assert!(e.wf.expects_spoken(w).await, "{w}");
    }
    assert!(!e.wf.expects_spoken("Paul").await, "a name is a value");
    e.say("oui").await;
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), Some("Marie"));
    assert_eq!(e.step().await.as_deref(), Some("owner-voice-choice"));
}

/// An assistant without a name (there is no default one): its name is asked
/// right after the owner's, said with its own shape ("appelle-toi …") or
/// typed, confirmed on the page, and saved; a name the setting refuses is
/// asked again; "Plus tard" leaves it unnamed and the first run goes on.
#[tokio::test]
async fn an_unnamed_assistant_is_named_after_the_owner() {
    let e = env();
    *e.owner.assistant_name.lock().unwrap() = None;
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    e.say("je m'appelle John").await;
    e.say("oui").await;
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), Some("John"));
    assert_eq!(e.step().await.as_deref(), Some("assistant-name"));
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["prompt"], "Comment voulez-vous m’appeler ?");
    e.say("appelle-toi nova").await;
    assert_eq!(name_shown(&e), ("Nova".to_string(), true));
    e.say("oui").await;
    assert_eq!(
        e.owner.assistant_name.lock().unwrap().as_deref(),
        Some("Nova")
    );
    assert_eq!(e.step().await.as_deref(), Some("owner-voice-choice"));

    // Refused by the setting's rule: the step stays and says why.
    let e = env();
    *e.owner.assistant_name.lock().unwrap() = None;
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    e.click("act-skip", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("assistant-name"));
    e.click("answer", EventName::Submit, json!({"text": "N0va"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("assistant-name"));
    assert!(e.owner.assistant_name.lock().unwrap().is_none());
    // Later: unnamed, and the first run goes on.
    e.click("act-skip", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("owner-voice-choice"));
    assert!(e.owner.assistant_name.lock().unwrap().is_none());
}

/// A named assistant is not asked again.
#[tokio::test]
async fn a_named_assistant_is_not_asked_its_name() {
    let e = env();
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    e.say("je m'appelle John").await;
    e.say("oui").await;
    assert_eq!(e.step().await.as_deref(), Some("owner-voice-choice"));
}

/// Annuler (said or clicked) leaves the name empty and the first run goes
/// on; before a name, "Plus tard" does the same.
#[tokio::test]
async fn cancel_on_the_name_skips_it_and_the_flow_goes_on() {
    for how in ["said", "clicked", "later"] {
        let e = env();
        e.wf.start("owner_voice", &init(), Origin::Click)
            .await
            .unwrap();
        if how != "later" {
            e.say("je m'appelle Paul").await;
        }
        match how {
            "said" => e.say("annule").await,
            _ => e.click("act-skip", EventName::Press, json!(null)).await,
        }
        assert_eq!(
            e.step().await.as_deref(),
            Some("owner-voice-choice"),
            "{how}"
        );
        assert_eq!(*e.owner.name.lock().unwrap(), None, "{how}");
        assert_eq!(
            *e.owner.steps.lock().unwrap(),
            [(InitStep::Name, true)],
            "{how}"
        );
    }
}

/// A replay of the first run with a name known: shown in the field with the
/// three actions; a name the model relays is shown to confirm, not kept.
#[tokio::test]
async fn a_known_name_is_prefilled_and_a_relayed_one_is_confirmed() {
    let e = env();
    *e.owner.name.lock().unwrap() = Some("John".into());
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("owner-name"));
    assert_eq!(name_shown(&e), ("John".to_string(), true));
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["prompt"], "John, c’est bien ça ?");
    let out =
        e.wf.answer_from_model(None, None, Some(&json!("Paul")), None, None)
            .await
            .unwrap();
    assert_eq!(out.view["step"]["id"], "owner-name");
    assert_eq!(name_shown(&e), ("Paul".to_string(), true));
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), Some("John"));
    e.wf.answer_from_model(None, None, Some(&json!("oui")), None, None)
        .await
        .unwrap();
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), Some("Paul"));
}

#[test]
fn name_replies_are_read_in_code() {
    use owner_voice::{NameReply as R, name_reply};
    assert_eq!(
        name_reply(cs_lang::Lang::French, "Oui.", true),
        Some(R::Yes)
    );
    assert_eq!(
        name_reply(cs_lang::Lang::French, "c'est bien ça", true),
        Some(R::Yes)
    );
    assert_eq!(name_reply(cs_lang::Lang::French, "oui", false), None);
    assert_eq!(
        name_reply(cs_lang::Lang::French, "Non", true),
        Some(R::No(None))
    );
    assert_eq!(
        name_reply(cs_lang::Lang::French, "Non, c'est Marie", true),
        Some(R::No(Some("Marie".into())))
    );
    assert_eq!(
        name_reply(
            cs_lang::Lang::French,
            "non non je m'appelle Marie-Claire",
            true
        ),
        Some(R::No(Some("Marie-Claire".into())))
    );
    assert_eq!(
        name_reply(cs_lang::Lang::French, "Annule", true),
        Some(R::Skip)
    );
    assert_eq!(
        name_reply(cs_lang::Lang::French, "plus tard", false),
        Some(R::Skip)
    );
    assert_eq!(
        name_reply(cs_lang::Lang::French, "Noé", true),
        Some(R::Name("Noé".into()))
    );
    assert_eq!(
        name_reply(cs_lang::Lang::French, "oui, John", true),
        Some(R::Name("John".into()))
    );
}

/// A language without a ready-made voice lists the English ones first;
/// voices are chosen by gender, "l'autre" and the buttons; a group folds
/// again.
#[tokio::test]
async fn the_voice_list_falls_back_to_english_and_takes_spoken_choices() {
    let e = env_in("de");
    e.wf.start(
        "owner_voice",
        json!({"init": true, "name": "John"}).as_object().unwrap(),
        Origin::Click,
    )
    .await
    .unwrap();
    e.say("oui").await;
    assert_eq!(e.step().await.as_deref(), Some("owner-voice-choice"));
    let scene = e.stage.scene().unwrap();
    let note = scene.find("no-voice-for-language").unwrap().props["text"].clone();
    assert!(note.as_str().unwrap().contains("allemand"), "{note}");
    // English first: Heart preselected; Spanish and French folded.
    let s = e.wf.status().await.unwrap();
    assert_eq!(
        s["step"]["expects"]["options"][0]["label"],
        "Continuer avec Heart"
    );
    assert!(scene.find("act-group-es").is_some() && scene.find("act-group-fr").is_some());
    // "Écoute l'autre" after Heart: George.
    e.click(
        "act-voices",
        EventName::Press,
        json!({"item": "0", "action": "listen"}),
    )
    .await;
    e.say("écoute l'autre").await;
    assert_eq!(*e.owner.previews.lock().unwrap(), ["af_heart", "bm_george"]);
    // A group opens and folds again.
    e.click("act-group-es", EventName::Press, json!(null)).await;
    assert!(e.stage.scene().unwrap().find("act-more-es").is_some());
    e.click("act-group-es", EventName::Press, json!(null)).await;
    assert!(e.stage.scene().unwrap().find("act-more-es").is_none());
    // "La voix d'homme": George, chosen at once.
    e.say("la voix d'homme").await;
    assert_eq!(*e.owner.chosen.lock().unwrap(), ["bm_george"]);
    assert_eq!(e.owner.memorised.load(Ordering::SeqCst), 1);
    assert_eq!(e.step().await.as_deref(), Some("owner-intro"));
}

/// The voice chosen in the setup wizard (`voice: false`, as `continue_init`
/// passes it once the flag is set): no voice question on the stage, but the
/// assistant's own print is still made before the intro.
#[tokio::test]
async fn a_voice_chosen_in_the_wizard_is_not_asked_again() {
    let e = env();
    e.wf.start(
        "owner_voice",
        json!({"init": true, "voice": false, "name": "John"})
            .as_object()
            .unwrap(),
        Origin::Click,
    )
    .await
    .unwrap();
    e.say("oui").await;
    assert_eq!(e.step().await.as_deref(), Some("owner-intro"));
    assert!(e.owner.chosen.lock().unwrap().is_empty());
    assert_eq!(e.owner.memorised.load(Ordering::SeqCst), 1);
}

/// "Choisir cette voix" picks that voice; "Continuer avec" the preselected.
#[tokio::test]
async fn the_choose_button_and_the_preselected_voice() {
    for (click, want) in [("act-more-en", "bm_george"), ("answer", "ff_siwis")] {
        let e = env();
        e.wf.start(
            "owner_voice",
            json!({"init": true, "name": "John"}).as_object().unwrap(),
            Origin::Click,
        )
        .await
        .unwrap();
        e.say("oui").await;
        if click == "answer" {
            e.click("answer", EventName::Select, json!("v0")).await;
        } else {
            e.click("act-group-en", EventName::Press, json!(null)).await;
            e.click(
                click,
                EventName::Press,
                json!({"item": "2", "action": "pick"}),
            )
            .await;
        }
        assert_eq!(*e.owner.chosen.lock().unwrap(), [want]);
    }
}

#[tokio::test]
async fn later_skips_the_enrolment_and_leaves_nothing() {
    let e = env();
    *e.owner.name.lock().unwrap() = Some("John".into());
    // Re-enrolment (not the first run): straight to the intro.
    e.wf.start("owner_voice", &Map::new(), Origin::Click)
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("owner-intro"));
    e.say("plus tard").await;
    assert!(e.wf.status().await.is_none());
    assert_eq!(
        *e.owner.steps.lock().unwrap(),
        [(InitStep::Enrolment, true)]
    );
    assert_eq!(e.owner.speaker.current().await, ProfileState::Absent);
    // Nothing to delete.
    assert!(
        e.wf.start("forget_owner_voice", &Map::new(), Origin::Model)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_print_is_deleted_only_on_the_trusted_confirm() {
    let e = env();
    e.owner
        .speaker
        .enrol("John", (1..=5).map(|i| mono(alice(5.0, i))).collect())
        .await
        .unwrap();
    e.wf.start("forget_owner_voice", &Map::new(), Origin::Model)
        .await
        .unwrap();
    // The model cannot answer it.
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["user_only"], true);
    assert!(
        e.wf.answer_from_model(None, None, Some(&json!("confirm")), None, None)
            .await
            .unwrap()
            .view["invalid"]
            .is_string()
    );
    // Nor a voice.
    assert!(e.wf.spoken("oui supprime").await.is_none());
    assert!(e.owner.speaker.current().await.profile().is_some());
    // The click without the box: refused; with it: deleted.
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert!(e.owner.speaker.current().await.profile().is_some());
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.owner.speaker.current().await, ProfileState::Absent);
}

/// Straight to the first phrase of a re-enrolment.
async fn at_first_phrase() -> Env {
    let e = env();
    *e.owner.name.lock().unwrap() = Some("John".into());
    e.wf.start("owner_voice", &Map::new(), Origin::Click)
        .await
        .unwrap();
    e.click("answer", EventName::Select, json!("start")).await;
    assert_eq!(e.step().await.as_deref(), Some("owner-phrase"));
    e
}

async fn recorded(e: &Env) -> u64 {
    e.wf.status().await.unwrap()["values"]["phrases_recorded"]
        .as_u64()
        .unwrap()
}

#[tokio::test]
async fn two_refusals_then_a_usable_take_is_kept_or_the_phrase_skipped() {
    let e = at_first_phrase().await;
    // The recorder knows how long the phrase takes to read.
    let exp = e.stage.scene().unwrap().find("answer").unwrap().props["expectSecs"]
        .as_f64()
        .unwrap();
    assert!((4.5..6.0).contains(&exp), "{exp}");
    // Short but clear takes: refused twice, the third kept.
    e.take(alice(1.2, 1)).await;
    assert!(e.stage.scene().unwrap().find("act-skip").is_none());
    e.take(alice(1.2, 2)).await;
    assert!(e.notice().await.unwrap().contains("passer cette phrase"));
    assert!(e.stage.scene().unwrap().find("act-skip").is_some());
    e.take(alice(1.2, 3)).await;
    assert_eq!(recorded(&e).await, 1);
    assert_eq!(e.step().await.as_deref(), Some("owner-phrase"));
    // Phrase 2: silence is never kept, even after two refusals...
    for _ in 0..3 {
        e.take(vec![0.0; 48_000]).await;
    }
    assert_eq!(recorded(&e).await, 1);
    assert!(e.notice().await.unwrap().contains("trop faiblement"));
    // ...but the phrase can be skipped, by voice or click.
    e.say("passe").await;
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["title"], "Phrase 3 sur 6");
    assert_eq!(s["values"]["phrases_recorded"], 1);
    // Skipping is offered only after refusals.
    let _ = e.wf.spoken("passe").await;
    settle().await;
    assert_eq!(
        e.wf.status().await.unwrap()["step"]["title"],
        "Phrase 3 sur 6"
    );
}

#[tokio::test]
async fn too_little_speech_in_all_asks_for_one_more_phrase() {
    let e = at_first_phrase().await;
    // Six phrases each long enough on its own, about 17 s together.
    for i in 0..6 {
        e.take(alice(2.8, i + 1)).await;
    }
    assert_eq!(recorded(&e).await, 6);
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["step"]["id"], "owner-phrase");
    assert_eq!(s["step"]["title"], "Une phrase de plus");
    assert_eq!(s["values"]["phrases_asked"], 7);
    e.take(alice(2.8, 7)).await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("owner-result"));
    assert!(matches!(
        e.owner.speaker.current().await,
        ProfileState::Ready(_)
    ));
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
        // Every node of a workflow scene is the host's.
        fn all(n: &Value) -> bool {
            n["trusted"] == true
                && n.get("children")
                    .and_then(Value::as_array)
                    .is_none_or(|c| c.iter().all(all))
        }
        if on_disk.get("root").is_some() {
            assert!(all(&on_disk["root"]), "{name}: untrusted node");
        }
    }
}

/// A missing speaker model is offered with its size and licence, then
/// downloaded (the host's shared install slot) before the print is made;
/// "Plus tard" keeps the phrases instead.
#[tokio::test]
async fn the_speaker_model_is_offered_then_installed_before_the_print() {
    for install in [true, false] {
        let e = at_first_phrase().await;
        *e.owner.download.lock().unwrap() = Some(cs_server::owner::ModelDownload {
            id: "campplus".into(),
            name: "CAM++".into(),
            bytes: 29_596_979,
            licence: "Apache-2.0".into(),
        });
        for i in 0..6 {
            e.take(alice(5.0, i + 1)).await;
        }
        assert_eq!(e.step().await.as_deref(), Some("owner-install-offer"));
        let scene = serde_json::to_string(&e.stage.scene().unwrap()).unwrap();
        assert!(
            scene.contains("30 Mo") && scene.contains("Apache-2.0"),
            "{scene}"
        );
        // Downloading accepts the licence: a spoken yes does nothing.
        let _ = e.wf.spoken("oui").await;
        assert_eq!(e.step().await.as_deref(), Some("owner-install-offer"));
        assert!(e.owner.installs.lock().unwrap().is_empty());
        if install {
            e.click("answer", EventName::Change, json!(true)).await;
            e.click("answer", EventName::Press, json!("confirm")).await;
        } else {
            e.click("answer", EventName::Press, json!("cancel")).await;
        }
        assert_eq!(e.step().await.as_deref(), Some("owner-result"));
        assert_eq!(e.owner.installs.lock().unwrap().len(), usize::from(install));
        assert!(e.owner.speaker.current().await.profile().is_some());
    }
}

/// The speaker model installed by the setup (the first run's third step):
/// the enrolment finds it and goes straight to the print, with no offer
/// and no download.
#[tokio::test]
async fn a_speaker_model_installed_at_setup_is_not_offered_again() {
    let e = at_first_phrase().await;
    assert!(e.owner.download.lock().unwrap().is_none());
    for i in 0..6 {
        e.take(alice(5.0, i + 1)).await;
    }
    assert_eq!(e.step().await.as_deref(), Some("owner-result"));
    assert!(e.owner.installs.lock().unwrap().is_empty());
}

/// A step showing an install follows the shared slot's status as the app's
/// banner does: the phase as its label, a fraction only while bytes are
/// counted (never "100 %" while dependencies install), the last detail
/// line; the window is told which install the stage shows (its banner then
/// steps aside), and nothing once the step is gone.
#[tokio::test]
async fn an_install_step_shows_the_slot_phase_and_detail_once() {
    use cs_server::model_install::{InstallationPhase as P, InstallationStatus};
    use cs_server::workflows::{Expect, Step, render};
    let stage = Stage::new("fr");
    let mut shown = stage.watch_install_shown();
    let mut step = Step::new(
        "iso-installing",
        "Installation de Mel-Band RoFormer",
        "",
        Expect::Progress {
            label: "Préparation…".into(),
        },
    );
    step.install = Some("mel-roformer".into());
    step.cancellable = true;
    stage.begin_workflow(tokio::sync::mpsc::unbounded_channel().0);
    stage.show_host(
        render(&step, cs_lang::Lang::French),
        Some(step.title.clone()),
    );
    stage.set_install_shown(Some("mel-roformer".into()));
    assert_eq!(shown.recv().await.unwrap().as_deref(), Some("mel-roformer"));
    assert_eq!(stage.shown_install().as_deref(), Some("mel-roformer"));
    let status =
        |phase, done: Option<u64>, total: Option<u64>, detail: Option<&str>| InstallationStatus {
            revision: 1,
            model: "mel-roformer".into(),
            name: "Mel-Band RoFormer (vocals)".into(),
            phase,
            downloaded_bytes: done,
            total_bytes: total,
            detail: detail.map(String::from),
        };
    let answer = |stage: &Stage| stage.scene().unwrap().find("answer").unwrap().props.clone();
    stage.set_installation(status(
        P::Downloading,
        Some(50_000_000),
        Some(200_000_000),
        Some("model.ckpt"),
    ));
    let p = answer(&stage);
    assert_eq!(p["label"], "Téléchargement des fichiers…");
    assert_eq!(p["fraction"], 0.25);
    assert_eq!(p["detail"], "50,0 Mo / 200 Mo · model.ckpt");
    assert_eq!(p["install"], "mel-roformer");
    assert_eq!(p["cancellable"], true);
    check_fixtures(vec![(
        "server/install/progress_download.json".into(),
        serde_json::from_str::<Value>(&stage.resync()[0]).unwrap(),
    )]);
    // Every byte there, the dependencies still installing: no percentage.
    stage.set_installation(status(
        P::Installing,
        None,
        None,
        Some("Installed 39 packages in 258ms"),
    ));
    let p = answer(&stage);
    assert_eq!(p["label"], "Installation des dépendances…");
    assert!(p.get("fraction").is_none_or(|f| f.is_null()), "{p:?}");
    assert_eq!(p["detail"], "Installed 39 packages in 258ms");
    check_fixtures(vec![(
        "server/install/progress_dependencies.json".into(),
        serde_json::from_str::<Value>(&stage.resync()[0]).unwrap(),
    )]);
    // Another model's status leaves the block alone.
    let mut other = status(P::Downloading, Some(1), Some(2), None);
    other.model = "other".into();
    stage.set_installation(other);
    assert_eq!(answer(&stage)["label"], "Installation des dépendances…");
    // The step gone: the window is told, the banner shows again.
    stage.end_workflow(true);
    assert_eq!(shown.recv().await.unwrap(), None);
    assert_eq!(stage.shown_install(), None);
}

/// In one request the model may move the workflow once: a second answer
/// (to a step the user was never asked) is refused; the next request may
/// answer again. A prompt handed to the turn (`say_now`) is never said
/// again by the deferred path for the same step state.
#[tokio::test]
async fn the_model_moves_a_workflow_once_per_request_and_prompts_are_said_once() {
    let e = env();
    e.host.busy.store(true, Ordering::SeqCst);
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    settle().await;
    // The first prompt could not be said (a turn holds the slot).
    assert!(e.wf.has_deferred());
    e.wf.begin_turn();
    let out =
        e.wf.answer_from_model(None, None, Some(&json!("Paul")), None, None)
            .await
            .unwrap();
    assert_eq!(out.view["say_now"], "Paul, c’est bien ça ?");
    let out =
        e.wf.answer_from_model(None, None, Some(&json!("oui")), None, None)
            .await
            .unwrap();
    assert!(
        out.view["invalid"].as_str().unwrap().contains("Refused"),
        "{:?}",
        out.view
    );
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), None);
    // The slot frees: the deferred question is stale (the step moved), and
    // the turn said the waiting one: nothing more.
    e.host.busy.store(false, Ordering::SeqCst);
    e.wf.say_deferred().await;
    assert!(e.host.said.lock().unwrap().is_empty(), "{:?}", e.host.said);
    // The user's next request: "oui" applies.
    e.wf.begin_turn();
    e.wf.answer_from_model(None, None, Some(&json!("oui")), None, None)
        .await
        .unwrap();
    assert_eq!(e.owner.name.lock().unwrap().as_deref(), Some("Paul"));
}

/// A click shows a step whose prompt the turn already handed out: said
/// once only.
#[tokio::test]
async fn a_step_state_is_not_said_twice_by_the_deferred_path() {
    let e = env();
    e.wf.start("owner_voice", &init(), Origin::Click)
        .await
        .unwrap();
    settle().await;
    assert_eq!(e.host.said.lock().unwrap().len(), 1);
    // The same step state shown again (a click that leaves it, a spoken
    // name that is the same): its question is not said again.
    e.click("act-nothing", EventName::Press, json!(null)).await;
    e.wf.spoken("Paul").await.unwrap();
    e.wf.spoken("Paul").await.unwrap();
    e.wf.say_deferred().await;
    let said = e.host.said.lock().unwrap().clone();
    assert!(
        said.iter()
            .filter(|s| s.contains("Comment vous appelez"))
            .count()
            == 1,
        "{said:?}"
    );
}

/// "Ignored" lines: a reason code (never the words heard), repeats of one
/// reason within a few seconds counted as one line.
#[tokio::test]
async fn ignored_reasons_collapse_into_one_counted_line() {
    let stage = Stage::new("fr");
    let (_snap, mut rx, _guard) = stage.connect();
    assert_eq!(stage.show_ignored("other-voice", None, None), 1);
    assert_eq!(stage.show_ignored("other-voice", None, None), 2);
    assert_eq!(stage.show_ignored("not-recognised", Some("Nova"), None), 1);
    let mut got = Vec::new();
    while let Ok(m) = rx.try_recv() {
        let v: Value = serde_json::from_str(&m).unwrap();
        if v["type"] == "ignored" {
            got.push(v);
        }
    }
    assert_eq!(got.len(), 3);
    assert_eq!(got[1]["count"], 2);
    assert_eq!(got[2]["name"], "Nova");
    assert!(got[0].get("text").is_none());
    // The line offering to turn the filter off (its nonce fixed for the
    // fixture: a fresh one each time).
    stage.show_ignored_offering("other-voice", None, None);
    let mut offered = None;
    while let Ok(m) = rx.try_recv() {
        let v: Value = serde_json::from_str(&m).unwrap();
        if v["type"] == "ignored" {
            offered = Some(v);
        }
    }
    let mut offered = offered.unwrap();
    assert_eq!(offered["offer"]["action"], "voice-filter-off");
    offered["offer"]["nonce"] = json!("0123456789abcdef0123456789abcdef");
    check_fixtures(vec![
        ("server/ignored/not_recognised.json".into(), got[2].clone()),
        ("server/ignored/offer_filter_off.json".into(), offered),
    ]);
}
