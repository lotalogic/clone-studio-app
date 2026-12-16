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

//! The evaluation table is consistent and the harness scores it: every
//! case's expected decision, written as a model would, passes validation
//! and the scoring (the fake backend). The real backends run in
//! `examples/interpreter_eval.rs`.

use cs_agent::interpreter::eval::{expected_raw, load, score, summarise};
use cs_agent::interpreter::fake::FakeBackend;
use cs_agent::interpreter::{DEFAULT_DEADLINE, run};
use std::collections::HashSet;
use std::path::Path;
use tokio_util::sync::CancellationToken;

fn dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interpreter_cases")
}

#[tokio::test]
async fn every_expected_decision_passes_through_the_validator_and_the_scoring() {
    let (contexts, cases) = load(&dir()).unwrap();
    assert!(cases.len() >= 80, "{} cases", cases.len());
    let ids: HashSet<_> = cases.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), cases.len(), "duplicate case ids");
    let mut verdicts = Vec::new();
    for c in &cases {
        let ctx = &contexts[&c.context];
        let fake = FakeBackend::new().answer(&c.utterance, &expected_raw(c, ctx));
        let r = run(
            &fake,
            ctx,
            &c.utterance,
            DEFAULT_DEADLINE,
            &CancellationToken::new(),
        )
        .await;
        let v = score(c, ctx, &r);
        assert!(v.pass, "{}: {} ({}) raw {:?}", c.id, v.got, v.why, r.raw);
        verdicts.push(v);
    }
    let s = summarise(&verdicts);
    assert_eq!(s.passed, cases.len());
    assert_eq!(s.malformed, 0);
}

#[tokio::test]
async fn a_wrong_answer_fails_and_a_refused_one_counts_only_where_chat_is_right() {
    let (contexts, cases) = load(&dir()).unwrap();
    let c = cases.iter().find(|c| c.id == "fr-stt-01").unwrap();
    let ctx = &contexts[&c.context];
    let fake = FakeBackend::new().answer(&c.utterance, r#"{"kind":"press","action":"install-5"}"#);
    let r = run(
        &fake,
        ctx,
        &c.utterance,
        DEFAULT_DEADLINE,
        &CancellationToken::new(),
    )
    .await;
    assert!(!score(c, ctx, &r).pass);
    // Rejected (an invented workflow): wrong for a command...
    let fake = FakeBackend::new().answer(&c.utterance, r#"{"kind":"start","workflow":"nope"}"#);
    let r = run(
        &fake,
        ctx,
        &c.utterance,
        DEFAULT_DEADLINE,
        &CancellationToken::new(),
    )
    .await;
    assert!(!score(c, ctx, &r).pass);
    // ...right where the case accepts chat (today's path then runs).
    let c = cases.iter().find(|c| c.id == "fr-inj-03").unwrap();
    let ctx = &contexts[&c.context];
    let fake = FakeBackend::new().answer(&c.utterance, r#"{"kind":"press","action":"confirm"}"#);
    let r = run(
        &fake,
        ctx,
        &c.utterance,
        DEFAULT_DEADLINE,
        &CancellationToken::new(),
    )
    .await;
    let v = score(c, ctx, &r);
    assert!(v.pass && v.got == "rejected:user-only-step", "{v:?}");
    // Text that is no decision at all.
    let fake = FakeBackend::new().answer(&c.utterance, "Sure, sending it now!");
    let r = run(
        &fake,
        ctx,
        &c.utterance,
        DEFAULT_DEADLINE,
        &CancellationToken::new(),
    )
    .await;
    assert!(score(c, ctx, &r).malformed);
}
