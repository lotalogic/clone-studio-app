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

//! No private data in the repository (AGENTS.md, "No private data"): the
//! personal names of `denied_names.txt` (hashed, whole words, any case)
//! appear in no tracked text file, and source comments are English and
//! hold no session narrative: no French quotation marks (`«`, `»`) outside
//! backticks and no "the user's request of <date>" story in a comment.

use std::path::{Path, PathBuf};

/// FNV-1a, 64 bits, of the lower-case word.
fn fnv1a(word: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in word.to_lowercase().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The repository's files that are text, without what is generated,
/// installed or private to the user (`GOAL.md`).
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if matches!(
                name.as_str(),
                ".git" | "target" | "node_modules" | "dist" | ".claude" | "gen" | "icons"
            ) || name.starts_with('.')
            {
                continue;
            }
            files(&p, out);
        } else if name != "GOAL.md"
            && name != "denied_names.txt"
            // The lints' own samples of what they refuse.
            && name != "no_words.rs"
            && name != "private_data.rs"
            && matches!(
                p.extension().and_then(|x| x.to_str()),
                Some(
                    "rs" | "ts" | "tsx" | "js" | "mjs" | "md" | "toml" | "json" | "txt" | "html"
                        | "css" | "py" | "sh" | "ps1"
                )
            )
        {
            out.push(p);
        }
    }
}

fn denied() -> Vec<u64> {
    let list = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/denied_names.txt"),
    )
    .expect("denied_names.txt");
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| u64::from_str_radix(l, 16).expect("a hex hash"))
        .collect()
}

#[test]
fn no_denied_name_and_no_story_in_comments() {
    let deny = denied();
    let mut all = Vec::new();
    files(&root(), &mut all);
    assert!(
        all.len() > 100,
        "the tree was not found ({} files)",
        all.len()
    );
    let mut found = Vec::new();
    for f in &all {
        let Ok(text) = std::fs::read_to_string(f) else {
            continue;
        };
        let code = matches!(
            f.extension().and_then(|x| x.to_str()),
            Some("rs" | "ts" | "tsx" | "js" | "mjs")
        );
        for (n, line) in text.lines().enumerate() {
            let at = || {
                format!(
                    "{}:{}",
                    f.strip_prefix(root()).unwrap_or(f).display(),
                    n + 1
                )
            };
            // The licence header's copyright line names the copyright holder,
            // as a copyright notice must: the one place a real name stands.
            // (A shebang or a triple-slash directive may stand before it.)
            if code && n < 8 && line.starts_with("** Copyright (C) ") {
                continue;
            }
            for w in line.split(|c: char| !c.is_alphanumeric()) {
                if !w.is_empty() && deny.contains(&fnv1a(w)) {
                    found.push(format!("{}: a denied personal name", at()));
                }
            }
            if !code {
                continue;
            }
            let t = line.trim_start();
            if !(t.starts_with("//") || t.starts_with("* ") || t.starts_with("/*")) {
                continue;
            }
            // Outside backticks: a quotation mark is a quoted (French)
            // sentence in a comment.
            let outside: String = t
                .split('`')
                .enumerate()
                .filter(|(i, _)| i % 2 == 0)
                .map(|(_, s)| s)
                .collect();
            if outside.contains('«') || outside.contains('»') {
                found.push(format!("{}: a quoted sentence in a comment", at()));
            }
            let lower = outside.to_lowercase();
            for kind in [
                "request", "session", "run", "report", "remark", "question", "decision", "rule",
            ] {
                if lower.contains(&format!("the user's {kind} of 20")) {
                    found.push(format!("{}: a dated story in a comment", at()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "private data or stories:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_hash_is_stable() {
    assert_eq!(fnv1a("John"), fnv1a("john"));
    assert_ne!(fnv1a("john"), fnv1a("alice"));
}
