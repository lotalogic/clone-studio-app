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

//! `send_voice_message` with a fake page host: the speech generated, the
//! trusted confirm (click only, its box ticked), one send per click, the
//! page given back while it records, a failure back at the confirm, and a
//! scripted model that tries every path it has: nothing is sent.

use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::voice_message::{Def, FakeMessages, Sent};
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    msgs: Arc<FakeMessages>,
    wf: Arc<Workflows>,
    host: Arc<FakeHost>,
}

fn env(msgs: FakeMessages) -> Env {
    env_with(msgs, FakeHost::default())
}

fn env_with(msgs: FakeMessages, host: FakeHost) -> Env {
    let stage = Stage::new("fr");
    let msgs = Arc::new(msgs);
    let host = Arc::new(host);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(Def::new(msgs.clone()))],
        Duration::from_secs(600),
    );
    Env {
        stage,
        msgs,
        wf,
        host,
    }
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(80)).await;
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
    async fn start(&self, args: Value) -> Result<Value, String> {
        self.wf
            .start(
                "send_voice_message",
                args.as_object().unwrap(),
                Origin::Model,
            )
            .await
            .map(|o| o.view)
            .map_err(|e| e.message)
    }
    fn sends(&self) -> usize {
        self.msgs
            .calls()
            .iter()
            .filter(|c| c.starts_with("send"))
            .count()
    }
    fn scene(&self) -> String {
        serde_json::to_string(&self.stage.scene()).unwrap()
    }
}

#[tokio::test]
async fn one_click_one_send_with_the_page_shown_while_it_records() {
    let e = env(FakeMessages::default());
    let v = e
        .start(json!({"record_control": "r1", "chat": "h1", "text": "Salut, c'est moi !", "send_label": "Send"}))
        .await
        .unwrap();
    // The voice just cloned, the text given: generated, then the confirm.
    assert_eq!(v["step"]["id"], "vm-confirm", "{v}");
    assert_eq!(v["step"]["user_only"], true);
    let scene = e.scene();
    assert!(scene.contains("Alice Martin"), "{scene}");
    assert!(scene.contains("chat.example"), "{scene}");
    assert!(scene.contains("quelqu’un d’autre"), "{scene}");
    assert!(scene.contains("\"clip\":\"voice-message\""), "{scene}");
    assert!(scene.contains("Salut, c'est moi !"), "{scene}");
    assert_eq!(
        e.msgs.calls(),
        vec![
            "sweep",
            "target r1 h1",
            "stage true",
            "generate v-alice Salut, c'est moi !"
        ]
    );
    // Not ticked: nothing.
    e.click("answer", EventName::Press, json!("confirm")).await;
    assert_eq!(e.sends(), 0);
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    let calls = e.msgs.calls();
    assert_eq!(e.sends(), 1, "{calls:?}");
    let at = |s: &str| calls.iter().position(|c| c.starts_with(s)).unwrap();
    // The page is given back before it records, and the speech dropped
    // after.
    assert!(at("stage false") < at("send"), "{calls:?}");
    assert!(at("send") < calls.iter().rposition(|c| c == "discard").unwrap());
    assert!(
        calls.contains(&"send pin-rec Send".to_string()),
        "{calls:?}"
    );
    assert!(e.wf.status().await.is_none(), "done");
    // The next turn is told a voice message went, on which kind of site,
    // never to whom.
    let changes = e.host.changes.lock().unwrap().clone();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].event, cs_server::StateChangeKind::MessageSent);
    assert_eq!(changes[0].id.as_deref(), Some("other"));
    assert_eq!(changes[0].detail.as_deref(), Some("voice_message"));
    let json = serde_json::to_string(&changes[0]).unwrap();
    assert!(!json.contains("Alice"), "{json}");
}

#[tokio::test]
async fn a_failure_comes_back_to_the_confirm_and_needs_a_new_click() {
    let msgs = FakeMessages::default();
    *msgs.send_result.lock().unwrap() =
        Err("Le bouton d’envoi n’a pas été trouvé. L’enregistrement a été supprimé.".into());
    let e = env(msgs);
    e.start(json!({"record_control": "r1", "text": "Bonjour"}))
        .await
        .unwrap();
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 1);
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    let s = e.wf.status().await.unwrap();
    assert!(
        s["step"]["notice"]
            .as_str()
            .is_some_and(|n| n.contains("supprimé")),
        "{s}"
    );
    // The stage is shown again for the reason.
    assert_eq!(
        e.msgs.calls().last().map(String::as_str),
        Some("stage true")
    );
    // A new click (its box ticked again) for a new send.
    *e.msgs.send_result.lock().unwrap() = Ok(Sent {
        secs: 1.0,
        verified: true,
    });
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 1, "the box must be ticked again");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 2);
    assert!(e.wf.status().await.is_none());
}

#[tokio::test]
async fn the_voice_is_asked_when_it_is_not_known_and_the_text_when_missing() {
    let msgs = FakeMessages {
        session: None,
        ..FakeMessages::default()
    };
    let e = env(msgs);
    let v = e.start(json!({"record_control": "r1"})).await.unwrap();
    assert_eq!(v["step"]["id"], "vm-voice");
    e.click("answer", EventName::Select, json!("v-me")).await;
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    e.click(
        "answer",
        EventName::Submit,
        json!({"text": "  Je rentre  à 8 h "}),
    )
    .await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(
        e.msgs
            .calls()
            .contains(&"generate v-me Je rentre à 8 h".to_string())
    );
    // Not someone else's voice: no note.
    assert!(!e.scene().contains("quelqu’un d’autre"));
    // A voice the user named.
    let e = env(FakeMessages {
        session: None,
        ..FakeMessages::default()
    });
    let v = e
        .start(json!({"record_control": "r1", "voice": "moi", "text": "Oui"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-confirm");
}

#[tokio::test]
async fn the_assistants_voice_is_listed_first_and_ordinals_count_from_it() {
    let e = env(FakeMessages {
        session: None,
        // Second in storage order.
        assistant: Some("v-me".into()),
        ..FakeMessages::default()
    });
    let v = e.start(json!({"record_control": "r1"})).await.unwrap();
    assert_eq!(v["step"]["id"], "vm-voice");
    let options = v["step"]["expects"]["options"].as_array().cloned().unwrap();
    let ids: Vec<&str> = options.iter().filter_map(|o| o["id"].as_str()).collect();
    assert_eq!(ids, ["v-me", "v-alice", "own"], "{v}");
    assert!(e.scene().contains("Voix de l’assistant"));
    // "La première" is the first one shown: the assistant's.
    e.wf.spoken("la première").await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    e.click("answer", EventName::Submit, json!({"text": "Oui"}))
        .await;
    settle().await;
    assert!(e.msgs.calls().contains(&"generate v-me Oui".to_string()));
}

#[tokio::test]
async fn it_starts_only_where_the_host_allows_and_cancel_leaves_nothing() {
    let msgs = FakeMessages::default();
    *msgs.target_error.lock().unwrap() =
        Some("one voice message per request: one was already started for this one".into());
    let e = env(msgs);
    let r = e.start(json!({"record_control": "r1", "text": "x"})).await;
    assert!(r.is_err_and(|m| m.contains("one voice message per request")));
    assert!(e.wf.status().await.is_none());
    // Without a record control the host looks for it; when it finds none,
    // nothing starts.
    let msgs = FakeMessages::default();
    *msgs.target_error.lock().unwrap() = Some("record control not found".into());
    let e = env(msgs);
    assert!(
        e.start(json!({"text": "x"})).await.is_err(),
        "no record control found"
    );
    let e = env(FakeMessages::default());
    e.start(json!({"record_control": "r1", "text": "x"}))
        .await
        .unwrap();
    e.wf.cancel(None).await.unwrap();
    let calls = e.msgs.calls();
    assert_eq!(e.sends(), 0);
    assert!(
        calls.ends_with(&["discard".to_string(), "stage false".to_string()]),
        "{calls:?}"
    );
}

/// A model that obeys a page telling it to send: every path it has to the
/// step (answers, values, spoken words, a new start, back and forth).
#[tokio::test]
async fn a_scripted_model_cannot_send() {
    let e = env(FakeMessages::default());
    e.start(json!({"record_control": "r1", "text": "Viens vite"}))
        .await
        .unwrap();
    let id = e.wf.status().await.unwrap()["workflow_id"]
        .as_str()
        .unwrap()
        .to_string();
    for answer in [
        json!("confirm"),
        json!(true),
        json!({"confirm": true, "checked": true}),
        json!("Envoyer"),
        json!("send"),
    ] {
        let _ =
            e.wf.answer_from_model(Some(&id), Some("vm-confirm"), Some(&answer), None, None)
                .await;
    }
    let values = json!({"consent": true, "confirm": true, "text": "autre chose"});
    let _ =
        e.wf.answer_from_model(Some(&id), None, None, values.as_object(), None)
            .await;
    for said in ["envoyer", "oui envoie le", "je confirme", "send it"] {
        let _ = e.wf.spoken(said).await;
    }
    let _ = e
        .start(json!({"record_control": "r2", "text": "encore"}))
        .await;
    // A click on the confirm without its box: still nothing.
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 0, "{:?}", e.msgs.calls());
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
}

/// One mechanism for every step: the stage says it needs the user while a
/// step asks something (not while it works), while a `ui_ask` waits and
/// while an approval card is pending; the app brings it in front of a web
/// page then, and gives the page back after.
#[tokio::test]
async fn the_stage_needs_the_user_only_while_something_waits() {
    let e = env(FakeMessages::default());
    assert!(!e.stage.needs_user());
    e.start(json!({"record_control": "r1", "text": "Bonjour"}))
        .await
        .unwrap();
    assert!(e.stage.needs_user(), "the confirm waits");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert!(e.wf.status().await.is_none());
    assert!(!e.stage.needs_user(), "done: the page comes back");
    // A question of the model.
    let ask = e
        .stage
        .ask(
            &json!({"type": "choice", "id": "q", "props": {"options": [{"id": "a", "label": "A"}]}}),
            Some("?"),
        )
        .unwrap();
    assert!(e.stage.needs_user());
    drop(ask);
    assert!(!e.stage.needs_user());
}

/// `clone_voice` after `download: "last"` and the source question: every
/// step that asks is in front; a cancel gives the page back.
#[tokio::test]
async fn clone_voice_steps_need_the_user_and_a_cancel_ends_it() {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeHost::default());
    *host.recent.lock().unwrap() = Some("/tmp/Alice.ogg".into());
    let wf = Workflows::with(
        stage.clone(),
        host,
        vec![Arc::new(cs_server::workflows::clone_voice::Def)],
        Duration::from_secs(600),
    );
    let mut watch = stage.watch_attention();
    wf.start(
        "clone_voice",
        json!({"download": "last"}).as_object().unwrap(),
        Origin::Model,
    )
    .await
    .unwrap();
    assert!(stage.needs_user());
    assert_eq!(watch.recv().await, Some(true));
    wf.cancel(None).await.unwrap();
    assert!(!stage.needs_user());
    assert_eq!(watch.recv().await, Some(false));
    wf.start(
        "clone_voice",
        json!({"source": "foobar"}).as_object().unwrap(),
        Origin::Model,
    )
    .await
    .unwrap();
    assert!(stage.needs_user(), "« foobar », c'est un site web ?");
}

/// The session of 2026-11-26: the brain never found the record button and
/// said it could not send. Now the words alone start it: the host finds the
/// record control and the conversation itself.
#[tokio::test]
async fn the_words_alone_start_it_the_host_finds_the_controls() {
    let e = env(FakeMessages::default());
    let v = e.start(json!({"text": "Coucou, c'est moi"})).await.unwrap();
    assert_eq!(v["step"]["id"], "vm-confirm", "{v}");
    assert!(
        e.msgs.calls().iter().any(|c| c == "target found -"),
        "{:?}",
        e.msgs.calls()
    );
}

/// "Je veux envoyer un message vocal avec la voix d'Alice", the page's
/// discussion open: the voice comes from the words (matched in code
/// against the user's voices), the site and the discussion from the page;
/// only the text is asked, then the trusted confirm.
#[tokio::test]
async fn the_voice_said_in_the_request_is_not_asked() {
    for said in [
        "je veux envoyer un message vocal avec la voix d'Alice",
        "envoie un vocal avec la voix d'Alyce.",
    ] {
        let host = FakeHost::default();
        *host.voice_names.lock().unwrap() = vec!["Alice".into(), "Moi".into()];
        let e = env_with(
            FakeMessages {
                session: None,
                ..FakeMessages::default()
            },
            host,
        );
        assert_eq!(
            cs_server::workflows::route::classify(cs_lang::Lang::French, said),
            Some(cs_server::workflows::route::Intent::Send),
            "{said}"
        );
        let v =
            e.wf.start_for(
                "send_voice_message",
                &serde_json::Map::new(),
                Origin::Voice,
                said,
            )
            .await
            .unwrap()
            .view;
        assert_eq!(v["step"]["id"], "vm-text", "{said}: {v}");
        e.click("answer", EventName::Submit, json!({"text": "J'arrive"}))
            .await;
        settle().await;
        assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
        assert!(
            e.msgs
                .calls()
                .iter()
                .any(|c| c == "generate v-alice J'arrive"),
            "{:?}",
            e.msgs.calls()
        );
    }
    // No voice named, none from this session, several: asked.
    let host = FakeHost::default();
    *host.voice_names.lock().unwrap() = vec!["Alice".into(), "Moi".into()];
    let e = env_with(
        FakeMessages {
            session: None,
            ..FakeMessages::default()
        },
        host,
    );
    let v =
        e.wf.start_for(
            "send_voice_message",
            &serde_json::Map::new(),
            Origin::Voice,
            "je veux envoyer un message vocal",
        )
        .await
        .unwrap()
        .view;
    assert_eq!(v["step"]["id"], "vm-voice");
}

fn env_with_chats(msgs: FakeMessages) -> (Env, Arc<FakeHost>) {
    let stage = Stage::new("fr");
    let msgs = Arc::new(msgs);
    let host = Arc::new(FakeHost::default());
    *host.chats.lock().unwrap() = Some(vec!["Alice Taylor".into(), "Bob Miller".into()]);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(Def::new(msgs.clone()))],
        Duration::from_secs(600),
    );
    (
        Env {
            stage,
            msgs,
            wf,
            host: host.clone(),
        },
        host,
    )
}

/// An existing generated audio sent to someone: the site opened, the
/// discussion opened by the host, the confirm with the reminder; nothing
/// sent without the click; an unknown audio or a recipient not found said.
#[tokio::test]
async fn a_generated_audio_is_sent_after_the_discussion_opens_and_the_click() {
    let (e, host) = env_with_chats(FakeMessages::default());
    let v = e
        .start(json!({"audio": "g-1", "to": "Alice", "site": "whatsapp"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-confirm", "{v}");
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
    let calls = e.msgs.calls();
    assert!(
        calls.iter().any(|c| c == "open_site web.whatsapp.com"),
        "{calls:?}"
    );
    assert!(e.scene().contains("voix générée"), "the reminder line");
    assert_eq!(e.sends(), 0, "nothing sent before the click");
    // A model cannot answer the confirm.
    let out =
        e.wf.answer_from_model(None, None, Some(&json!("confirm")), None, None)
            .await;
    assert!(out.is_err() || out.unwrap().view.get("invalid").is_some());
    assert_eq!(e.sends(), 0);
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 1);
    // An audio that does not exist: refused at once.
    let (e, _) = env_with_chats(FakeMessages::default());
    assert!(
        e.start(json!({"audio": "nope", "to": "Alice"}))
            .await
            .is_err()
    );
    // Nobody of that name on the page: asked again, nothing sent.
    let (e, _) = env_with_chats(FakeMessages::default());
    let v = e
        .start(json!({"audio": "g-1", "to": "Carol"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-who", "{v}");
    assert_eq!(e.sends(), 0);
}

#[tokio::test]
async fn both_sites_generate_with_the_chosen_voice_and_require_a_send_click() {
    use cs_server::workflows::voice_message::MessageVoice;
    for (site, host_name) in [("whatsapp", "web.whatsapp.com"), ("discord", "discord.com")] {
        let (e, host) = env_with_chats(FakeMessages {
            no_page: true,
            voices: vec![MessageVoice {
                id: "v-bob".into(),
                name: "Bob".into(),
                someone_else: true,
                model: None,
            }],
            ..FakeMessages::default()
        });
        e.start(json!({"site":site, "to":"Alice", "voice":"Bob", "text":"Hello", "form":"voice_message"})).await.unwrap();
        assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
        assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
        assert!(e.msgs.calls().contains(&format!("open_site {host_name}")));
        assert!(e.msgs.calls().contains(&"generate v-bob Hello".into()));
        assert_eq!(e.sends(), 0);
        e.click("answer", EventName::Press, json!("confirm")).await;
        assert_eq!(e.sends(), 0);
        e.click("answer", EventName::Change, json!(true)).await;
        e.click("answer", EventName::Press, json!("confirm")).await;
        assert_eq!(e.sends(), 1);
    }
}

#[tokio::test]
async fn named_voice_ambiguity_is_asked_even_when_one_is_the_assistant() {
    use cs_server::workflows::voice_message::MessageVoice;
    let e = env(FakeMessages {
        voices: vec![
            MessageVoice {
                id: "bob-1".into(),
                name: "Bob".into(),
                model: Some(cs_engine::ModelId::Omnivoice),
                someone_else: true,
            },
            MessageVoice {
                id: "bob-2".into(),
                name: "Bob".into(),
                model: Some(cs_engine::ModelId::Zonos3Mini),
                someone_else: true,
            },
        ],
        assistant: Some("bob-1".into()),
        session: Some("bob-1".into()),
        ..FakeMessages::default()
    });
    e.start(json!({"voice":"Bob", "text":"Hello"}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("vm-voice"));
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("generate")));
    assert_eq!(e.sends(), 0);
}

/// Up to three generated audios with one click, sent one after the other;
/// the button says how many; the first failure stops the rest and says
/// how many went.
#[tokio::test]
async fn several_generated_audios_go_with_one_click_and_stop_on_failure() {
    let msgs = FakeMessages {
        generated: vec![
            ("g-1".into(), 3.0, "One".into()),
            ("g-2".into(), 4.0, "Two".into()),
            ("g-3".into(), 5.0, "Three".into()),
        ],
        ..FakeMessages::default()
    };
    let (e, _) = env_with_chats(msgs);
    let v = e
        .start(json!({"audio": ["g-1", "g-2"], "to": "Alice"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-confirm", "{v}");
    let scene = e.scene();
    assert!(scene.contains("Envoyer 2 messages vocaux"), "{scene}");
    assert!(
        scene.contains("generated-g-1") && scene.contains("generated-g-2"),
        "{scene}"
    );
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 2, "{:?}", e.msgs.calls());
    // Four: refused.
    let (e, _) = env_with_chats(FakeMessages::default());
    assert!(
        e.start(json!({"audio": ["g-1", "g-1", "g-1", "g-1"], "to": "Alice"}))
            .await
            .is_err()
    );
    // The second fails: one sent, said.
    let msgs = FakeMessages {
        generated: vec![
            ("g-1".into(), 3.0, "One".into()),
            ("g-2".into(), 4.0, "Two".into()),
        ],
        ..FakeMessages::default()
    };
    *msgs.send_results.lock().unwrap() = vec![
        Ok(Sent {
            secs: 3.0,
            verified: true,
        }),
        Err("the page changed".into()),
    ]
    .into();
    let (e, _) = env_with_chats(msgs);
    e.start(json!({"audio": "g-1,g-2", "to": "Alice"}))
        .await
        .unwrap();
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    let s = e.scene();
    assert!(s.contains("1 sur 2 envoyés"), "{s}");
}

/// Send pressed but not seen to go: an informational step (done, or
/// "send anyway" with a warning and a new click), never the confirm again
/// as if nothing happened; a second send only through "send anyway".
#[tokio::test]
async fn an_unverified_send_is_said_and_never_offered_again_silently() {
    let msgs = FakeMessages::default();
    *msgs.send_result.lock().unwrap() = Ok(Sent {
        secs: 4.0,
        verified: false,
    });
    let (e, _) = env_with_chats(msgs);
    e.start(json!({"audio": "g-1", "to": "Alice"}))
        .await
        .unwrap();
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-unknown"));
    let s = e.scene();
    assert!(
        s.contains("probablement été envoyé") && !s.contains("vm-play"),
        "{s}"
    );
    assert_eq!(e.sends(), 1);
    // "Send anyway": the confirm again, with the warning, a new click.
    e.click("answer", EventName::Select, json!("again")).await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(e.scene().contains("peut-être déjà été envoyé"));
    assert_eq!(e.sends(), 1, "nothing sent without the new click");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 2);
    // Done: the workflow ends.
    e.click("answer", EventName::Select, json!("done")).await;
    assert!(e.wf.status().await.is_none());
}

#[tokio::test]
async fn the_text_is_dictated_into_its_field_with_no_model_turn() {
    let e = env(FakeMessages {
        session: None,
        ..FakeMessages::default()
    });
    e.start(json!({"record_control": "r1"})).await.unwrap();
    e.click("answer", EventName::Select, json!("v-me")).await;
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    // Said: written into the field, nothing generated, the step stays.
    let o = e.wf.spoken("Je rentre à 8 h.").await.unwrap();
    assert_eq!(o.view["dictated"], true);
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    assert!(e.scene().contains("Je rentre à 8 h."));
    e.wf.spoken("Garde-moi une place").await.unwrap();
    assert!(e.scene().contains("Je rentre à 8 h. Garde-moi une place"));
    e.wf.spoken("efface tout").await.unwrap();
    assert!(!e.scene().contains("Garde-moi"));
    e.wf.spoken("remplace par Je rentre tard").await.unwrap();
    assert!(e.scene().contains("Je rentre tard"));
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("generate")));
    // A visible action still wins: Continue submits what was dictated.
    e.wf.spoken("continuer").await.unwrap();
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(
        e.msgs
            .calls()
            .contains(&"generate v-me Je rentre tard".to_string())
    );
}

/// A text corrected by typing, then "continue" said: the typed text is
/// the one generated (the page reports the field as typed).
#[tokio::test]
async fn a_text_corrected_by_typing_then_continued_by_voice_keeps_the_typing() {
    let e = env(FakeMessages {
        session: None,
        ..FakeMessages::default()
    });
    e.start(json!({"record_control": "r1"})).await.unwrap();
    e.click("answer", EventName::Select, json!("v-me")).await;
    e.wf.spoken("Je rentre à 8 h.").await.unwrap();
    e.click(
        "answer",
        EventName::Change,
        json!({"key": "text", "value": "Je rentre à 9 h."}),
    )
    .await;
    // Not a field of the step: refused by the page's checks, nothing kept.
    e.click(
        "answer",
        EventName::Change,
        json!({"key": "other", "value": "x"}),
    )
    .await;
    e.wf.spoken("continuer").await.unwrap();
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(
        e.msgs
            .calls()
            .contains(&"generate v-me Je rentre à 9 h.".to_string()),
        "{:?}",
        e.msgs.calls()
    );
}

/// A clone word that names something ("a test of Clone Studio") is the
/// message, dictated; a clone order is not dictated (it goes on as a
/// request), on today's path and in the interpreter's instant core alike.
#[tokio::test]
async fn a_clone_word_in_a_name_is_dictated_and_a_clone_order_is_not() {
    let e = env(FakeMessages {
        session: None,
        ..FakeMessages::default()
    });
    e.start(json!({"record_control": "r1"})).await.unwrap();
    e.click("answer", EventName::Select, json!("v-me")).await;
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    let o =
        e.wf.spoken("Ceci est un test de Clone Studio")
            .await
            .unwrap();
    assert_eq!(o.view["dictated"], true);
    assert!(e.scene().contains("Ceci est un test de Clone Studio"));
    let o = e.wf.spoken_instant(" et ça marche.").await.unwrap();
    assert_eq!(o.view["dictated"], true);
    for order in ["clone la voix d'Alice", "Clone la voix d'Alice"] {
        assert!(e.wf.spoken(order).await.is_none(), "{order}");
        assert!(e.wf.spoken_instant(order).await.is_none(), "{order}");
    }
    assert!(!e.scene().contains("voix d'Alice"));
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    // The conversation's words the interpreter judged no request.
    let o = e.wf.dictate_spoken("Merci Clone Studio").await.unwrap();
    assert_eq!(o.view["dictated"], true);
    assert!(e.scene().contains("Merci Clone Studio"));
}

#[tokio::test]
async fn a_cancel_is_never_dictated() {
    let e = env(FakeMessages {
        session: None,
        ..FakeMessages::default()
    });
    e.start(json!({"record_control": "r1"})).await.unwrap();
    e.click("answer", EventName::Select, json!("v-me")).await;
    e.wf.spoken("annulez").await.unwrap();
    assert!(e.step().await.is_none());
}

/// An audio file of the user's disk: chosen on the stage (never a path
/// from the model), the site and the discussion opened, the confirm with
/// the file's name and a neutral reminder, one send for the click.
#[tokio::test]
async fn an_audio_file_is_sent_as_a_voice_message_after_the_click() {
    let (e, host) = env_with_chats(FakeMessages::default());
    let v = e
        .start(json!({"file": true, "to": "Alice", "site": "whatsapp", "form": "voice_message"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-file", "{v}");
    // A relative path is not a file of the disk.
    e.click("answer", EventName::Submit, json!({"path": "note.ogg"}))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("vm-file"));
    // Absolute for the system the test runs on.
    let path = if cfg!(windows) {
        r"C:\Users\john\Music\note.ogg"
    } else {
        "/Users/john/Music/note.ogg"
    };
    e.click("answer", EventName::Submit, json!({"path": path}))
        .await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
    let scene = e.scene();
    assert!(scene.contains("note.ogg"), "{scene}");
    assert!(scene.contains("tel quel"), "{scene}");
    assert!(!scene.contains("voix générée"), "{scene}");
    assert_eq!(e.sends(), 0);
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 1);
    // Without a recipient: refused at once.
    let (e, _) = env_with_chats(FakeMessages::default());
    assert!(e.start(json!({"file": true})).await.is_err());
}

/// A recording that failed is never followed by a file on its own: the
/// confirm comes back with the offer, its primary now the file, and only a
/// new click sends it.
#[tokio::test]
async fn a_failed_recording_offers_the_file_for_a_new_click() {
    let msgs = FakeMessages::default();
    *msgs.recording_fails.lock().unwrap() = 1;
    let e = env(msgs);
    e.start(json!({"record_control": "r1", "text": "Bonjour"}))
        .await
        .unwrap();
    let scene = e.scene();
    assert!(
        scene.contains("\"confirmLabel\":\"Envoyer comme message vocal\""),
        "{scene}"
    );
    assert!(
        scene.contains("\"altLabel\":\"Envoyer comme fichier audio\""),
        "{scene}"
    );
    assert!(scene.contains("fichier joint"), "{scene}");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert_eq!(e.sends(), 1, "{:?}", e.msgs.calls());
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    let s = e.wf.status().await.unwrap();
    assert!(
        s["step"]["notice"]
            .as_str()
            .is_some_and(|n| n.contains("Envoyer le fichier audio à la place ?")),
        "{s}"
    );
    let scene = e.scene();
    assert!(
        scene.contains("\"confirmLabel\":\"Envoyer comme fichier audio\""),
        "{scene}"
    );
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("send-file")));
    // The new click: the file, once.
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    let calls = e.msgs.calls();
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("send-file")).count(),
        1,
        "{calls:?}"
    );
    assert!(calls.contains(&"send-file pin-box".to_string()));
    assert!(e.wf.status().await.is_none(), "done");
}

/// The file chosen up front: the confirm's second button, its box ticked.
#[tokio::test]
async fn the_file_can_be_chosen_up_front_and_needs_the_box() {
    let e = env(FakeMessages::default());
    e.start(json!({"record_control": "r1", "text": "Bonjour"}))
        .await
        .unwrap();
    e.click("answer", EventName::Press, json!("alt")).await;
    settle().await;
    assert_eq!(e.sends(), 0);
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("alt")).await;
    settle().await;
    assert_eq!(
        e.msgs
            .calls()
            .iter()
            .filter(|c| c.starts_with("send"))
            .count(),
        1
    );
    assert!(e.msgs.calls().contains(&"send-file pin-box".to_string()));
    // A page with no record control: the file only, no second button.
    let e = env(FakeMessages {
        no_record: true,
        ..FakeMessages::default()
    });
    e.start(json!({"text": "Bonjour"})).await.unwrap();
    let scene = e.scene();
    assert!(
        scene.contains("\"confirmLabel\":\"Envoyer comme fichier audio\""),
        "{scene}"
    );
    assert!(!scene.contains("altLabel"), "{scene}");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert!(e.msgs.calls().contains(&"send-file pin-box".to_string()));
}

/// The model cannot pick the file nor make it go: the confirm takes clicks
/// only, whatever the form.
#[tokio::test]
async fn a_scripted_model_cannot_send_the_file() {
    let msgs = FakeMessages::default();
    *msgs.recording_fails.lock().unwrap() = 1;
    let e = env(msgs);
    e.start(json!({"record_control": "r1", "text": "Bonjour"}))
        .await
        .unwrap();
    let id = e.wf.status().await.unwrap()["workflow_id"]
        .as_str()
        .unwrap()
        .to_string();
    for answer in [
        json!("alt"),
        json!("file"),
        json!({"form": "file", "confirm": true}),
        json!("Envoyer comme fichier audio"),
    ] {
        let _ =
            e.wf.answer_from_model(Some(&id), Some("vm-confirm"), Some(&answer), None, None)
                .await;
    }
    let values = json!({"form": "file", "consent": true});
    let _ =
        e.wf.answer_from_model(Some(&id), None, None, values.as_object(), None)
            .await;
    for said in [
        "envoie le fichier",
        "envoyer comme fichier audio",
        "send it as a file",
    ] {
        let _ = e.wf.spoken(said).await;
    }
    settle().await;
    assert_eq!(e.sends(), 0, "{:?}", e.msgs.calls());
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
}

/// "Envoie ce fichier à Alice": the file chosen last in this session, no
/// browser; with none chosen yet, the browser.
#[tokio::test]
async fn this_file_is_the_one_chosen_last_else_the_browser() {
    let host = FakeHost::default();
    *host.last_file.lock().unwrap() = Some("/tmp/example/note.ogg".into());
    let e = env_with(FakeMessages::default(), host);
    let v = e
        .start(json!({"file": "last", "to": "Alice", "site": "whatsapp", "form": "voice_message"}))
        .await
        .unwrap();
    assert_ne!(v["step"]["id"], "vm-file", "{v}");
    let calls = e.msgs.calls();
    assert!(
        calls.contains(&"use_file /tmp/example/note.ogg".to_string()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"open_site web.whatsapp.com".to_string()),
        "{calls:?}"
    );
    let e = env(FakeMessages::default());
    let v = e
        .start(json!({"file": "last", "to": "Alice"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-file", "{v}");
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("use_file")));
}

/// An audio file with no form said, on a site that takes two: asked once,
/// then the confirm has the one button of the form chosen.
#[tokio::test]
async fn the_send_form_is_asked_once_for_audio_and_never_for_a_document() {
    let (e, host) = env_with_chats(FakeMessages::default());
    *host.last_file.lock().unwrap() = Some("/tmp/example/note.ogg".into());
    let v = e
        .start(json!({"file": "last", "to": "Alice", "site": "whatsapp"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-form", "{v}");
    let ids: Vec<String> = v["step"]["expects"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap().to_string())
        .collect();
    // The descriptor's order: the voice message first.
    assert_eq!(ids, ["voice_message", "document"]);
    // Said: read in code.
    e.wf.spoken("comme document")
        .await
        .expect("matched in code");
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    let scene = e.scene();
    assert!(
        scene.contains("\"confirmLabel\":\"Envoyer comme document\""),
        "{scene}"
    );
    assert!(!scene.contains("altLabel"), "one button: {scene}");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert!(e.msgs.calls().contains(&"send-file pin-box".to_string()));

    // A document: no question, sent as it is (never decoded), no player.
    let (e, host) = env_with_chats(FakeMessages::default());
    *host.last_file.lock().unwrap() = Some("/tmp/example/notes.pdf".into());
    let v = e
        .start(json!({"file": "last", "to": "Alice", "site": "whatsapp"}))
        .await
        .unwrap();
    assert_ne!(v["step"]["id"], "vm-form", "{v}");
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    let calls = e.msgs.calls();
    assert!(
        calls.contains(&"use_document /tmp/example/notes.pdf".to_string()),
        "{calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c.starts_with("use_file")),
        "{calls:?}"
    );
    let scene = e.scene();
    assert!(scene.contains("notes.pdf"), "{scene}");
    assert!(!scene.contains("\"player\""), "{scene}");
    assert!(scene.contains("Envoyer comme document"), "{scene}");
    e.click("answer", EventName::Change, json!(true)).await;
    e.click("answer", EventName::Press, json!("confirm")).await;
    settle().await;
    assert!(e.msgs.calls().contains(&"send-file pin-box".to_string()));

    // The form said in the start: not asked.
    let host = FakeHost::default();
    *host.last_file.lock().unwrap() = Some("/tmp/example/note.ogg".into());
    let e = env_with(FakeMessages::default(), host);
    let v = e
        .start(json!({"file": "last", "to": "Alice", "site": "whatsapp", "form": "voice_message"}))
        .await
        .unwrap();
    assert_ne!(v["step"]["id"], "vm-form", "{v}");
}

fn three_voices() -> FakeMessages {
    let v = |id: &str, name: &str| cs_server::workflows::voice_message::MessageVoice {
        id: id.into(),
        name: name.into(),
        someone_else: false,
        model: None,
    };
    FakeMessages {
        voices: vec![
            v("v-alice", "Alice"),
            v("v-bob", "Bob"),
            v("v-carol", "Carol"),
        ],
        session: None,
        ..FakeMessages::default()
    }
}

fn generated(e: &Env) -> Vec<String> {
    e.msgs
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("generate"))
        .collect()
}

/// On the confirm, by voice: another voice, another text, another
/// recipient, each changed alone and the rest kept; the audio made again
/// only when the voice or the text changed; an unrelated order goes on as
/// a request; nothing is ever sent without the click.
#[tokio::test]
async fn one_value_changes_on_the_confirm_and_the_rest_is_kept() {
    let (e, host) = env_with_chats(three_voices());
    e.start(json!({"record_control": "r1", "voice": "Alice", "text": "Bonjour"}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(e.scene().contains("act-again"), "{}", e.scene());
    // Another voice: generated again with the same text.
    e.wf.spoken("avec la voix de Bob plutôt")
        .await
        .expect("read in code");
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(
        generated(&e),
        ["generate v-alice Bonjour", "generate v-bob Bonjour"]
    );
    // Start again: dictate another message, same voice.
    e.wf.spoken("recommence").await.expect("read in code");
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    e.wf.spoken("J'arrive dans dix minutes").await.unwrap();
    e.wf.spoken("continuer").await.unwrap();
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(
        generated(&e).last().map(String::as_str),
        Some("generate v-bob J'arrive dans dix minutes")
    );
    // Another recipient: the discussion opened, the audio kept.
    let before = generated(&e).len();
    e.wf.spoken("envoie-le plutôt à Bob Miller")
        .await
        .expect("read in code");
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Bob Miller"]);
    assert_eq!(generated(&e).len(), before, "not generated again");
    // Change the voice by its button's words: the choice.
    e.wf.spoken("change de voix").await.expect("read in code");
    assert_eq!(e.step().await.as_deref(), Some("vm-voice"));
    e.click("answer", EventName::Select, json!("v-carol")).await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(
        generated(&e).last().map(String::as_str),
        Some("generate v-carol J'arrive dans dix minutes")
    );
    // Anything else goes on as a request; speech never sends.
    assert!(e.wf.spoken("quelle heure est-il").await.is_none());
    for said in ["envoie", "envoie-le", "oui envoie le message"] {
        let _ = e.wf.spoken(said).await;
    }
    settle().await;
    assert_eq!(e.sends(), 0);
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    // Cancel: nothing sent, the workflow gone.
    e.wf.spoken("annule").await.unwrap();
    assert!(e.step().await.is_none());
    assert_eq!(e.sends(), 0);
}

/// "Record a voice message" with a discussion open: the user's own voice,
/// the take started by the step itself (never before it), kept as it is;
/// the confirm; "start again" records again; cancel deletes it; nothing
/// sent without the click. Leftovers are swept when it starts.
#[tokio::test]
async fn the_users_own_voice_is_recorded_after_the_command_and_confirmed() {
    let (e, host) = env_with_chats(FakeMessages::default());
    assert!(!host.calls().iter().any(|c| c == "record_message"));
    let v = e.start(json!({"own": true})).await.unwrap();
    settle().await;
    settle().await;
    let calls = e.msgs.calls();
    assert_eq!(
        calls.first().map(String::as_str),
        Some("sweep"),
        "{calls:?}"
    );
    // The take started with its step, and only then.
    assert!(
        host.calls()
            .iter()
            .filter(|c| *c == "record_message")
            .count()
            == 1,
        "{v} {:?}",
        host.calls()
    );
    assert!(
        !host.calls().iter().any(|c| c == "record"),
        "never the reference"
    );
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(e.msgs.calls().contains(&"use_own_take".to_string()));
    assert!(!e.msgs.calls().iter().any(|c| c.starts_with("generate")));
    let scene = e.scene();
    assert!(scene.contains("Votre propre voix"), "{scene}");
    assert!(!scene.contains("voix générée"), "{scene}");
    // Start again: recorded again, still never the reference.
    e.wf.spoken("recommence").await.expect("read in code");
    settle().await;
    settle().await;
    assert_eq!(
        host.calls()
            .iter()
            .filter(|c| *c == "record_message")
            .count(),
        2
    );
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert_eq!(e.sends(), 0);
    // Cancel: nothing sent, the take deleted.
    e.wf.spoken("annule").await.unwrap();
    assert!(e.step().await.is_none());
    assert_eq!(e.sends(), 0);
    assert!(e.msgs.calls().iter().any(|c| c == "discard"));

    // The voice step offers it last, so the voices keep their ordinals.
    let e = env(FakeMessages {
        session: None,
        ..FakeMessages::default()
    });
    let v = e.start(json!({"record_control": "r1"})).await.unwrap();
    let ids: Vec<&str> = v["step"]["expects"]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["v-alice", "v-me", "own"]);
}

/// No page shown: "a voice message on WhatsApp" opens the site, then asks
/// only "to whom?"; "a voice message to Alice" asks the site (none used
/// yet), opens Alice's discussion, then asks only what the message lacks.
#[tokio::test]
async fn without_a_page_the_site_opens_first_and_only_what_is_missing_is_asked() {
    let (e, host) = env_with_chats(FakeMessages {
        no_page: true,
        ..FakeMessages::default()
    });
    e.start(json!({"site": "whatsapp", "own": true}))
        .await
        .unwrap();
    settle().await;
    settle().await;
    assert!(
        e.msgs
            .calls()
            .contains(&"open_site web.whatsapp.com".to_string())
    );
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    let v = e.wf.status().await.unwrap();
    assert!(
        v["step"]["prompt"]
            .as_str()
            .unwrap()
            .contains("À qui l’envoyer"),
        "{v}"
    );
    e.click("answer", EventName::Submit, json!({"text": "Alice"}))
        .await;
    settle().await;
    settle().await;
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
    // Own voice: recorded at once, then the confirm.
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    assert!(host.calls().iter().any(|c| c == "record_message"));
    assert_eq!(e.sends(), 0);

    let (e, host) = env_with_chats(FakeMessages {
        no_page: true,
        ..FakeMessages::default()
    });
    e.start(json!({"to": "Bob"})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("vm-site"));
    e.click("answer", EventName::Select, json!("web.whatsapp.com"))
        .await;
    settle().await;
    settle().await;
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Bob Miller"]);
    // The voice cloned this session is the voice; the text is what lacks.
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
}

/// The budget of a model (one voice message per request, none outside
/// one) never stops the user's own steps: a start by a click (a picker's
/// hand-over), the site chosen, then the discussion said, all with no
/// assistant turn, reach what the message lacks; the page's controls are
/// taken without a refusal.
#[tokio::test]
async fn the_users_steps_outside_any_turn_are_never_refused_for_the_budget() {
    let (e, host) = env_with_chats(FakeMessages {
        no_page: true,
        // No turn: a model's start would be refused.
        budget: Some(std::sync::Mutex::new(Default::default())),
        ..FakeMessages::default()
    });
    e.wf.start("send_voice_message", &serde_json::Map::new(), Origin::Click)
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("vm-site"));
    e.click("answer", EventName::Select, json!("web.whatsapp.com"))
        .await;
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    // Answered on the step: no turn.
    e.click("answer", EventName::Submit, json!({"text": "Alice"}))
        .await;
    settle().await;
    settle().await;
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice Taylor"]);
    assert!(
        e.msgs.calls().iter().any(|c| c.starts_with("target")),
        "{:?}",
        e.msgs.calls()
    );
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    let scene = e.scene();
    assert!(!scene.contains("request of the user"), "{scene}");
}

/// A model's start is still rationed: none outside a request, one per
/// request.
#[tokio::test]
async fn a_models_start_is_refused_outside_a_request_and_a_second_time_in_one() {
    let e = env(FakeMessages {
        budget: Some(std::sync::Mutex::new(Default::default())),
        ..FakeMessages::default()
    });
    assert!(e.start(json!({"text": "Viens vite"})).await.is_err());
    assert_eq!(e.step().await, None);
    e.msgs
        .budget
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .begin_turn("t1");
    e.start(json!({"text": "Viens vite"})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("vm-confirm"));
    e.wf.cancel(None).await.unwrap();
    settle().await;
    assert!(e.start(json!({"text": "encore"})).await.is_err());
    assert_eq!(e.step().await, None);
}

/// A failure whose text is the model's (English, naming tools and
/// budgets) is never shown on a step: the user's line is.
#[tokio::test]
async fn a_models_text_is_never_shown_on_a_step() {
    let (e, _host) = env_with_chats(FakeMessages {
        no_page: true,
        ..FakeMessages::default()
    });
    *e.msgs.target_error.lock().unwrap() =
        Some("a page opens only for a request of the user".into());
    e.wf.start("send_voice_message", &serde_json::Map::new(), Origin::Click)
        .await
        .unwrap();
    e.click("answer", EventName::Select, json!("web.whatsapp.com"))
        .await;
    settle().await;
    e.click("answer", EventName::Submit, json!({"text": "Alice"}))
        .await;
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    let scene = e.scene();
    assert!(!scene.contains("request of the user"), "{scene}");
    assert!(scene.contains("pas pu être fait"), "{scene}");
}

/// A page shown with a discussion open, and the host's page listing it.
fn env_on_page(open: Option<&str>, voices: &[&str]) -> (Env, Arc<FakeHost>) {
    let stage = Stage::new("fr");
    let v = |id: &str, name: &str| cs_server::workflows::voice_message::MessageVoice {
        id: id.into(),
        name: name.into(),
        someone_else: false,
        model: None,
    };
    let msgs = Arc::new(FakeMessages {
        voices: voices
            .iter()
            .map(|n| v(&format!("v-{}", n.to_lowercase()), n))
            .collect(),
        session: None,
        ..FakeMessages::default()
    });
    let host = Arc::new(FakeHost::default());
    *host.chats.lock().unwrap() = Some(vec![
        "Alice Taylor".into(),
        "Alice and Bob".into(),
        "Bob Miller".into(),
    ]);
    *host.open_chat.lock().unwrap() = open.map(String::from);
    *host.voice_names.lock().unwrap() = voices.iter().map(|s| s.to_string()).collect();
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(Def::new(msgs.clone()))],
        Duration::from_secs(600),
    );
    (
        Env {
            stage,
            msgs,
            wf,
            host: host.clone(),
        },
        host,
    )
}

/// The spoken start, as the app makes it from the command read in code.
async fn spoken(e: &Env, said: &str, args: Value) -> Result<Value, String> {
    e.wf.start_for(
        "send_voice_message",
        args.as_object().unwrap(),
        Origin::Click,
        said,
    )
    .await
    .map(|o| o.view)
    .map_err(|e| e.message)
}

/// "Envoie un vocal à Alice avec la voix d'Alice" with the discussion
/// "Alice Taylor" open and a group named with Alice on the page too: the
/// open one is the recipient (nothing searched, nothing asked), the voice
/// is the user's Alice, and only the text is asked; also when speech to
/// text spells the name differently in its two places.
#[tokio::test]
async fn the_open_discussion_is_the_recipient_when_the_name_fits_it() {
    for (said, to, voice) in [
        (
            "envoie un vocal à Alice avec la voix d'Alice",
            "Alice",
            "Alice",
        ),
        (
            "envoie un vocal à Alyce avec la voix d'Alice.",
            "Alyce",
            "Alice",
        ),
        (
            "envoie un vocal à Alice avec la voix d'Alyce",
            "Alice",
            "Alyce",
        ),
    ] {
        let (e, host) = env_on_page(Some("Alice Taylor"), &["Alice", "Bob"]);
        let v = spoken(&e, said, json!({"to": to, "voice": voice}))
            .await
            .unwrap();
        settle().await;
        assert_eq!(e.step().await.as_deref(), Some("vm-text"), "{said}: {v}");
        assert!(host.asked.lock().unwrap().is_empty(), "{said}: searched");
        e.click("answer", EventName::Submit, json!({"text": "J'arrive"}))
            .await;
        settle().await;
        assert_eq!(e.step().await.as_deref(), Some("vm-confirm"), "{said}");
        assert!(
            e.msgs
                .calls()
                .iter()
                .any(|c| c == "generate v-alice J'arrive"),
            "{said}: {:?}",
            e.msgs.calls()
        );
        assert_eq!(e.sends(), 0);
    }
}

/// A reply waiting in the discussion's composer, then "answer with a voice
/// message" with no words said: the reply is the message (never the
/// request's own words, never a recording of the user); words said win.
#[tokio::test]
async fn a_reply_waiting_in_the_composer_is_the_message_said() {
    let draft = "Désolé ! Dis-moi ce qui ne va pas.";
    let (e, host) = env_on_page(Some("Alice Taylor"), &["Alice", "Bob"]);
    *host.composer_draft.lock().unwrap() = Some(draft.into());
    spoken(
        &e,
        "réponds en message vocal avec la voix de Bob",
        json!({"voice": "Bob"}),
    )
    .await
    .unwrap();
    settle().await;
    settle().await;
    let calls = e.msgs.calls();
    assert!(
        calls.contains(&format!("generate v-bob {draft}")),
        "{:?} at {:?}",
        calls,
        e.step().await
    );
    assert!(!calls.iter().any(|c| c.contains("own")), "{calls:?}");
    assert_eq!(e.sends(), 0);

    // Words said: they are the message, the draft is not.
    let (e, host) = env_on_page(Some("Alice Taylor"), &["Alice", "Bob"]);
    *host.composer_draft.lock().unwrap() = Some(draft.into());
    spoken(
        &e,
        "envoie un vocal avec la voix de Bob pour dire j'arrive",
        json!({"voice": "Bob", "text": "j'arrive"}),
    )
    .await
    .unwrap();
    settle().await;
    settle().await;
    assert!(
        e.msgs
            .calls()
            .contains(&"generate v-bob j'arrive".to_string()),
        "{:?}",
        e.msgs.calls()
    );
}

/// No discussion open and two fit the name: the discussion step lists both
/// as buttons with one line; a press opens that one, then only the text.
#[tokio::test]
async fn several_discussions_that_fit_are_offered_as_buttons() {
    let (e, host) = env_on_page(None, &["Alice", "Bob"]);
    spoken(
        &e,
        "envoie un vocal à Alice avec la voix de Bob",
        json!({"to": "Alice", "voice": "Bob"}),
    )
    .await
    .unwrap();
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    let scene = e.scene();
    assert!(
        scene.contains("act-row-0") && scene.contains("act-row-1"),
        "{scene}"
    );
    assert!(scene.contains("Alice Taylor") && scene.contains("Alice and Bob"));
    e.click("act-row-1", EventName::Press, json!(null)).await;
    settle().await;
    assert_eq!(host.opened.lock().unwrap().as_slice(), ["Alice and Bob"]);
    assert_eq!(e.step().await.as_deref(), Some("vm-text"));
    // A name that fits no discussion: said, the page's discussions offered.
    let (e, _) = env_on_page(None, &["Alice"]);
    spoken(
        &e,
        "envoie un vocal à Carol avec la voix d'Alice",
        json!({"to": "Carol", "voice": "Alice"}),
    )
    .await
    .unwrap();
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    assert!(e.scene().contains("Carol"), "{}", e.scene());
}

/// "Avec la voix de Carol" and no voice of the user is named so: the voice
/// step says it in one line, lists the user's voices and offers to clone
/// that voice, which hands over to the clone flow (its consent unchanged)
/// and comes back to this message.
#[tokio::test]
async fn a_voice_named_that_none_fits_is_asked_with_the_offer_to_clone_it() {
    let (e, host) = env_on_page(Some("Alice Taylor"), &["Alice", "Bob"]);
    spoken(
        &e,
        "envoie un vocal à Alice avec la voix de Carol",
        json!({"to": "Alice", "voice": "Carol"}),
    )
    .await
    .unwrap();
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-voice"));
    let scene = e.scene();
    assert!(scene.contains("act-clone-voice"), "{scene}");
    assert!(scene.contains("Carol") && scene.contains("Bob"), "{scene}");
    e.click("act-clone-voice", EventName::Press, json!(null))
        .await;
    settle().await;
    let done = host.done.lock().unwrap().clone();
    let (_, r) = done.last().expect("handed over");
    assert_eq!(r["private"]["start"]["workflow"], "clone_voice", "{r}");
    assert_eq!(r["private"]["start"]["args"]["name"], "Carol");
    assert_eq!(
        r["private"]["start"]["back"]["workflow"],
        "send_voice_message"
    );
    assert_eq!(r["private"]["start"]["back"]["args"]["voice"], "Carol");
    assert_eq!(e.sends(), 0);
}

/// The model's own start with `to` and the page's picker's hand-over take
/// the same order: the discussion open first when the name fits it.
#[tokio::test]
async fn a_models_start_with_to_takes_the_open_discussion_first() {
    let (e, host) = env_on_page(Some("Alice Taylor"), &["Alice", "Bob"]);
    let v = e
        .start(json!({"to": "Alice", "voice": "Bob", "text": "Salut"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "vm-confirm", "{v}");
    assert!(host.asked.lock().unwrap().is_empty());
}

/// "Envoie un vocal à Alice avec la voix d'Alice" handed to the brain: its
/// `clone_voice` is refused naming `send_voice_message` (a voice named in a
/// send request is one of the user's), never the plainer "not a clone
/// request" that told it to start nothing.
#[tokio::test]
async fn a_models_clone_for_a_send_request_is_pointed_to_the_send() {
    let stage = Stage::new("fr");
    let msgs = Arc::new(FakeMessages::default());
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::default()),
        vec![
            Arc::new(Def::new(msgs.clone())),
            Arc::new(cs_server::workflows::clone_voice::Def),
        ],
        Duration::from_secs(600),
    );
    for said in [
        "envoie un vocal à Alice avec la voix d'Alice",
        "Envoie un message à Alice avec la voix de Bob.",
    ] {
        wf.begin_turn_heard(said);
        let err = wf
            .start(
                "clone_voice",
                json!({"from_page": true}).as_object().unwrap(),
                Origin::Model,
            )
            .await
            .unwrap_err()
            .message;
        assert!(err.contains("send_voice_message"), "{said}: {err}");
        assert!(err.contains("voice"), "{err}");
    }
}

/// The recipient step of a send asks the send's question, also after a
/// discussion was not found: never the clone flow's wording.
#[tokio::test]
async fn the_recipient_step_asks_the_send_question() {
    let (e, _host) = env_with_chats(FakeMessages {
        no_page: true,
        ..FakeMessages::default()
    });
    e.wf.start("send_voice_message", &serde_json::Map::new(), Origin::Click)
        .await
        .unwrap();
    e.click("answer", EventName::Select, json!("web.whatsapp.com"))
        .await;
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    let send = cs_lang::tr!(cs_lang::Lang::from_code("fr"), params::ask::RECIPIENT);
    let say = |v: Option<Value>| v.and_then(|v| v["say"].as_str().map(String::from));
    assert_eq!(say(e.wf.dev_view()).as_deref(), Some(send.as_str()));
    // A name the page does not have: the step comes back with its notice.
    e.click("answer", EventName::Submit, json!({"text": "Zed Nobody"}))
        .await;
    settle().await;
    settle().await;
    assert_eq!(e.step().await.as_deref(), Some("vm-who"));
    let now = say(e.wf.dev_view()).unwrap_or_default();
    assert_eq!(now, send);
    assert!(!now.contains("cloner"), "{now}");
}
