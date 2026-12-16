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

//! No word of a human language in code: the modules moved to the
//! language files hold concepts and text keys, not sentences. A pragmatic
//! scanner over string literals outside test modules, log lines,
//! attributes and comments:
//!
//! - a non-ASCII letter or a French function word: always an error (the
//!   user's words belong in `files/<code>/`);
//! - English prose (three words or more with an English function word):
//!   the model's texts belong in `files/model/`. Files not migrated yet
//!   are listed with their count in `model_prose_baseline.txt`, a ratchet:
//!   a file may not hold more, and must lower its line when it holds fewer.
//!
//! Lines marked `// lang: sample` (a fake host's test data) are skipped.

use std::path::Path;

/// The migrated modules, from the workspace root.
const MODULES: &[&str] = &[
    "crates/server/src/audio_devices.rs",
    "crates/server/src/brains.rs",
    "crates/server/src/current.rs",
    "crates/server/src/speech_latency.rs",
    "crates/server/src/model_install.rs",
    "crates/server/src/model_entry.rs",
    "crates/server/src/os_words.rs",
    "crates/server/src/page.rs",
    "crates/server/src/tools.rs",
    "crates/server/src/models_tool.rs",
    "crates/server/src/stage_tools.rs",
    "crates/server/src/voice_model.rs",
    "crates/server/src/voice_deletion.rs",
    "crates/server/src/isolation.rs",
    "crates/server/src/page_sense.rs",
    "crates/server/src/page_notes.rs",
    "crates/server/src/stage/approvals.rs",
    "crates/server/src/stage/paste.rs",
    "crates/server/src/workflows",
    "crates/agent/src/voice_commands.rs",
    "crates/agent/src/audio_commands.rs",
    "crates/agent/src/handsfree.rs",
    "crates/agent/src/echo_check.rs",
    "crates/agent/src/owner_gate.rs",
    "crates/agent/src/answer_lang.rs",
    "crates/agent/src/volume.rs",
    "crates/agent/src/display.rs",
    "crates/agent/src/cli/install.rs",
    "crates/engine/src/stt/junk.rs",
    "crates/engine/src/edit.rs",
    "src-tauri/src/brains.rs",
    "src-tauri/src/cli_install.rs",
    "src-tauri/src/desktop.rs",
    "src-tauri/src/desktop_mac.rs",
    "src-tauri/src/desktop_windows.rs",
    "src-tauri/src/paste.rs",
    "src-tauri/src/voice_message.rs",
    "src-tauri/src/audio_encode.rs",
    "src-tauri/src/voice_model.rs",
    "src-tauri/src/model_requests.rs",
    "src-tauri/src/model_entries.rs",
    "src-tauri/src/voice_deletion.rs",
    "src-tauri/src/isolation.rs",
    "crates/agent/src/agent.rs",
    "crates/agent/src/web/mod.rs",
];

/// English function words: three words or more with one of them is a
/// sentence (for the model), not an identifier or a protocol value.
const ENGLISH: &[&str] = &[
    "the", "a", "an", "is", "are", "to", "of", "and", "or", "not", "no", "it", "its", "with",
    "for", "in", "on", "by", "from", "this", "that", "be", "can", "will", "use", "when", "only",
    "never", "there", "you", "your", "what", "which", "has", "have", "does", "do",
];

/// French words that only a French text holds.
const FRENCH: &[&str] = &[
    "le", "la", "les", "des", "une", "vous", "voix", "pour", "avec", "est", "pas", "du", "je",
    "tu", "nous", "cette", "dans", "sur", "votre", "vos", "bonjour", "merci", "oui",
];

const LOG: &[&str] = &[
    "log::",
    "debug!(",
    "info!(",
    "warn!(",
    "error!(",
    "trace!(",
    "eprintln!(",
    "println!(",
];

fn literals(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '\'' && i + 2 < b.len() && (b[i + 2] == '\'' || b[i + 1] == '\\') {
            // A char literal ('"' included).
            i += if b[i + 1] == '\\' { 4 } else { 3 };
            continue;
        }
        if b[i] == '"' {
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != '"' {
                if b[i] == '\\' && i + 1 < b.len() {
                    s.push(b[i]);
                    i += 1;
                }
                s.push(b[i]);
                i += 1;
            }
            out.push(s);
        }
        i += 1;
    }
    out
}

/// Not empty, and not a constant in capitals.
fn is_word(w: &str) -> bool {
    let capitals = w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase());
    !w.is_empty() && !capitals
}

/// English prose: placeholders (`{x}`, `{{x}}`) aside, three words or
/// more, one of them an English function word.
fn prose(lit: &str) -> bool {
    let mut text = String::new();
    let mut depth = 0;
    for c in lit.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => text.push(c),
            _ => {}
        }
    }
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || "\\".contains(c))
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic()))
        .collect();
    words.len() >= 3
        && words
            .iter()
            .any(|w| ENGLISH.contains(&w.to_ascii_lowercase().as_str()))
}

fn human(lit: &str) -> bool {
    if lit.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return true;
    }
    lit.split(|c: char| !c.is_ascii_alphabetic())
        // Constants in capitals (`CODEX_NON_INTERACTIVE`) are not words.
        .filter(|w| is_word(w))
        .any(|w| FRENCH.contains(&w.to_ascii_lowercase().as_str()))
}

/// What `src` holds that should be in a language file: (line, literal,
/// English prose for the model rather than a user's word).
pub fn scan(src: &str) -> Vec<(usize, String, bool)> {
    let mut out = Vec::new();
    let mut in_log = false;
    let lines: Vec<&str> = src.lines().collect();
    for (n, line) in lines.iter().copied().enumerate() {
        let t = line.trim_start();
        // A test module ends the scan; a lone test helper does not.
        if t.starts_with("#[cfg(test)]")
            && lines
                .get(n + 1)
                .is_some_and(|l| l.contains("mod ") && l.contains('{'))
        {
            break;
        }
        if in_log {
            if t.ends_with(");") || t.ends_with(")") && t.len() <= 2 {
                in_log = false;
            }
            continue;
        }
        if LOG.iter().any(|m| line.contains(m)) {
            in_log = !(t.ends_with(");") || t.ends_with("),") || t.ends_with(';'));
            continue;
        }
        // `// lang: sample`: test data of a fake host.
        if t.starts_with("//") || t.starts_with("#[") || line.contains("// lang: sample") {
            continue;
        }
        let code = match line.find("//") {
            // A trailing comment, not inside a string (approximately).
            Some(i) if line[..i].matches('"').count() % 2 == 0 => &line[..i],
            _ => line,
        };
        for l in literals(code) {
            if human(&l) {
                out.push((n + 1, l, false));
            } else if prose(&l) {
                out.push((n + 1, l, true));
            }
        }
    }
    out
}

fn files(root: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for m in MODULES {
        let p = root.join(m);
        if p.is_dir() {
            let mut d: Vec<_> = std::fs::read_dir(&p)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "rs"))
                .collect();
            d.sort();
            out.extend(d);
        } else {
            out.push(p);
        }
    }
    out
}

fn baseline() -> std::collections::BTreeMap<String, usize> {
    include_str!("model_prose_baseline.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (n, p) = l.split_once(' ')?;
            Some((p.trim().to_string(), n.parse().ok()?))
        })
        .collect()
}

#[test]
fn the_migrated_modules_hold_no_human_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let base = baseline();
    let mut found = Vec::new();
    let mut counts = Vec::new();
    for f in files(&root) {
        let src = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(&f)
            .display()
            .to_string()
            .replace('\\', "/");
        let allowed = base.get(&rel).copied().unwrap_or(0);
        let mut prose = Vec::new();
        for (n, l, is_prose) in scan(&src) {
            if is_prose {
                prose.push(format!("{rel}:{n}: {l:?}"));
            } else {
                found.push(format!("{rel}:{n}: {l:?}"));
            }
        }
        if prose.len() > allowed {
            found.extend(prose.iter().cloned());
            found.push(format!(
                "{rel}: {} sentences for the model, the baseline allows {allowed}: \
                 move them to crates/lang/files/model/",
                prose.len()
            ));
        } else if prose.len() < allowed {
            found.push(format!(
                "{rel}: {} sentences for the model, fewer than the baseline's {allowed}: \
                 lower its line in model_prose_baseline.txt",
                prose.len()
            ));
        }
        if !prose.is_empty() {
            counts.push(format!("{} {rel}", prose.len()));
        }
    }
    for p in base.keys() {
        if !root.join(p).exists() {
            found.push(format!("{p}: in the baseline, not a file"));
        }
    }
    assert!(
        found.is_empty(),
        "words to move to crates/lang/files:\n{}\n\ncounts now:\n{}",
        found.join("\n"),
        counts.join("\n")
    );
}

/// The measurement examples hold no user words either: their sentences
/// are data files per language (`examples/sentences/<lang>/`). Only the
/// always-errors (a non-ASCII letter, a French function word) are checked
/// there: an example prints English for the developer.
#[test]
fn the_examples_hold_no_human_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = Vec::new();
    for dir in ["crates/engine/examples", "crates/agent/examples"] {
        let mut d: Vec<_> = std::fs::read_dir(root.join(dir))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        d.sort();
        for f in d {
            let src = std::fs::read_to_string(&f).unwrap();
            for (n, lit, prose) in scan(&src) {
                if !prose {
                    found.push(format!("{}:{n}: {lit:?}", f.display()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_scanner_finds_words_and_spares_the_rest() {
    let src = r#"
fn f() -> String {
    let id = "clone_voice";
    log::info!("le modèle a démarré");
    // « Bonjour » in a comment.
    let a = "Bonjour !";
    let b = "Supprimer la voix";
    let c = "Use the model before it loads.";
    let d = "取消";
    let e = "speech_to_text";
    let f = "{} ({})";
    String::new()
}
#[cfg(test)]
mod tests { const X: &str = "Écoute"; }
"#;
    let found: Vec<(String, bool)> = scan(src).into_iter().map(|(_, l, p)| (l, p)).collect();
    let f = |s: &str, p| (s.to_string(), p);
    assert_eq!(
        found,
        [
            f("Bonjour !", false),
            f("Supprimer la voix", false),
            f("Use the model before it loads.", true),
            f("取消", false),
        ]
    );
}
