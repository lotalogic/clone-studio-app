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

//! The developer driver end to end (debug builds only): `POST
//! /stage/dev/heard` on a real stage server reaches a host that reads the
//! text as the app does after transcription (here: the interpreter with a
//! fake backend over the real workflow engine), and `GET /stage/dev/state`
//! then shows the workflow started, its step and what the user sees.
#![cfg(debug_assertions)]

use cs_agent::interpreter::DEFAULT_DEADLINE;
use cs_agent::interpreter::exec::{HostFacts, context, handle};
use cs_agent::interpreter::fake::FakeBackend;
use cs_server::TokenCell;
use cs_server::stage::dev::DevHost;
use cs_server::stage::{Framing, Stage, StaticFiles};
use cs_server::workflows::Workflows;
use cs_server::workflows::fake::FakeHost;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const TOKEN: &str = "dev-driver-test-token-0123456789abcdef";
const SAID: &str = "je veux cloner la voix d'Alice";

struct Host {
    wf: Arc<Workflows>,
    fake: Arc<FakeBackend>,
}

#[async_trait::async_trait]
impl DevHost for Host {
    async fn heard(&self, text: String) -> u64 {
        let (wf, fake) = (self.wf.clone(), self.fake.clone());
        tokio::spawn(async move {
            let facts = HostFacts {
                language: "fr".into(),
                ..HostFacts::default()
            };
            let ctx = context(&wf, facts).await;
            let cancel = CancellationToken::new();
            let _ = handle(fake.as_ref(), &ctx, &wf, &text, DEFAULT_DEADLINE, &cancel).await;
        });
        1
    }
    async fn state(&self) -> Value {
        json!({"workflow": self.wf.dev_view()})
    }
}

#[tokio::test]
async fn heard_starts_the_workflow_the_interpreter_reads() {
    let stage = Stage::new("fr");
    let wf = Workflows::new(stage.clone(), Arc::new(FakeHost::speaking("fr")));
    let fake = Arc::new(FakeBackend::new().answer(
        SAID,
        r#"{"kind":"start","workflow":"clone_voice","args":{"name":"Alice"},"confidence":0.9}"#,
    ));
    stage.set_dev_host(Arc::new(Host {
        wf: wf.clone(),
        fake,
    }));
    let s = cs_server::stage::start(
        stage.clone(),
        0,
        TokenCell::new(TOKEN),
        StaticFiles::Placeholder,
        Framing::none(),
    )
    .await
    .unwrap();
    let port = s.addr().port();
    let c = reqwest::Client::new();
    let r = c
        .post(format!("http://127.0.0.1:{port}/stage/dev/heard"))
        .bearer_auth(TOKEN)
        .json(&json!({"text": SAID}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 202);
    let mut seen = Value::Null;
    for _ in 0..50 {
        seen = c
            .get(format!("http://127.0.0.1:{port}/stage/dev/state"))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if seen["workflow"]["workflow"] == "clone_voice" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let w = &seen["workflow"];
    assert_eq!(w["workflow"], "clone_voice", "{seen}");
    assert!(w["id"].is_string());
    assert!(w["kind"].is_string());
    // What the user sees of the step, for this route only.
    assert!(w["title"].as_str().is_some_and(|t| !t.is_empty()), "{w}");
    assert!(w["say"].is_string());
    assert!(seen["stage"]["rev"].is_u64());
    s.stop().await;
}
