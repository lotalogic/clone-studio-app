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

//! No `if model == …` outside a model's own declaration ("Model catalogue"
//! in AGENTS.md). A pragmatic scanner over the workspace's Rust sources:
//! a model id written as a string literal (`"omnivoice"`, `"pocket-tts"`…)
//! or a built-in `ModelId` variant named in code is a branch on one model.
//! Test modules (from `#[cfg(test)]` on), comments and log lines are not
//! counted; the catalogue loader and the engine kinds' own modules are
//! allowed (`ALLOWED`).
//!
//! The branches that remain are a **ratchet**, not an allowance:
//! `model_ids_baseline.txt` lists, per file, how many there are today (each
//! to be replaced by a capability or catalogue data, `// catalogue: todo`).
//! A file with more than its line fails; a file below it says so, so that
//! the line is lowered with the change that removed them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where model ids belong: the catalogue (registry, the entries' loader),
/// the engine kinds that run one model each, and the shipped data about
/// them.
const ALLOWED: &[&str] = &[
    "crates/engine/src/registry.rs",
    "crates/engine/src/tts_models/",
    "crates/engine/src/catalogue.rs",
    "crates/engine/src/zonos/",
    "crates/engine/src/sidecar.rs",
    "crates/engine/src/default_voices.rs",
    "crates/engine/src/design.rs",
    // Test helpers: a fake host and the developer self-test name models on
    // purpose.
    "crates/server/src/workflows/fake.rs",
    "src-tauri/src/selftest",
];

/// Roots scanned, from the workspace root.
const ROOTS: &[&str] = &[
    "crates/engine/src",
    "crates/server/src",
    "crates/agent/src",
    "crates/audio/src",
    "src-tauri/src",
];

const VARIANTS: &[&str] = &[
    "ModelId::Omnivoice",
    "ModelId::Zonos3Mini",
    "Self::Omnivoice",
    "Self::Zonos3Mini",
];

const LOG: &[&str] = &["log::", "debug!(", "info!(", "warn!(", "error!(", "trace!("];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The model ids of the shipped catalogue.
fn ids() -> Vec<String> {
    let mut v: Vec<String> = cs_engine::ModelId::all()
        .into_iter()
        .map(|m| m.as_str().to_string())
        .collect();
    v.sort();
    v
}

fn count(src: &str, ids: &[String]) -> usize {
    let mut n = 0;
    for line in src.lines() {
        let t = line.trim_start();
        if t.starts_with("#[cfg(test)]") {
            break;
        }
        if t.starts_with("//") || LOG.iter().any(|m| line.contains(m)) {
            continue;
        }
        let code = match line.find("//") {
            Some(i) if line[..i].matches('"').count() % 2 == 0 => &line[..i],
            _ => line,
        };
        n += VARIANTS
            .iter()
            .map(|v| code.matches(v).count())
            .sum::<usize>();
        n += ids
            .iter()
            .map(|id| code.matches(&format!("\"{id}\"")).count())
            .sum::<usize>();
    }
    n
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn current() -> BTreeMap<String, usize> {
    let root = workspace();
    let ids = ids();
    let mut files = Vec::new();
    for r in ROOTS {
        walk(&root.join(r), &mut files);
    }
    let mut out = BTreeMap::new();
    for f in files {
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        // Tests and examples are where a model is named on purpose.
        if ALLOWED.iter().any(|a| rel.starts_with(a))
            || rel.ends_with("/tests.rs")
            || rel.contains("/tests/")
        {
            continue;
        }
        let src = std::fs::read_to_string(&f).unwrap_or_default();
        let n = count(&src, &ids);
        if n > 0 {
            out.insert(rel, n);
        }
    }
    out
}

fn baseline() -> BTreeMap<String, usize> {
    let text = include_str!("model_ids_baseline.txt");
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (n, path) = l.split_once(' ')?;
            Some((path.trim().to_string(), n.parse().ok()?))
        })
        .collect()
}

#[test]
fn the_scanner_counts_branches_and_spares_the_rest() {
    let ids = vec!["pocket-tts".to_string()];
    let src = r#"
        if m == ModelId::Omnivoice { a() }       // one
        let x = "pocket-tts";                    // two
        // "pocket-tts" in a comment is not code
        log::info!("pocket-tts installed");
        let y = "pocket-tts-like";
        #[cfg(test)]
        mod tests { const M: &str = "pocket-tts"; }
    "#;
    assert_eq!(count(src, &ids), 2);
}

#[test]
fn no_new_branch_on_a_model_id() {
    let now = current();
    let base = baseline();
    let mut worse = Vec::new();
    let mut better = Vec::new();
    for (f, n) in &now {
        let b = base.get(f).copied().unwrap_or(0);
        if *n > b {
            worse.push(format!("{n} {f} (baseline {b})"));
        }
    }
    for (f, b) in &base {
        let n = now.get(f).copied().unwrap_or(0);
        if n < *b {
            better.push(format!("{n} {f} (baseline {b})"));
        }
    }
    if !better.is_empty() {
        eprintln!(
            "fewer model-id branches than model_ids_baseline.txt says; lower these lines:\n{}",
            better.join("\n")
        );
    }
    assert!(
        worse.is_empty(),
        "a model id is named in code outside the catalogue (see \"Model catalogue\" in \
         AGENTS.md: use a capability or catalogue data instead):\n{}",
        worse.join("\n")
    );
}
