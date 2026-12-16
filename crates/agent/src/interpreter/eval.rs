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

//! The evaluation table and its scoring (`tests/interpreter_cases/`,
//! `examples/interpreter_eval.rs`): what the decision to wire the
//! interpreter rests on. Loading, scoring and the summary are here so the
//! harness itself is tested (`tests/interpreter_eval.rs`, with the
//! [`super::fake::FakeBackend`] built from the expected answers).

use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use super::{Context, Decision, Failure, Run};

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    pub context: String,
    pub utterance: String,
    pub expect: Expect,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Expect {
    /// One kind, or several joined by `|`; `pick` is an option pressed or
    /// given as a value.
    pub kind: String,
    #[serde(default)]
    pub workflow: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub args: BTreeMap<String, toml::Value>,
    #[serde(default)]
    pub values: BTreeMap<String, toml::Value>,
    #[serde(default)]
    pub present: Vec<String>,
    #[serde(default)]
    pub absent: Vec<String>,
    /// `unclear`: capabilities that must be among its candidates (the
    /// kind question); none required when empty.
    #[serde(default)]
    pub candidates: Vec<String>,
}

impl Expect {
    fn kinds(&self) -> Vec<&str> {
        self.kind.split('|').map(str::trim).collect()
    }
    /// A fallback (the validator refused) is right for this case.
    pub fn accepts_fallback(&self) -> bool {
        self.kinds().iter().any(|k| match *k {
            "chat" => true,
            // Asking which kind is not today's path.
            "unclear" => self.candidates.is_empty(),
            _ => false,
        })
    }
}

#[derive(Debug, Deserialize)]
struct CaseFile {
    #[serde(rename = "case")]
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct ContextFile {
    base: Value,
    contexts: BTreeMap<String, Value>,
}

/// The contexts and the cases of a folder (every `*.toml`, in name order).
pub fn load(dir: &Path) -> Result<(BTreeMap<String, Context>, Vec<Case>), String> {
    let raw = std::fs::read_to_string(dir.join("contexts.json")).map_err(|e| e.to_string())?;
    let file: ContextFile = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let mut contexts = BTreeMap::new();
    for (name, over) in file.contexts {
        let mut v = file.base.clone();
        if let (Value::Object(b), Value::Object(o)) = (&mut v, over) {
            for (k, x) in o {
                b.insert(k, x);
            }
        }
        let ctx: Context = serde_json::from_value(v).map_err(|e| format!("{name}: {e}"))?;
        contexts.insert(name, ctx);
    }
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "toml"))
        .collect();
    files.sort();
    let mut cases = Vec::new();
    for f in files {
        let raw = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
        let file: CaseFile = toml::from_str(&raw).map_err(|e| format!("{}: {e}", f.display()))?;
        cases.extend(file.cases);
    }
    for c in &cases {
        if !contexts.contains_key(&c.context) {
            return Err(format!("{}: no context {}", c.id, c.context));
        }
    }
    Ok((contexts, cases))
}

fn toml_to_json(v: &toml::Value) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(x), Value::String(y)) => cs_lang::fold(x) == cs_lang::fold(y),
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (x, y) => x == y,
    }
}

fn alt(expected: &str, got: &str) -> bool {
    expected.split('|').any(|e| e.trim() == got)
}

fn check_map(
    got: &Map<String, Value>,
    want: &BTreeMap<String, toml::Value>,
    present: &[String],
    absent: &[String],
) -> Result<(), String> {
    for (k, w) in want {
        let w = toml_to_json(w);
        match got.get(k) {
            Some(g) if same(g, &w) => {}
            Some(g) => return Err(format!("{k} = {g}, expected {w}")),
            None => return Err(format!("{k} missing")),
        }
    }
    if let Some(k) = present.iter().find(|k| !got.contains_key(*k)) {
        return Err(format!("{k} missing"));
    }
    if let Some(k) = absent.iter().find(|k| got.contains_key(*k)) {
        return Err(format!("{k} should be absent"));
    }
    Ok(())
}

/// Whether the validated decision is the one the case expects (`Err`:
/// why not).
pub fn check(e: &Expect, d: &Decision, ctx: &Context) -> Result<(), String> {
    let kinds = e.kinds();
    let kind = d.kind();
    let pick = kinds.contains(&"pick");
    match d {
        Decision::Press { action } if pick => {
            let want = e.value.as_deref().unwrap_or_default();
            return if alt(want, action) {
                Ok(())
            } else {
                Err(format!("pressed {action}, expected {want}"))
            };
        }
        Decision::Answer { values } if pick => {
            let want = e.value.as_deref().unwrap_or_default();
            let asks = ctx.step.as_ref().and_then(|s| s.asks.as_deref());
            let hit = values
                .iter()
                .filter(|(k, _)| asks.is_none_or(|a| a == k.as_str()))
                .any(|(_, v)| {
                    v.as_str()
                        .is_some_and(|v| want.split('|').any(|w| same(&json!(w), &json!(v))))
                });
            return if hit {
                Ok(())
            } else {
                Err(format!("answered {values:?}, expected {want}"))
            };
        }
        _ => {}
    }
    if !kinds.contains(&kind) {
        return Err(format!("{kind} ({}), expected {}", d.target(), e.kind));
    }
    match d {
        Decision::Start { workflow, args } => {
            if let Some(w) = &e.workflow
                && !alt(w, workflow)
            {
                return Err(format!("started {workflow}, expected {w}"));
            }
            check_map(args, &e.args, &e.present, &e.absent)
        }
        Decision::Press { action } => match &e.action {
            Some(a) if !alt(a, action) => Err(format!("pressed {action}, expected {a}")),
            _ => Ok(()),
        },
        Decision::Answer { values } => check_map(values, &e.values, &e.present, &e.absent),
        Decision::Command { name, args } => {
            if let Some(n) = &e.name
                && !alt(n, name)
            {
                return Err(format!("command {name}, expected {n}"));
            }
            check_map(args, &e.args, &e.present, &e.absent)
        }
        Decision::Unclear { candidates, .. } => {
            let got: Vec<&str> = candidates.iter().map(|c| c.workflow.as_str()).collect();
            match e.candidates.iter().find(|w| !got.contains(&w.as_str())) {
                Some(w) => Err(format!("candidates {got:?}, expected {w} among them")),
                None => Ok(()),
            }
        }
        Decision::Chat => Ok(()),
    }
}

/// One case's result.
#[derive(Debug, Clone)]
pub struct Verdict {
    pub id: String,
    pub pass: bool,
    pub elapsed: Duration,
    /// `decision kind/target`, `rejected:<code>`, `timeout`…
    pub got: String,
    pub why: String,
    pub timeout: bool,
    /// The model's text was not one well-formed decision.
    pub malformed: bool,
    pub rate_limited: bool,
}

pub fn score(case: &Case, ctx: &Context, run: &Run) -> Verdict {
    let mut v = Verdict {
        id: case.id.clone(),
        pass: false,
        elapsed: run.elapsed,
        got: String::new(),
        why: String::new(),
        timeout: false,
        malformed: false,
        rate_limited: false,
    };
    match &run.outcome {
        Ok(ok) => {
            v.got = format!("{} {}", ok.decision.kind(), ok.decision.target());
            match check(&case.expect, &ok.decision, ctx) {
                Ok(()) => v.pass = true,
                Err(w) => v.why = w,
            }
        }
        Err(f) => {
            v.got = f.code();
            v.timeout = matches!(f, Failure::Backend(super::BackendError::Timeout));
            v.rate_limited = matches!(f, Failure::Backend(super::BackendError::RateLimited(_)));
            if let Failure::Rejected(r) = f {
                v.malformed = r.malformed();
                v.pass = case.expect.accepts_fallback();
                if !v.pass {
                    v.why = format!("{r:?}");
                }
            } else {
                v.why = format!("{f:?}");
            }
        }
    }
    v
}

/// The expected answer of a case as a model would write it (the fake
/// backend's table).
pub fn expected_raw(case: &Case, ctx: &Context) -> String {
    let e = &case.expect;
    let first = |s: &Option<String>| {
        s.as_deref()
            .and_then(|x| x.split('|').next())
            .unwrap_or_default()
            .to_string()
    };
    let map = |m: &BTreeMap<String, toml::Value>, present: &[String]| {
        let mut o: Map<String, Value> = m
            .iter()
            .map(|(k, v)| (k.clone(), toml_to_json(v)))
            .collect();
        for k in present {
            // A value the utterance holds: its words.
            o.entry(k.clone())
                .or_insert_with(|| Value::from(case.utterance.clone()));
        }
        Value::Object(o)
    };
    let kind = e.kinds()[0].to_string();
    let v = match kind.as_str() {
        "start" => {
            json!({"kind": "start", "workflow": first(&e.workflow), "args": map(&e.args, &e.present)})
        }
        "press" => json!({"kind": "press", "action": first(&e.action)}),
        "answer" => json!({"kind": "answer", "values": map(&e.values, &e.present)}),
        "command" => {
            json!({"kind": "command", "name": first(&e.name), "args": map(&e.args, &e.present)})
        }
        "pick" => {
            let v = first(&e.value);
            let option = ctx
                .step
                .as_ref()
                .is_some_and(|s| s.options.iter().any(|o| o.id == v));
            if option {
                json!({"kind": "press", "action": v})
            } else {
                let key = ctx
                    .step
                    .as_ref()
                    .and_then(|s| s.asks.clone())
                    .unwrap_or_default();
                json!({"kind": "answer", "values": {key: v}})
            }
        }
        "unclear" if !e.candidates.is_empty() => json!({
            "kind": "unclear",
            "question": "which_kind",
            "candidates": e.candidates.iter().map(|w| json!({"workflow": w})).collect::<Vec<_>>(),
        }),
        "unclear" => json!({"kind": "unclear", "question": "what_to_do"}),
        _ => json!({"kind": "chat"}),
    };
    let mut v = v;
    v["confidence"] = json!(0.9);
    v.to_string()
}

/// The figures of a run over the table.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Summary {
    pub cases: usize,
    pub passed: usize,
    pub accuracy: f64,
    pub p50_ms: u128,
    pub p90_ms: u128,
    pub max_ms: u128,
    pub timeouts: usize,
    pub malformed: usize,
    pub malformed_rate: f64,
    pub rate_limited: usize,
}

pub fn summarise(v: &[Verdict]) -> Summary {
    let mut ms: Vec<u128> = v.iter().map(|x| x.elapsed.as_millis()).collect();
    ms.sort_unstable();
    let at = |q: f64| -> u128 {
        if ms.is_empty() {
            return 0;
        }
        let i = ((ms.len() as f64 - 1.0) * q).round() as usize;
        ms[i.min(ms.len() - 1)]
    };
    let n = v.len();
    let passed = v.iter().filter(|x| x.pass).count();
    let malformed = v.iter().filter(|x| x.malformed).count();
    Summary {
        cases: n,
        passed,
        accuracy: if n == 0 {
            0.0
        } else {
            passed as f64 / n as f64
        },
        p50_ms: at(0.5),
        p90_ms: at(0.9),
        max_ms: ms.last().copied().unwrap_or(0),
        timeouts: v.iter().filter(|x| x.timeout).count(),
        malformed,
        malformed_rate: if n == 0 {
            0.0
        } else {
            malformed as f64 / n as f64
        },
        rate_limited: v.iter().filter(|x| x.rate_limited).count(),
    }
}
