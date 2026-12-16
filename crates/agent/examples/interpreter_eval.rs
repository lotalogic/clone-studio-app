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

//! Runs the interpreter over the evaluation table and prints, per case,
//! pass or fail and the latency, then the accuracy, p50 / p90 / max, the
//! timeouts and the invalid-JSON rate (`docs/interpreter.md`).
//!
//! ```sh
//! cargo run -p cs-agent --features cs-engine/metal --example interpreter_eval -- \
//!     --backend fake|claude-cli|claude-oneshot|codex-cli \
//!     [--repeat N] [--deadline-ms 2500] [--only <id prefix>] \
//!     [--model haiku] [--effort low|none] [--program <path of the CLI>] [--json out.json] [--verbose]
//! ```
//!
//! - `fake`: the expected answers (checks the harness, no model).
//! - `claude-cli`: one Claude Code process kept open (stream-json in and
//!   out), each utterance one message, restarted every few requests.
//! - `claude-oneshot`: `claude -p` spawned for each utterance.
//! - `codex-cli`: `codex exec` spawned for each utterance.
//!
//! The CLIs run with the restrictions of `interpreter::cli` (no tool, no
//! MCP server, no settings, an empty working folder, the app's environment
//! allow-list) on the user's own sign-in: each request spends a little of
//! the subscription. A rate-limit stops the run.

use cs_agent::interpreter::eval::{Verdict, expected_raw, load, score, summarise};
use cs_agent::interpreter::fake::FakeBackend;
use cs_agent::interpreter::{Backend, run};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct Args {
    backend: String,
    repeat: usize,
    deadline: Duration,
    only: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    program: Option<PathBuf>,
    json: Option<PathBuf>,
    verbose: bool,
}

fn args() -> Args {
    let mut a = Args {
        backend: "fake".into(),
        repeat: 1,
        deadline: Duration::from_millis(2500),
        only: None,
        model: None,
        effort: Some("low".into()),
        program: None,
        json: None,
        verbose: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().unwrap_or_default();
        match k.as_str() {
            "--backend" => a.backend = v(),
            "--repeat" => a.repeat = v().parse().unwrap_or(1),
            "--deadline-ms" => a.deadline = Duration::from_millis(v().parse().unwrap_or(2500)),
            "--only" => a.only = Some(v()),
            "--model" => a.model = Some(v()),
            "--effort" => {
                let e = v();
                a.effort = (e != "none").then_some(e);
            }
            "--program" => a.program = Some(v().into()),
            "--json" => a.json = Some(v().into()),
            "--verbose" => a.verbose = true,
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
    }
    a
}

#[tokio::main]
async fn main() {
    let a = args();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interpreter_cases");
    let (contexts, mut cases) = load(&dir).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    if let Some(p) = &a.only {
        cases.retain(|c| c.id.starts_with(p.as_str()));
    }
    let backend: Box<dyn Backend> = match a.backend.as_str() {
        "fake" => {
            // Filled per case below.
            Box::new(FakeBackend::new())
        }
        other => match cs_agent::interpreter::cli::backend(
            other,
            a.program.clone(),
            a.model.as_deref(),
            a.effort.as_deref(),
        )
        .await
        {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        },
    };
    let mut verdicts: Vec<Verdict> = Vec::new();
    let mut rows = Vec::new();
    'outer: for round in 0..a.repeat {
        for c in &cases {
            let ctx = &contexts[&c.context];
            let fake;
            let b: &dyn Backend = if a.backend == "fake" {
                fake = FakeBackend::new().answer(&c.utterance, &expected_raw(c, ctx));
                &fake
            } else {
                backend.as_ref()
            };
            let r = run(b, ctx, &c.utterance, a.deadline, &CancellationToken::new()).await;
            let v = score(c, ctx, &r);
            println!(
                "{} {:<14} {:>6} ms  {:<40} {}",
                if v.pass { "PASS" } else { "FAIL" },
                v.id,
                v.elapsed.as_millis(),
                v.got,
                v.why
            );
            if a.verbose
                && let Some(raw) = &r.raw
            {
                println!("     raw: {}", raw.replace('\n', " "));
            }
            rows.push(serde_json::json!({
                "round": round, "id": v.id, "pass": v.pass, "ms": v.elapsed.as_millis() as u64,
                "got": v.got, "why": v.why, "raw": r.raw,
            }));
            let stop = v.rate_limited;
            verdicts.push(v);
            if stop {
                eprintln!("rate limited: stopping");
                break 'outer;
            }
        }
    }
    let s = summarise(&verdicts);
    println!(
        "\n{}: {}/{} passed ({:.1} %), p50 {} ms, p90 {} ms, max {} ms, timeouts {}, invalid JSON {} ({:.1} %)",
        backend.name(),
        s.passed,
        s.cases,
        s.accuracy * 100.0,
        s.p50_ms,
        s.p90_ms,
        s.max_ms,
        s.timeouts,
        s.malformed,
        s.malformed_rate * 100.0
    );
    if let Some(p) = a.json {
        let out = serde_json::json!({"backend": backend.name(), "summary": s, "cases": rows});
        if let Err(e) = std::fs::write(&p, serde_json::to_string_pretty(&out).unwrap_or_default()) {
            eprintln!("{}: {e}", p.display());
        }
    }
}
