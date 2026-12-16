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

//! Where a voice comes from, as the user names it ("depuis WhatsApp",
//! "depuis mon micro", "depuis foobar"), and the values a model may give
//! `clone_voice`: a website is never the file step, an unknown word is
//! asked on screen, a name or model the user never said is not applied.

use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::clone_voice::{SourceKind, classify_source, site_address};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::{Origin, Workflows, said_by_user};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

struct Env {
    stage: Arc<Stage>,
    host: Arc<FakeHost>,
    wf: Arc<Workflows>,
}

fn env() -> Env {
    env_cleaner(true)
}

fn env_cleaner(cleaner: bool) -> Env {
    let stage = Stage::new("fr");
    let mut host = FakeHost::default();
    host.cleaner = cleaner;
    let host = Arc::new(host);
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(cs_server::workflows::clone_voice::Def)],
        Duration::from_secs(600),
    );
    Env { stage, host, wf }
}

impl Env {
    async fn click(&self, id: &str, name: EventName, value: Value) {
        self.stage.on_client(ClientMsg::Event {
            rev: self.stage.rev(),
            id: id.into(),
            name,
            value: Some(value),
        });
        tokio::time::sleep(Duration::from_millis(60)).await;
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
    /// A model's start, and what it leads to: the call itself comes back
    /// while a step works (a page loading), its turn not held; the view is
    /// then the one the work ends on.
    async fn start(&self, args: Value) -> Result<Value, String> {
        let v = self
            .wf
            .start("clone_voice", args.as_object().unwrap(), Origin::Model)
            .await
            .map(|o| o.view)
            .map_err(|e| e.message)?;
        if v["working"] != true {
            return Ok(v);
        }
        assert!(v["note"].is_string(), "the model is told it goes on: {v}");
        Ok(self.wf.status().await.unwrap_or(v))
    }
}

#[test]
fn sources_are_placed_without_guessing() {
    use SourceKind::*;
    for (w, k) in [
        ("WhatsApp", Site),
        ("un vocal WhatsApp", Site),
        ("Telegram", Site),
        ("web.whatsapp.com", Site),
        ("https://exemple.fr", Site),
        // A page's link: a video or audio link, yt-dlp decides.
        ("https://media.example.org/watch?v=abc", Video),
        ("https://web.whatsapp.com/", Site),
        ("le site foobar", Site),
        ("mon micro", Mic),
        ("ma voix", Mic),
        ("un fichier", File),
        ("note.m4a", File),
        ("/Users/a/b.wav", File),
        ("YouTube", Video),
        ("une vidéo", Video),
        ("foobar", Unknown),
        ("Zorglub", Unknown),
    ] {
        assert_eq!(classify_source(cs_lang::Lang::French, w), k, "{w}");
    }
    assert_eq!(
        site_address("foobar.com").map(|u| u.to_string()),
        Some("https://foobar.com/".into())
    );
    assert!(site_address("foobar").is_none());
    assert!(site_address("je sais pas").is_none());
}

#[tokio::test]
async fn a_website_is_never_the_file_step() {
    let e = env();
    for args in [
        json!({"mode": "page"}),
        json!({"source": "un vocal WhatsApp", "mode": "file"}),
    ] {
        let r = e.start(args.clone()).await;
        assert!(
            r.as_ref().is_err_and(|m| m.contains("open_page")),
            "{args}: {r:?}"
        );
        assert!(e.wf.status().await.is_none());
    }
    // The microphone defaults straight to script mode and asks to confirm the proposed voice name.
    e.start(json!({"source": "mon micro"})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("details"));
}

#[tokio::test]
async fn an_unknown_source_is_asked_and_each_answer_routes() {
    // "c'est un fichier" said: the file mode, and the steps go on.
    let e = env();
    let v = e.start(json!({"source": "foobar"})).await.unwrap();
    assert_eq!(v["step"]["id"], "source", "{v}");
    assert_eq!(v["step"]["prompt"], "« foobar », c’est un site web ?");
    let out = e.wf.spoken("c'est un fichier").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["mode"], "file", "{s}");
    assert_ne!(s["step"]["id"], "source");
    // A video, by click.
    let e = env();
    e.start(json!({"source": "foobar"})).await.unwrap();
    e.click("answer", EventName::Select, json!("video")).await;
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["mode"], "video", "{s}");
    // A website: its address, then the app opens it; nothing else runs.
    let e = env();
    e.start(json!({"source": "foobar"})).await.unwrap();
    let out = e.wf.spoken("oui").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(e.step().await.as_deref(), Some("source-address"));
    e.click(
        "answer",
        EventName::Submit,
        json!({"text": "pas une adresse"}),
    )
    .await;
    assert_eq!(e.step().await.as_deref(), Some("source-address"));
    e.click("answer", EventName::Submit, json!({"text": "foobar.com"}))
        .await;
    assert!(e.wf.status().await.is_none(), "done");
    let done = e.host.done.lock().unwrap().clone();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].0, "clone_voice");
    assert_eq!(done[0].1["source"], "website");
    assert_eq!(done[0].1["open"], "https://foobar.com/");
    assert!(e.host.created.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_name_or_model_the_user_never_said_is_not_applied() {
    // The session of 2026-11-26: "Non je veux cloner depuis WhatsApp",
    // then the model gave a name and a model of its own.
    let e = env();
    e.wf.begin_turn_heard("Nova je veux cloner la voix de quelqu'un depuis WhatsApp.");
    e.wf.begin_turn_heard("Non je veux cloner depuis WhatsApp.");
    let v = e
        .start(json!({"mode": "script", "name": "Alice", "model": "omnivoice"}))
        .await
        .unwrap();
    assert!(
        v["dropped"]
            .as_str()
            .is_some_and(|d| d.contains("name") && d.contains("model")),
        "{v}"
    );
    let s = e.wf.status().await.unwrap();
    assert_ne!(s["values"]["name"], "Alice", "{s}");
    e.wf.cancel(None).await.unwrap();
    // Said by the user (accents and case aside): kept.
    let e = env();
    e.wf.begin_turn_heard("clone la voix d'Alice avec Omni Voice, en français");
    let v = e
        .start(json!({"mode": "script", "name": "alice", "model": "omnivoice"}))
        .await
        .unwrap();
    assert!(v.get("dropped").is_none(), "{v}");
    // Values relayed later are checked the same way.
    e.wf.begin_turn_heard("oui");
    let out =
        e.wf.answer_from_model(
            None,
            None,
            None,
            json!({"name": "Bertrand"}).as_object(),
            None,
        )
        .await
        .unwrap();
    assert!(
        out.view["dropped"]
            .as_str()
            .is_some_and(|d| d.contains("name"))
    );
    // Without reported requests (an outside agent, the tests above): no
    // check.
    assert!(said_by_user(
        cs_lang::Lang::French,
        &["je veux zonos".into()],
        "model",
        "zonos3-mini"
    ));
    assert!(said_by_user(
        cs_lang::Lang::French,
        &["qwen s'il te plaît".into()],
        "model",
        "qwen3-tts-audiocpp"
    ));
    assert!(!said_by_user(
        cs_lang::Lang::French,
        &["depuis whatsapp".into()],
        "model",
        "omnivoice"
    ));
}

/// "Je veux cloner la voix de Alice avec Omnivoice", then the page flow
/// (several requests), then `clone_voice` with the download: the name,
/// the model and the language are prefilled from the first request and
/// their steps are not shown; the consent still comes.
#[tokio::test]
async fn a_clone_request_prefills_the_workflow_started_later() {
    for said in [
        "Nova, je veux cloner la voix de Alice avec OmniVoice depuis WhatsApp",
        "je veux cloner la voix d'Alice avec Omni voice",
        "clone la voix de Alice avec ommnivoice",
    ] {
        let e = env();
        *e.host.recent.lock().unwrap() = Some("/tmp/Alice.ogg".into());
        e.wf.begin_turn_heard(said);
        e.wf.begin_turn_heard("c'est bon, je suis connecté");
        e.wf.begin_turn_heard("oui, le vocal de 17 secondes");
        let v = e.start(json!({"download": "last"})).await.unwrap();
        let s = e.wf.status().await.unwrap();
        assert_eq!(s["values"]["name"], "Alice", "{said}: {s}");
        assert_eq!(s["values"]["model"], "omnivoice", "{said}: {s}");
        let step = v["step"]["id"].as_str().unwrap().to_string();
        assert!(
            !["details", "model", "mode", "file"].contains(&step.as_str()),
            "{said}: shown {step}"
        );
        // Consumed: a later clone does not inherit it.
        e.wf.cancel(None).await.unwrap();
        e.wf.begin_turn_heard("je veux cloner une voix");
        e.start(json!({"mode": "script"})).await.unwrap();
        let s = e.wf.status().await.unwrap();
        assert_ne!(s["values"]["name"], "Alice", "{s}");
        e.wf.cancel(None).await.unwrap();
    }
}

#[tokio::test]
async fn a_correction_replaces_and_a_cancel_or_new_request_clears() {
    let e = env();
    e.wf.begin_turn_heard("clone la voix de Alice avec OmniVoice");
    e.wf.begin_turn_heard("non, appelle-la Alicia");
    e.start(json!({"mode": "free"})).await.unwrap();
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["name"], "Alicia", "{s}");
    e.wf.cancel(None).await.unwrap();
    // Cancelled before the workflow: nothing carried.
    e.wf.begin_turn_heard("clone la voix de Paul avec OmniVoice");
    e.wf.begin_turn_heard("annule");
    // After a cancel, a request that is not a clone request starts no
    // clone flow.
    assert!(e.start(json!({"mode": "free"})).await.is_err());
    e.wf.begin_turn_heard("je veux cloner une voix");
    e.start(json!({"mode": "free"})).await.unwrap();
    let s = e.wf.status().await.unwrap();
    assert_ne!(s["values"]["name"], "Paul", "{s}");
    e.wf.cancel(None).await.unwrap();
    // A request to send audio is not a clone request: the model cannot
    // turn it into a clone flow.
    e.wf.begin_turn_heard("envoie ces deux audios à Alice par WhatsApp");
    assert!(e.start(json!({"from_page": true})).await.is_err());
    // Not even while a clone task is still open, nor when a clone word only
    // describes the voice: the request's intent is read in code.
    e.wf.begin_turn_heard("je veux cloner une voix");
    e.wf.begin_turn_heard(
        "envoie ce fichier audio à Alice comme message vocal avec ma voix clonée",
    );
    let err = e.start(json!({"mode": "file"})).await.unwrap_err();
    assert!(err.contains("asks to send"), "{err}");
    e.wf.begin_turn_heard("envoie un vocal à Bob avec ma voix clonée");
    assert!(e.start(json!({"mode": "file"})).await.is_err());
    // A microphone source, prefilled the same way.
    e.wf.begin_turn_heard("clone ma voix avec le micro, appelle-la John, en anglais");
    e.start(json!({"mode": "free"})).await.unwrap();
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["name"], "John", "{s}");
    assert_eq!(s["values"]["language"], "en", "{s}");
}

fn q(speech: f64, snr: f32, clipped: f64, silent: f64) -> cs_engine::note_quality::NoteQuality {
    cs_engine::note_quality::NoteQuality {
        secs: speech + 1.0,
        speech_secs: speech,
        speech_dbfs: -18.0,
        snr_db: snr,
        clipped,
        silent,
    }
}

/// Three voice notes downloaded: a trusted choice with a player, the
/// facts and the recommended one; picks by click and by voice; one note:
/// no choice.
#[tokio::test]
async fn several_downloaded_notes_are_offered_with_their_facts() {
    let notes: Vec<std::path::PathBuf> = ["/tmp/n1.ogg", "/tmp/n2.ogg", "/tmp/n3.ogg"]
        .iter()
        .map(Into::into)
        .collect();
    let setup = || {
        let e = env();
        *e.host.recent_list.lock().unwrap() = notes.clone();
        *e.host.qualities.lock().unwrap() = vec![
            (notes[0].clone(), q(4.0, 30.0, 0.0, 0.1)),
            (notes[1].clone(), q(12.0, 28.0, 0.0, 0.1)),
            (notes[2].clone(), q(14.0, 12.0, 0.0, 0.1)),
        ];
        e
    };
    let e = setup();
    let v = e.start(json!({"downloads": "last:3"})).await.unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
    assert_eq!(
        v["step"]["prompt"],
        "J’ai trouvé trois vocaux. Lequel utiliser ?"
    );
    let scene = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(
        scene.contains("cand-2-play") && scene.contains("\"clip\":\"file-"),
        "{scene}"
    );
    assert!(scene.contains("bruit de fond"), "{scene}");
    // The 12 s clean note is recommended (enough speech, best SNR).
    let opts = &v["step"]["expects"]["options"];
    assert!(
        opts[1]["label"].as_str().unwrap().contains("recommandé"),
        "{opts}"
    );
    let out = e.wf.spoken("le recommandé").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_ne!(e.step().await.as_deref(), Some("candidates"));
    // "le troisième".
    let e = setup();
    e.start(json!({"downloads": "last:3"})).await.unwrap();
    e.wf.spoken("le troisième").await.unwrap();
    let probes = e.host.calls();
    assert_ne!(e.step().await.as_deref(), Some("candidates"), "{probes:?}");
    // By click; and a length said is ambiguous when all three last 42 s
    // (the fake's probe): nothing is picked.
    let e = setup();
    e.start(json!({"downloads": "last:3"})).await.unwrap();
    assert!(
        e.wf.spoken("celui de 42 secondes")
            .await
            .is_none_or(|o| o.view.get("invalid").is_some())
            || e.step().await.as_deref() == Some("candidates")
    );
    e.click("answer", EventName::Select, json!("cand-0")).await;
    assert_ne!(e.step().await.as_deref(), Some("candidates"));
    // One note: straight on.
    let e = env();
    *e.host.recent_list.lock().unwrap() = vec![notes[0].clone()];
    let v = e.start(json!({"downloads": "last:3"})).await.unwrap();
    assert_ne!(v["step"]["id"], "candidates", "{v}");
}

fn page_env(notes: &[&str]) -> Env {
    let e = env();
    // The messaging site is shown (the discussion opened on it).
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    let paths: Vec<std::path::PathBuf> = notes.iter().map(Into::into).collect();
    *e.host.page_notes.lock().unwrap() = paths.clone();
    *e.host.recent.lock().unwrap() = paths.first().cloned();
    *e.host.qualities.lock().unwrap() = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            (
                p.clone(),
                q(6.0 + 3.0 * i as f64, 20.0 + i as f32, 0.0, 0.1),
            )
        })
        .collect();
    e
}

#[tokio::test]
async fn noisy_page_note_offers_cleaning_and_confirms_name_before_consent() {
    for site in ["web.whatsapp.com", "discord.com"] {
        let e = page_env(&["/tmp/note.ogg"]);
        *e.host.shown_site.lock().unwrap() = Some(site.into());
        *e.host.qualities.lock().unwrap() = vec![("/tmp/note.ogg".into(), q(9.0, 10.0, 0.0, 0.1))];
        e.wf.start(
            "clone_voice",
            json!({"from_page": true, "name": "Alice", "language": "en", "model": "omnivoice"})
                .as_object()
                .unwrap(),
            Origin::Click,
        )
        .await
        .unwrap();
        assert_eq!(e.step().await.as_deref(), Some("range"));
        e.click("answer", EventName::Range, json!({"start":0.0, "end":10.0}))
            .await;
        e.click("use", EventName::Press, Value::Null).await;
        assert_eq!(e.step().await.as_deref(), Some("review"));
        let scene = serde_json::to_string(&e.stage.scene()).unwrap();
        // One noise proposal (the review step's): cleaning offered first, with
        // the measured warning.
        assert!(
            scene.contains(r#""id":"clean""#) && scene.contains(r#""tone":"warning""#),
            "{scene}"
        );
        assert!(!e.host.calls().iter().any(|c| c == "clean"));
        e.click("answer", EventName::Select, json!("clean")).await;
        assert_eq!(e.step().await.as_deref(), Some("version"));
        assert_eq!(e.host.calls().iter().filter(|c| *c == "clean").count(), 1);
        e.click("answer", EventName::Select, json!("cleaned")).await;
        assert_eq!(e.step().await.as_deref(), Some("transcript"));
        e.click(
            "answer",
            EventName::Submit,
            json!({"text":"Hello, this is a sample."}),
        )
        .await;
        assert_eq!(e.step().await.as_deref(), Some("details"));
        assert!(
            serde_json::to_string(&e.stage.scene())
                .unwrap()
                .contains("Alice")
        );
        let collected = e.host.calls().iter().filter(|c| *c == "collect").count();
        e.wf.spoken("un autre vocal").await.unwrap();
        assert_eq!(e.step().await.as_deref(), Some("details"));
        assert!(e.host.calls().iter().filter(|c| *c == "collect").count() > collected);
        e.wf.spoken("non, Bob").await.unwrap();
        assert_eq!(e.step().await.as_deref(), Some("details"));
        e.wf.spoken("oui").await.unwrap();
        assert_eq!(e.step().await.as_deref(), Some("consent"));
        assert!(
            serde_json::to_string(&e.stage.scene())
                .unwrap()
                .contains("Bob")
        );
        e.wf.spoken("oui").await;
        e.click("answer", EventName::Press, json!("confirm")).await;
        assert!(e.host.created.lock().unwrap().is_empty());
        assert_eq!(e.host.calls().iter().filter(|c| *c == "clean").count(), 1);
    }
}

#[tokio::test]
async fn note_noise_threshold_and_missing_cleaner_never_start_an_unavailable_clean() {
    for (snr, cleaner, offered) in [
        (14.9, true, true),
        (15.0, true, false),
        (10.0, false, false),
    ] {
        let e = env_cleaner(cleaner);
        *e.host.recent.lock().unwrap() = Some("/tmp/note.ogg".into());
        *e.host.qualities.lock().unwrap() = vec![("/tmp/note.ogg".into(), q(9.0, snr, 0.0, 0.1))];
        e.wf.start(
            "clone_voice",
            json!({"download":"last", "name":"Alice", "language":"en", "model":"omnivoice"})
                .as_object()
                .unwrap(),
            Origin::Click,
        )
        .await
        .unwrap();
        e.click("use", EventName::Press, Value::Null).await;
        assert_eq!(e.step().await.as_deref(), Some("review"));
        let v = e.wf.status().await.unwrap();
        let opts = v["step"]["expects"]["options"].as_array().unwrap();
        assert_eq!(opts.iter().any(|o| o["id"] == "clean"), cleaner);
        assert_eq!(opts[0]["id"] == "clean", offered);
        e.click("answer", EventName::Select, json!("continue"))
            .await;
        if snr < 15.0 {
            assert!(!e.host.calls().iter().any(|c| c == "clean"));
            assert_eq!(e.step().await.as_deref(), Some("transcript"));
        }
    }
}

/// `from_page`: the host picks and downloads up to three notes; the choice
/// step comes with their facts; the model only opened the discussion.
#[tokio::test]
async fn from_page_collects_up_to_three_and_offers_them() {
    let e = page_env(&["/tmp/p1.ogg", "/tmp/p2.ogg", "/tmp/p3.ogg", "/tmp/p4.ogg"]);
    let v = e
        .start(json!({"from_page": true, "source": "WhatsApp"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
    assert_eq!(v["step"]["expects"]["options"].as_array().unwrap().len(), 3);
    assert!(e.host.calls().iter().any(|c| c == "collect"));
    // None on the page: said, nothing started.
    let e = page_env(&[]);
    assert!(e.start(json!({"from_page": true})).await.is_err());
}

/// The old sequence (the model downloaded one note) still ends on the
/// choice when the page shows others.
#[tokio::test]
async fn one_download_with_others_on_the_page_still_offers_the_choice() {
    let e = page_env(&["/tmp/p1.ogg", "/tmp/p2.ogg"]);
    let v = e.start(json!({"download": "last"})).await.unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
}

/// "Utilise un autre vocal" at a later step goes back to the choice (the
/// note taken marked), and Back from the next step reaches it too.
#[tokio::test]
async fn another_note_is_always_reachable() {
    let e = page_env(&["/tmp/p1.ogg", "/tmp/p2.ogg", "/tmp/p3.ogg"]);
    e.wf.begin_turn_heard("clone la voix de Alice depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    e.click("answer", EventName::Select, json!("cand-1")).await;
    let after = e.step().await.unwrap();
    assert_ne!(after, "candidates");
    for said in [
        "Utilise un autre vocal.",
        "je ne veux pas de cet extrait",
        "another one",
    ] {
        let out = e.wf.spoken(said).await.unwrap();
        assert!(out.view.get("invalid").is_none(), "{said}: {:?}", out.view);
        assert_eq!(e.step().await.as_deref(), Some("candidates"), "{said}");
        let s = serde_json::to_string(&e.stage.scene()).unwrap();
        assert!(s.contains("déjà essayé"), "{s}");
        e.click("answer", EventName::Select, json!("cand-0")).await;
    }
    // Back from the next step: the choice again.
    e.click("back", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
    // Only one note at first: more are collected for "un autre vocal".
    let e = page_env(&["/tmp/p1.ogg"]);
    e.start(json!({"download": "last"})).await.unwrap();
    assert_ne!(e.step().await.as_deref(), Some("candidates"));
    *e.host.page_notes.lock().unwrap() = vec!["/tmp/p1.ogg".into(), "/tmp/p9.ogg".into()];
    let out = e.wf.spoken("un autre vocal").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
    // Nothing else on the page: said.
    let e = page_env(&["/tmp/p1.ogg"]);
    e.start(json!({"download": "last"})).await.unwrap();
    let out = e.wf.spoken("un autre vocal").await.unwrap();
    assert!(out.view.get("invalid").is_some(), "{:?}", out.view);
}

/// The model step reads the model's name as transcribed ("Zones trois
/// mini"), and the guard keeps a value the user said that way.
#[tokio::test]
async fn model_names_as_transcribed_at_the_model_step() {
    let e = env();
    *e.host.models.lock().unwrap() = vec![
        cs_engine::ModelInfo::new(cs_engine::ModelId::Omnivoice, true),
        cs_engine::ModelInfo::new(cs_engine::ModelId::Zonos3Mini, true),
    ];
    e.start(json!({"mode": "free", "name": "Alice", "language": "fr", "choose_model": true}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("model"));
    let out = e.wf.spoken("Zones trois mini.").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["model"], "zonos3-mini", "{s}");
    assert!(said_by_user(
        cs_lang::Lang::French,
        &["zones trois mini".into()],
        "model",
        "zonos3-mini"
    ));
    assert!(said_by_user(
        cs_lang::Lang::French,
        &["zonas trois".into()],
        "model",
        "zonos3-mini"
    ));
}

/// Three notes collected: all offered; one unreadable: two offered; all
/// unreadable or none received: an error saying which stage failed.
#[tokio::test]
async fn collected_notes_unreadable_or_missing_say_which_stage_failed() {
    let e = page_env(&["/tmp/p1.ogg", "/tmp/p2.ogg", "/tmp/p3.ogg"]);
    *e.host.unreadable.lock().unwrap() = vec!["/tmp/p2.ogg".into()];
    let v = e.start(json!({"from_page": true})).await.unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
    assert_eq!(v["step"]["expects"]["options"].as_array().unwrap().len(), 2);
    let e = page_env(&["/tmp/p1.ogg", "/tmp/p2.ogg"]);
    *e.host.unreadable.lock().unwrap() = vec!["/tmp/p1.ogg".into(), "/tmp/p2.ogg".into()];
    let r = e.start(json!({"from_page": true})).await;
    assert!(
        r.as_ref()
            .is_err_and(|m| m.contains("illisibles") && !m.contains("empty")),
        "{r:?}"
    );
    let e = page_env(&[]);
    let r = e.start(json!({"from_page": true})).await;
    assert!(r.is_err(), "{r:?}");
}

fn player_state(e: &Env, id: &str) -> Value {
    let n = e.stage.scene().unwrap().find(id).unwrap().clone();
    n.props.get("state").cloned().unwrap_or(json!("idle"))
}

/// The WhatsApp run of 2026-11-27: the three notes' players never showed
/// Stop (every host update of the step was refused: an unknown clip name)
/// and a 40 s note could not be heard (the 20 s cap of a selection). Each
/// plays whole now, follows its playback, and one plays at a time.
#[tokio::test]
async fn the_notes_players_follow_their_playback_one_at_a_time() {
    let e = page_env(&["/tmp/p1.ogg", "/tmp/p2.ogg", "/tmp/p3.ogg"]);
    *e.host.play_secs.lock().unwrap() = 1000.0;
    e.stage.set_reference_host(e.host.clone());
    let v = e.start(json!({"from_page": true})).await.unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
    let scene = e.stage.scene().unwrap();
    e.stage.check_host_scene(&scene).unwrap();
    // The fake's notes last 42 s: shown whole, not cut to a selection.
    let a = scene.find("cand-0-play").unwrap();
    assert_eq!(a.props["durationSecs"], json!(42.0), "{a:?}");
    e.click("cand-0-play", EventName::Play, json!("start"))
        .await;
    assert_eq!(player_state(&e, "cand-0-play"), "playing");
    let calls = e.host.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("play WholeFile") && c.contains("p1.ogg")),
        "{calls:?}"
    );
    e.click("cand-1-play", EventName::Play, json!("start"))
        .await;
    assert_eq!(player_state(&e, "cand-0-play"), "idle");
    assert_eq!(player_state(&e, "cand-1-play"), "playing");
    e.click("cand-1-play", EventName::Play, json!("stop")).await;
    assert_eq!(player_state(&e, "cand-1-play"), "idle");
    // Said: "écoute le premier", then the choice by ordinal and by
    // "le recommandé" still answer the step.
    e.wf.begin_turn_heard("écoute le premier");
    let out = e.wf.spoken("écoute le premier").await;
    assert!(
        out.as_ref().is_none_or(|o| o.view.get("invalid").is_none()),
        "{:?}",
        out.as_ref().map(|o| &o.view)
    );
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(player_state(&e, "cand-0-play"), "playing");
    assert!(
        e.stage.host_rejections().is_empty(),
        "{:?}",
        e.stage.host_rejections()
    );
    let out = e.wf.spoken("le deuxième").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_ne!(e.step().await.as_deref(), Some("candidates"));
    assert!(e.stage.host_rejections().is_empty());
}

fn chat_env() -> Env {
    let e = page_env(&["/tmp/c1.ogg", "/tmp/c2.ogg", "/tmp/c3.ogg"]);
    *e.host.chats.lock().unwrap() = Some(vec![
        "Alice".into(),
        "Bertrand Martin".into(),
        "Claire Petit".into(),
        "Claire Dupont".into(),
    ]);
    e
}

/// A clone from a page whose request names nobody, after an attempt that
/// named Alice: the app asks which discussion (the page's offered), opens
/// nothing meanwhile, and a model's stale name is refused.
#[tokio::test]
async fn a_request_naming_nobody_asks_who_even_after_one_that_named_someone() {
    let e = chat_env();
    e.wf.begin_turn_heard("clone la voix d'Alice depuis WhatsApp");
    // Abandoned without a cancel; a new request names nobody.
    e.wf.begin_turn_heard("je veux cloner une voix depuis WhatsApp");
    assert!(e.wf.may_open_on_page("Alice").is_err());
    let v = e
        .start(json!({"from_page": true, "name": "Alice"}))
        .await
        .unwrap();
    assert_eq!(v["step"]["id"], "discussion", "{v}");
    assert!(
        v["dropped"].as_str().is_some_and(|d| d.contains("name")),
        "the old name is not applied: {v}"
    );
    assert!(e.host.opened.lock().unwrap().is_empty());
    assert!(!e.host.calls().iter().any(|c| c == "collect"));
    let scene = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(
        scene.contains("act-row-1") && scene.contains("Bertrand Martin"),
        "{scene}"
    );
    e.stage.check_host_scene(&e.stage.scene().unwrap()).unwrap();
    // Two match "Claire" (no row is named exactly so): the step stays
    // with them.
    let out = e.wf.spoken("Claire").await.unwrap();
    assert!(out.view.get("invalid").is_some(), "{:?}", out.view);
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
    // Nobody of that name: said, the step stays.
    let out = e.wf.spoken("Zoé").await.unwrap();
    assert!(out.view.get("invalid").is_some(), "{:?}", out.view);
    // A name as speech to text spells it: opened, then the choice.
    let out = e.wf.spoken("Bertran Martin.").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(
        e.host.opened.lock().unwrap().as_slice(),
        ["Bertrand Martin"]
    );
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
    // The task's words are the request's only.
    let s = e.wf.status().await.unwrap();
    assert_ne!(s["values"]["name"], "Alice", "{s}");
}

/// A discussion pressed on the step opens it the same way.
#[tokio::test]
async fn a_discussion_pressed_opens_it() {
    let e = chat_env();
    e.wf.begin_turn_heard("clone une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    e.click("act-row-0", EventName::Press, json!(null)).await;
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["Alice"]);
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
}

/// The run of 2026-11-28: the discussion opened, no note found, the same
/// line said for each remark heard after, each searched as a name. Now the
/// search says why (here: nothing shown; then all too short), offers to
/// look further up or another discussion, and a remark heard that names
/// no discussion is said once, without repeating it.
#[tokio::test]
async fn no_note_found_says_why_and_offers_a_way_forward() {
    use cs_server::workflows::NotesOutcome;
    let e = chat_env();
    e.host.page_notes.lock().unwrap().clear();
    e.wf.begin_turn_heard("clone une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    e.click("act-row-0", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(s.contains("Aucun message vocal n’est affiché"), "{s}");
    assert!(
        s.contains("act-notes-up") && s.contains("act-who-other") && s.contains("act-who-opened"),
        "{s}"
    );
    assert!(e.host.calls().iter().any(|c| c == "collect"));
    // Further up: the search goes on from there; all too short this time.
    *e.host.notes_outcome.lock().unwrap() = Some(NotesOutcome::TooShort {
        lengths: vec![2.0, 1.0],
        screens: 3,
        at_top: true,
    });
    e.click("act-notes-up", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
    assert!(e.host.calls().iter().any(|c| c == "collect further up"));
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(s.contains("trop courts") && s.contains("2 s, 1 s"), "{s}");
    assert!(!s.contains("act-notes-up"), "the start was reached: {s}");
    // A remark heard: no discussion of that name, said once, not quoted.
    let out = e.wf.spoken("ah mince").await.unwrap();
    assert!(out.view.get("invalid").is_some(), "{:?}", out.view);
    assert!(
        out.say.as_deref().is_some_and(|t| !t.contains("mince")),
        "{:?}",
        out.say
    );
    let out = e.wf.spoken("bon").await.unwrap();
    assert!(
        out.view.get("invalid").is_none(),
        "said once: {:?}",
        out.view
    );
    assert!(out.say.is_none(), "{:?}", out.say);
    // A sentence is not a name: not searched on the page.
    let before = e.host.calls().len();
    let out =
        e.wf.spoken("mais il y a pourtant des vocaux dans cette discussion")
            .await;
    assert!(out.is_none(), "{:?}", out.map(|o| o.view));
    assert_eq!(e.host.calls().len(), before);
    // Another discussion: the step asks again, the rows offered.
    e.click("act-who-other", EventName::Press, json!(null))
        .await;
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(!s.contains("trop courts") && s.contains("act-row-1"), "{s}");
    // Opened with notes now: the choice.
    *e.host.page_notes.lock().unwrap() = vec!["/tmp/c1.ogg".into(), "/tmp/c2.ogg".into()];
    e.click("act-row-1", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
}

/// A name in the request: nothing asked, the host opens it (and the model
/// may open it too, loosely as heard); another name is refused.
#[tokio::test]
async fn a_request_with_a_name_is_not_asked_who() {
    let e = chat_env();
    e.wf.begin_turn_heard("clone la voix de Bertrand depuis WhatsApp");
    assert!(e.wf.may_open_on_page("Bertrand").is_ok());
    assert!(e.wf.may_open_on_page("Bertran").is_ok());
    assert!(e.wf.may_open_on_page("Alice").is_err());
    let v = e.start(json!({"from_page": true})).await.unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
    assert_eq!(
        e.host.opened.lock().unwrap().as_slice(),
        ["Bertrand Martin"]
    );
    // Outside a clone request: no rule (a voice message to Alice).
    let e = chat_env();
    e.wf.begin_turn_heard("envoie un vocal à Alice");
    assert!(e.wf.may_open_on_page("Alice").is_ok());
}

/// A new clone request replaces the one before, even abandoned midway:
/// its clone_voice on screen ends and its values are not reused; the
/// language, like the name and the model, must be said in this task.
#[tokio::test]
async fn a_new_clone_request_starts_afresh() {
    let e = env();
    e.wf.begin_turn_heard("clone la voix de Paul avec OmniVoice en anglais");
    e.start(json!({"mode": "free"})).await.unwrap();
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["name"], "Paul", "{s}");
    // Abandoned (no cancel): a new request.
    e.wf.begin_turn_heard("je veux cloner une autre voix");
    let v = e
        .start(json!({"mode": "free", "name": "Paul", "language": "en"}))
        .await
        .unwrap();
    assert!(v.get("already_running").is_none(), "{v}");
    let s = e.wf.status().await.unwrap();
    assert_ne!(s["values"]["name"], "Paul", "{s}");
    assert!(
        v["dropped"]
            .as_str()
            .is_some_and(|d| d.contains("name") && d.contains("language")),
        "{v}"
    );
    // The same request going on: the running one is kept.
    e.wf.begin_turn_heard("en français");
    let v = e.start(json!({"language": "fr"})).await.unwrap();
    assert_eq!(v["already_running"], true, "{v}");
}

/// The run of 2026-11-27 on the real page: the row found, its click
/// refused (a dialog over the page). The step stays with one line and a
/// way forward: try again, or open it on the page and continue.
#[tokio::test]
async fn a_discussion_that_does_not_open_stays_with_why_and_a_way_forward() {
    use cs_server::workflows::{Blocked, Discussion};
    let e = chat_env();
    e.wf.begin_turn_heard("clone une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    *e.host.open_fails.lock().unwrap() = vec![
        Discussion::Failed("target_obscured".into()),
        Discussion::Blocked(Blocked {
            title: "Ouvert dans une autre fenêtre".into(),
            text: "Utiliser ici ?".into(),
        }),
    ];
    e.click("act-row-1", EventName::Press, json!(null)).await;
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(
        s.contains("n’a pas pu être ouverte") && s.contains("act-who-retry"),
        "{s}"
    );
    e.click("act-who-retry", EventName::Press, json!(null))
        .await;
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(s.contains("Utiliser ici"), "the dialog's words: {s}");
    // Try again once the user answered it: the same row opens.
    e.click("act-who-retry", EventName::Press, json!(null))
        .await;
    assert_eq!(
        e.host.opened.lock().unwrap().as_slice(),
        ["Bertrand Martin"]
    );
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
    // "Je l'ouvre moi-même": the page in front, then "c'est ouvert".
    let e = chat_env();
    e.wf.begin_turn_heard("clone une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    e.click("act-who-page", EventName::Press, json!(null)).await;
    assert_eq!(*e.host.page_shown_to_user.lock().unwrap(), 1);
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
    e.click("act-who-opened", EventName::Press, json!(null))
        .await;
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
    assert!(e.host.opened.lock().unwrap().is_empty());
}

/// The run of 2026-11-27: "which discussion" asked two seconds after the
/// navigation, on a page still loading. Now nothing is asked or opened
/// before the page is ready: loading, then the user signing in (said once,
/// shown on the waiting step), then the question.
#[tokio::test]
async fn nothing_is_asked_before_the_page_is_ready() {
    use cs_server::workflows::PageReadiness as R;
    let e = chat_env();
    *e.host.readiness.lock().unwrap() =
        vec![R::Loading, R::SignIn, R::SignIn, R::Loading, R::Ready];
    e.wf.begin_turn_heard("je veux cloner une voix depuis WhatsApp");
    let v = e.start(json!({"from_page": true})).await.unwrap();
    assert_eq!(v["step"]["id"], "discussion", "{v}");
    let calls = e.host.calls();
    let polls = calls.iter().filter(|c| *c == "readiness").count();
    assert!(polls >= 5, "{calls:?}");
    assert!(e.host.opened.lock().unwrap().is_empty());
    let said = e.host.said.lock().unwrap().clone();
    assert_eq!(
        said.iter().filter(|s| s.contains("Connectez-vous")).count(),
        1,
        "{said:?}"
    );
    // The first screen: the question, the discussions, one discreet way to
    // open it oneself; no retry before a failure.
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(s.contains("De quelle discussion"), "{s}");
    assert!(s.contains("Je préfère l’ouvrir moi-même"), "{s}");
    assert!(
        !s.contains("act-who-retry") && !s.contains("act-who-opened"),
        "{s}"
    );
    // A dialog that asks: the question comes with what it says.
    let e = chat_env();
    *e.host.readiness.lock().unwrap() = vec![
        R::Loading,
        R::Blocked(cs_server::workflows::Blocked {
            title: "Utiliser ici ?".into(),
            text: String::new(),
        }),
    ];
    e.wf.begin_turn_heard("je veux cloner une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    let s = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(
        s.contains("Utiliser ici") && s.contains("act-who-retry"),
        "{s}"
    );
    // A name in the request: opened once ready, then the notes.
    let e = chat_env();
    *e.host.readiness.lock().unwrap() = vec![R::Loading, R::Ready];
    e.wf.begin_turn_heard("clone la voix d'Alice depuis WhatsApp");
    let v = e.start(json!({"from_page": true})).await.unwrap();
    assert_eq!(v["step"]["id"], "candidates", "{v}");
    assert_eq!(e.host.opened.lock().unwrap().as_slice(), ["Alice"]);
}

/// The page's life follows its task: every step says whether it acts on the
/// page; the task's end, its cancel and a new request are told to the host.
#[tokio::test]
async fn the_host_learns_what_each_step_does_with_the_page() {
    let e = chat_env();
    e.wf.begin_turn_heard("je veux cloner une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    let uses = e.host.page_uses.lock().unwrap().clone();
    assert!(
        uses.iter().any(|u| matches!(u, Some((Some(_), true)))),
        "the waiting and question steps act on the page: {uses:?}"
    );
    // The notes downloaded and one chosen: the next steps no longer need
    // the page (the host closes the task's page then).
    e.click("act-row-1", EventName::Press, json!(null)).await;
    e.click("answer", EventName::Select, json!("cand-0")).await;
    let last = e.host.page_uses.lock().unwrap().last().cloned().flatten();
    assert!(matches!(last, Some((Some(_), false))), "{last:?}");
    // Cancelled: the workflow is over and its task ends.
    e.wf.cancel(None).await.unwrap();
    assert_eq!(e.host.page_uses.lock().unwrap().last(), Some(&None));
    let changes = e.host.task_changes.lock().unwrap().clone();
    assert!(matches!(changes.last(), Some((_, None))), "{changes:?}");

    // A clone from a file while a page is open: its steps do not use it.
    let e = chat_env();
    e.wf.begin_turn_heard("je veux cloner à partir d'un fichier");
    e.start(json!({"mode": "file"})).await.unwrap();
    let uses = e.host.page_uses.lock().unwrap().clone();
    assert!(
        !uses.is_empty() && uses.iter().all(|u| matches!(u, Some((_, false)))),
        "{uses:?}"
    );

    // A new clone request replaces the task; a plain "annule" ends it.
    let e = chat_env();
    e.wf.begin_turn_heard("clone la voix d'Alice depuis WhatsApp");
    e.wf.begin_turn_heard("je veux cloner à partir d'un fichier");
    let changes = e.host.task_changes.lock().unwrap().clone();
    assert!(matches!(changes.as_slice(), [(_, Some(_))]), "{changes:?}");
    e.wf.begin_turn_heard("annule");
    let changes = e.host.task_changes.lock().unwrap().clone();
    assert!(matches!(changes.last(), Some((_, None))), "{changes:?}");
    assert!(e.wf.current_task().is_none());

    // "Annule tout": the workflow, the task and the request, at once.
    let e = chat_env();
    e.wf.begin_turn_heard("je veux cloner une voix depuis WhatsApp");
    e.start(json!({"from_page": true})).await.unwrap();
    e.wf.cancel_everything().await;
    assert!(e.wf.status().await.is_none());
    assert!(e.wf.current_task().is_none());
    assert_eq!(e.host.page_uses.lock().unwrap().last(), Some(&None));
}

/// The three voice models of a fresh installation, all installed.
fn three_models(e: &Env) {
    let pocket: cs_engine::ModelId = "pocket-tts".parse().unwrap();
    *e.host.models.lock().unwrap() = vec![
        cs_engine::ModelInfo::new(cs_engine::ModelId::Zonos3Mini, true),
        cs_engine::ModelInfo::new(cs_engine::ModelId::Omnivoice, true),
        cs_engine::ModelInfo::new(pocket, true),
    ];
}

async fn at_model_step(e: &Env) {
    e.wf.begin_turn_heard("je veux cloner une voix en français");
    e.start(json!({"mode": "script", "name": "Voix", "language": "fr", "choose_model": true}))
        .await
        .unwrap();
    assert_eq!(e.step().await.as_deref(), Some("model"));
}

/// The model step reads a model's name as speech to text spells it, in
/// code (no model call): misspelt, clipped, split, spelt out, with words
/// around it, by its position.
#[tokio::test]
async fn the_model_step_reads_names_as_heard() {
    for (said, want) in [
        ("poquette tts", "pocket-tts"),
        ("pocket t t s", "pocket-tts"),
        ("pockets", "pocket-tts"),
        ("avec Pocket", "pocket-tts"),
        ("Pocket s'il vous plaît", "pocket-tts"),
        ("with Pocket please", "pocket-tts"),
        ("zonos", "zonos3-mini"),
        ("zonosse", "zonos3-mini"),
        ("zone os", "zonos3-mini"),
        ("omni voice", "omnivoice"),
        ("nivoice", "omnivoice"),
    ] {
        let e = env();
        three_models(&e);
        at_model_step(&e).await;
        let out = e.wf.spoken(said).await;
        assert!(out.is_some(), "{said}: not read in code");
        let s = e.wf.status().await.unwrap();
        assert_eq!(s["values"]["model"], want, "{said}: {s}");
        assert_ne!(e.step().await.as_deref(), Some("model"), "{said}");
    }
    // By position, in the order shown (the selectable options).
    for said in ["le deuxième", "the second one"] {
        let e = env();
        three_models(&e);
        at_model_step(&e).await;
        let s = e.wf.status().await.unwrap();
        let second = s["step"]["expects"]["options"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["disabled"].is_null() || o["disabled"] == false)
            .nth(1)
            .unwrap()["id"]
            .clone();
        assert!(e.wf.spoken(said).await.is_some(), "{said}");
        let s = e.wf.status().await.unwrap();
        assert_eq!(s["values"]["model"], second, "{said}: {s}");
    }
}

/// A model's name the user said loosely and the brain relays is applied;
/// one nobody said is dropped, with the hint said once and never the same
/// question again.
#[tokio::test]
async fn a_relayed_model_said_loosely_is_kept_an_invented_one_is_hinted_once() {
    let e = env();
    three_models(&e);
    at_model_step(&e).await;
    e.wf.begin_turn_heard("poquette tétéesse");
    let v =
        e.wf.answer_from_model(
            None,
            None,
            None,
            json!({"model": "pocket-tts"}).as_object(),
            None,
        )
        .await
        .unwrap()
        .view;
    assert!(v.get("dropped").is_none(), "{v}");
    let s = e.wf.status().await.unwrap();
    assert_eq!(s["values"]["model"], "pocket-tts", "{s}");

    let e = env();
    three_models(&e);
    at_model_step(&e).await;
    e.wf.begin_turn_heard("euh je sais pas");
    let hint = "Je n’ai pas compris lequel";
    let v =
        e.wf.answer_from_model(
            None,
            None,
            None,
            json!({"model": "pocket-tts"}).as_object(),
            None,
        )
        .await
        .unwrap()
        .view;
    assert!(
        v["dropped"].as_str().is_some_and(|d| d.contains("model")),
        "{v}"
    );
    assert!(
        v["say_now"].as_str().is_some_and(|s| s.contains(hint)),
        "{v}"
    );
    assert_eq!(e.step().await.as_deref(), Some("model"));
    // Again in the same state: nothing more is said (no loop).
    e.wf.begin_turn_heard("euh");
    let v =
        e.wf.answer_from_model(
            None,
            None,
            None,
            json!({"model": "pocket-tts"}).as_object(),
            None,
        )
        .await
        .unwrap()
        .view;
    assert!(v.get("say_now").is_none(), "{v}");
    assert!(said_by_user(
        cs_lang::Lang::French,
        &["poquette tts".into()],
        "model",
        "pocket-tts"
    ));
    assert!(!said_by_user(
        cs_lang::Lang::French,
        &["euh je sais pas".into()],
        "model",
        "pocket-tts"
    ));
}

/// Three audio files chosen long before, for something else.
fn stale_selection(e: &Env) {
    use cs_server::workflows::selection::{Item, Kind, Selection};
    let items = (1..=3)
        .map(|i| Item {
            path: format!("/tmp/old{i}.ogg").into(),
            name: format!("old{i}.ogg"),
            kind: Kind::Audio,
            size: Some(1),
            duration: None,
        })
        .collect();
    e.stage.set_selection(Some(Selection::new(items)));
}

fn env_in(locale: &str) -> Env {
    let stage = Stage::new(locale);
    let host = Arc::new(FakeHost::default());
    let wf = Workflows::with(
        stage.clone(),
        host.clone(),
        vec![Arc::new(cs_server::workflows::clone_voice::Def)],
        Duration::from_secs(600),
    );
    Env { stage, host, wf }
}

/// A messaging site shown, Bob's discussion open, files chosen long ago:
/// "clone the voice of Alice" is no request about those files (the spoken
/// entry point does not claim it), and the clone opens Alice's discussion
/// and collects her notes; the files are never taken.
#[tokio::test]
async fn a_person_named_on_a_messaging_site_takes_the_page_not_a_stale_selection() {
    use cs_server::workflows::open_files::selection_request;
    for (locale, lang, said) in [
        (
            "fr",
            cs_lang::Lang::French,
            "je veux cloner la voix d'Alice",
        ),
        ("fr", cs_lang::Lang::French, "clone la voix d'Alice"),
        (
            "en",
            cs_lang::Lang::English,
            "I want to clone the voice of Alice",
        ),
    ] {
        let e = env_in(locale);
        let paths: Vec<std::path::PathBuf> = ["/tmp/c1.ogg", "/tmp/c2.ogg"]
            .iter()
            .map(Into::into)
            .collect();
        *e.host.page_notes.lock().unwrap() = paths.clone();
        *e.host.qualities.lock().unwrap() = paths
            .iter()
            .map(|p| (p.clone(), q(8.0, 20.0, 0.0, 0.1)))
            .collect();
        *e.host.chats.lock().unwrap() = Some(vec!["Alice".into(), "Bob".into()]);
        *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
        *e.host.open_chat.lock().unwrap() = Some("Bob".into());
        stale_selection(&e);
        let sel = e.stage.selection().unwrap();
        assert!(selection_request(lang, said, &sel).is_none(), "{said}");
        e.wf.begin_turn_heard(said);
        e.start(json!({})).await.unwrap();
        for _ in 0..40 {
            if e.step().await.as_deref() == Some("candidates") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(e.host.asked.lock().unwrap().as_slice(), ["Alice"], "{said}");
        assert_eq!(e.step().await.as_deref(), Some("candidates"), "{said}");
        let s = e.wf.status().await.unwrap();
        assert!(
            s["values"]["path"].is_null() || s["values"]["path"] == "",
            "{s}"
        );
        assert!(
            e.stage.selection().is_some(),
            "the selection is kept, unused"
        );
    }
}

/// Words that refer to the chosen files take them; a request that refers
/// to none does not, even from a model passing `selection: true`.
#[tokio::test]
async fn only_words_that_refer_to_them_take_the_chosen_files() {
    use cs_server::workflows::open_files::{
        SelectionRequest, refers_to_selection, selection_request,
    };
    let e = env();
    stale_selection(&e);
    let sel = e.stage.selection().unwrap();
    for (lang, said) in [
        (cs_lang::Lang::French, "clone ce fichier"),
        (cs_lang::Lang::French, "clone la voix de ces fichiers"),
        (cs_lang::Lang::French, "clone-le"),
        (cs_lang::Lang::French, "je veux le cloner"),
        (cs_lang::Lang::English, "clone the voice from these files"),
        (cs_lang::Lang::English, "clone it"),
    ] {
        assert!(refers_to_selection(lang, said), "{said}");
        match selection_request(lang, said, &sel) {
            Some(SelectionRequest::Start("clone_voice", a)) => {
                assert_eq!(a["selection"], true, "{said}");
            }
            other => panic!("{said}: {other:?}"),
        }
    }
    for (lang, said) in [
        (cs_lang::Lang::French, "je veux cloner une voix"),
        (cs_lang::Lang::French, "je veux cloner la voix d'Alice"),
        (cs_lang::Lang::French, "clone la voix depuis la discussion"),
        (cs_lang::Lang::English, "I want to clone a voice"),
        (cs_lang::Lang::English, "clone the voice of Alice"),
    ] {
        assert!(!refers_to_selection(lang, said), "{said}");
        assert!(selection_request(lang, said, &sel).is_none(), "{said}");
    }
    // No page: the bare request asks the source; a model's `selection`
    // for it is not applied.
    e.wf.begin_turn_heard("je veux cloner une voix");
    e.start(json!({"selection": true})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("mode"));
    assert!(e.host.calls().iter().all(|c| !c.contains("old1")));
}

/// Nobody named, a discussion open on the site shown: the sources offer it,
/// and choosing it collects that discussion's notes.
#[tokio::test]
async fn the_open_discussion_is_offered_among_the_sources() {
    let e = page_env(&["/tmp/c1.ogg", "/tmp/c2.ogg"]);
    *e.host.chats.lock().unwrap() = Some(vec!["Alice".into(), "Bob".into()]);
    *e.host.shown_site.lock().unwrap() = Some("web.whatsapp.com".into());
    *e.host.open_chat.lock().unwrap() = Some("Bob".into());
    stale_selection(&e);
    e.wf.begin_turn_heard("je veux cloner une voix");
    e.start(json!({})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("mode"));
    let scene = serde_json::to_string(&e.stage.scene()).unwrap();
    assert!(scene.contains("Depuis la discussion ouverte"), "{scene}");
    e.click("answer", EventName::Select, json!("page")).await;
    for _ in 0..40 {
        if e.step().await.as_deref() == Some("candidates") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(e.step().await.as_deref(), Some("candidates"));
}

/// The messaging site named as where the voice comes from, no page shown
/// (or another site shown): the workflow opens it itself, waits for it,
/// opens the person's discussion and offers its notes; nobody asked which
/// discussion when a person was named.
#[tokio::test]
async fn a_messaging_site_named_and_not_shown_is_opened_by_the_workflow() {
    for (locale, said, other_site) in [
        ("fr", "je veux cloner la voix d'Alice dans WhatsApp", None),
        ("fr", "clone la voix d'Alice depuis WhatsApp", None),
        ("en", "clone Alice's voice from WhatsApp", None),
        (
            "fr",
            "sur WhatsApp, clone la voix d'Alice",
            Some("example.org"),
        ),
    ] {
        let e = env_in(locale);
        let paths: Vec<std::path::PathBuf> = ["/tmp/s1.ogg", "/tmp/s2.ogg", "/tmp/s3.ogg"]
            .iter()
            .map(Into::into)
            .collect();
        *e.host.page_notes.lock().unwrap() = paths.clone();
        *e.host.qualities.lock().unwrap() = paths
            .iter()
            .map(|p| (p.clone(), q(8.0, 20.0, 0.0, 0.1)))
            .collect();
        *e.host.shown_site.lock().unwrap() = other_site.map(String::from);
        // The site lists its discussions once opened (no page before).
        *e.host.site_chats.lock().unwrap() = Some(vec!["Alice".into(), "Bob".into()]);
        e.wf.begin_turn_heard(said);
        e.start(json!({})).await.unwrap();
        for _ in 0..60 {
            if e.step().await.as_deref() == Some("candidates") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            e.host
                .calls()
                .iter()
                .any(|c| c == "open_site web.whatsapp.com"),
            "{said}: {:?}",
            e.host.calls()
        );
        assert_eq!(e.host.asked.lock().unwrap().as_slice(), ["Alice"], "{said}");
        assert_eq!(e.step().await.as_deref(), Some("candidates"), "{said}");
        let s = e.wf.status().await.unwrap();
        assert_eq!(s["values"]["name"], "Alice", "{said}: {s}");
    }
}

/// The same with nobody named: the site opened, then the discussion asked.
#[tokio::test]
async fn a_messaging_site_named_alone_asks_whose_discussion_once_opened() {
    let e = env_in("fr");
    *e.host.site_chats.lock().unwrap() = Some(vec!["Alice".into(), "Bob".into()]);
    e.wf.begin_turn_heard("je veux cloner une voix depuis WhatsApp");
    e.start(json!({})).await.unwrap();
    for _ in 0..60 {
        if e.step().await.as_deref() == Some("discussion") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        e.host
            .calls()
            .iter()
            .any(|c| c == "open_site web.whatsapp.com")
    );
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
}

/// A model's start with the site as `source` (no longer refused), and the
/// site as `site` with a person: the workflow opens it. A site no
/// descriptor describes is still refused (the model opens it itself); an
/// unknown word is asked; YouTube, a file and the microphone are
/// unchanged.
#[tokio::test]
async fn sources_other_than_a_known_messaging_site_keep_their_way() {
    let e = env();
    e.start(json!({"source": "WhatsApp"})).await.unwrap();
    assert!(
        e.host
            .calls()
            .iter()
            .any(|c| c == "open_site web.whatsapp.com")
    );
    e.wf.cancel(None).await.unwrap();

    let e = env();
    let r = e.start(json!({"source": "Telegram"})).await;
    assert!(r.is_err_and(|m| m.contains("open_page")));
    assert!(e.wf.status().await.is_none());
    assert!(!e.host.calls().iter().any(|c| c.starts_with("open_site")));

    let e = env();
    e.start(json!({"source": "foobar"})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("source"));

    for args in [
        json!({"source": "YouTube"}),
        json!({"source": "un fichier"}),
        json!({"source": "mon micro"}),
    ] {
        let e = env();
        e.start(args.clone()).await.unwrap();
        let step = e.step().await.unwrap_or_default();
        assert!(
            !["page-wait", "discussion", "candidates", "source"].contains(&step.as_str()),
            "{args}: {step}"
        );
        let s = e.wf.status().await.unwrap();
        assert_ne!(s["values"]["mode"], "page", "{args}");
        assert!(!e.host.calls().iter().any(|c| c.starts_with("open_site")));
    }
}

/// The mode step offers the messaging sites (descriptors); choosing one
/// opens it and asks whose discussion.
#[tokio::test]
async fn a_messaging_site_chosen_on_the_mode_step_is_opened() {
    let e = env();
    *e.host.site_chats.lock().unwrap() = Some(vec!["Alice".into()]);
    e.start(json!({})).await.unwrap();
    assert_eq!(e.step().await.as_deref(), Some("mode"));
    let s = e.wf.status().await.unwrap();
    let opts = s["step"]["expects"]["options"].as_array().unwrap().clone();
    let site = opts
        .iter()
        .find(|o| o["id"].as_str().is_some_and(|i| i.starts_with("site-")))
        .expect("a site option");
    e.click("answer", EventName::Select, site["id"].clone())
        .await;
    for _ in 0..60 {
        if e.step().await.as_deref() == Some("discussion") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        e.host
            .calls()
            .iter()
            .any(|c| c == "open_site web.whatsapp.com")
    );
    assert_eq!(e.step().await.as_deref(), Some("discussion"));
}
