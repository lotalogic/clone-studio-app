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

//! `voice_for_language`: asked once in the language spoken; each answer by
//! click or in code; a cancel counts as "later".

use cs_server::stage::Stage;
use cs_server::stage::protocol::{ClientMsg, EventName};
use cs_server::workflows::fake::FakeHost;
use cs_server::workflows::voice_language::{Def, FakeLanguages, LangAnswer, texts};
use cs_server::workflows::{Origin, Workflows};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

fn env() -> (Arc<Stage>, Arc<FakeLanguages>, Arc<Workflows>) {
    let stage = Stage::new("fr");
    let host = Arc::new(FakeLanguages::default());
    let wf = Workflows::with(
        stage.clone(),
        Arc::new(FakeHost::default()),
        vec![Arc::new(Def { host: host.clone() })],
        Duration::from_secs(600),
    );
    (stage, host, wf)
}

async fn start(wf: &Workflows, lang: &str) -> Value {
    wf.start(
        "voice_for_language",
        json!({"lang": lang, "voice": "Emma", "main": "Nova"})
            .as_object()
            .unwrap(),
        Origin::Click,
    )
    .await
    .unwrap()
    .view
}

#[tokio::test]
async fn asked_in_the_language_spoken_and_answered_in_code() {
    let (stage, host, wf) = env();
    let v = start(&wf, "en").await;
    stage.check_host_scene(&stage.scene().unwrap()).unwrap();
    assert_eq!(
        v["step"]["prompt"],
        "Do you want me to use a voice of this language, Emma, when I speak it?"
    );
    let out = wf.spoken("yes please").await.unwrap();
    assert!(out.view.get("invalid").is_none(), "{:?}", out.view);
    assert_eq!(
        host.answers.lock().unwrap().as_slice(),
        [("en".to_string(), LangAnswer::Use)]
    );
    // Keep, by click; later by voice; listen stays on the step.
    let v = start(&wf, "de").await;
    assert!(
        v["step"]["prompt"]
            .as_str()
            .unwrap()
            .starts_with("Soll ich Deutsch")
    );
    wf.spoken("écoute").await.unwrap();
    assert_eq!(*host.listened.lock().unwrap(), 1);
    assert!(wf.status().await.is_some());
    stage.on_client(ClientMsg::Event {
        rev: stage.rev(),
        id: "answer".into(),
        name: EventName::Select,
        value: Some(json!("keep")),
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    start(&wf, "es").await;
    wf.spoken("plus tard").await.unwrap();
    // Cancelled: later.
    start(&wf, "it").await;
    wf.cancel(None).await.unwrap();
    let a = host.answers.lock().unwrap().clone();
    assert_eq!(
        a[1..],
        [
            ("de".to_string(), LangAnswer::Keep),
            ("es".to_string(), LangAnswer::Later),
            ("it".to_string(), LangAnswer::Later)
        ]
    );
    assert!(texts("fr", "Léa", "Nova")[0].starts_with("Voulez-vous que je parle français"));
}
