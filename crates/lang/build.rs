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

//! Compiles the language files in and turns the English ones into typed
//! keys: every text, concept and pattern the code uses is a constant
//! generated from `files/en/<domain>.toml`, so a key the files lack is a
//! compile error, not a silent fallback.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

const CATEGORIES: &[&str] = &["zero", "one", "two", "few", "many", "other"];

fn main() {
    // Read when the script runs, not when it is compiled: one compiled
    // script may serve several checkouts sharing a target folder (git
    // worktrees), and each must read its own files.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let root = Path::new(&manifest).join("files");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut out = String::new();

    // Every file of every language, compiled in.
    let mut files: Vec<(String, String, String)> = Vec::new();
    let mut langs: Vec<_> = std::fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
        .flatten()
        .filter(|e| e.path().is_dir() && e.file_name() != "model")
        .collect();
    langs.sort_by_key(|e| e.file_name());
    for l in langs {
        let code = l.file_name().to_string_lossy().into_owned();
        let mut entries: Vec<_> = std::fs::read_dir(l.path())
            .unwrap_or_else(|e| panic!("{}: {e}", l.path().display()))
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            println!("cargo:rerun-if-changed={}", p.display());
            files.push((code.clone(), stem, p.display().to_string()));
        }
    }
    out.push_str("/// Every language file: (code, domain, contents).\n");
    out.push_str("pub(crate) const EMBEDDED: &[(&str, &str, &str)] = &[\n");
    for (code, stem, path) in &files {
        let _ = writeln!(out, "    ({code:?}, {stem:?}, include_str!({path:?})),");
    }
    out.push_str("];\n\n");

    // The keys, from English.
    let mut texts = Tree::default();
    let mut lexicon = Tree::default();
    let mut patterns = Tree::default();
    for (code, stem, path) in &files {
        if code != "en" || stem == "language" {
            continue;
        }
        ident(stem, path);
        let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let v: toml::Table = src.parse().unwrap_or_else(|e| panic!("{path}: {e}"));
        for (section, tree) in [
            ("texts", &mut texts),
            ("lexicon", &mut lexicon),
            ("patterns", &mut patterns),
        ] {
            if let Some(t) = v.get(section) {
                let t = t
                    .as_table()
                    .unwrap_or_else(|| panic!("{path}: [{section}] is not a table"));
                let sub = tree.children.entry(stem.clone()).or_default();
                walk(section, stem, t, sub, path);
            }
        }
        for k in v.keys() {
            if !["texts", "lexicon", "patterns"].contains(&k.as_str()) {
                panic!("{path}: unknown section [{k}] (texts, lexicon, patterns)");
            }
        }
    }
    out.push_str("/// The texts the app shows or says (`[texts]` of each domain file).\n");
    out.push_str("pub mod texts {\n");
    emit(&texts, &mut out, 1);
    out.push_str("}\n\n/// The concepts the app recognises (`[lexicon]`).\npub mod lex {\n");
    emit(&lexicon, &mut out, 1);
    out.push_str("}\n\n/// The phrase patterns with slots (`[patterns]`).\npub mod pat {\n");
    emit(&patterns, &mut out, 1);
    out.push_str("}\n");

    model_texts(&root.join("model"), &mut out);

    let dest = Path::new(&std::env::var("OUT_DIR").unwrap_or_default()).join("keys.rs");
    std::fs::write(&dest, out).unwrap_or_else(|e| panic!("{}: {e}", dest.display()));
}

#[derive(Default)]
struct Tree {
    children: BTreeMap<String, Tree>,
    /// (const name, declaration)
    items: Vec<(String, String)>,
}

fn ident(s: &str, path: &str) {
    let ok = !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && ![
            "mod", "self", "super", "crate", "type", "fn", "use", "move", "ref",
        ]
        .contains(&s);
    if !ok {
        panic!("{path}: {s:?} is not a lower-case snake_case name");
    }
}

/// A key that becomes an upper-case constant (keywords are fine there).
fn leaf(s: &str, path: &str) {
    let ok = s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && s != "all";
    if !ok {
        panic!("{path}: {s:?} is not a lower-case snake_case name (nor \"all\")");
    }
}

fn placeholders(s: &str, out: &mut Vec<String>) {
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if len > 0 && after[len..].starts_with("}}") {
            let n = after[..len].to_string();
            if !out.contains(&n) {
                out.push(n);
            }
            rest = &after[len + 2..];
        } else {
            rest = after;
        }
    }
}

fn walk(section: &str, prefix: &str, t: &toml::Table, tree: &mut Tree, path: &str) {
    for (k, v) in t {
        if v.is_table() {
            ident(k, path);
        } else {
            leaf(k, path);
        }
        let key = format!("{prefix}.{k}");
        let name = k.to_ascii_uppercase();
        match (section, v) {
            ("texts", toml::Value::String(s)) => {
                let mut args = Vec::new();
                placeholders(s, &mut args);
                tree.items.push((
                    name.clone(),
                    format!(
                        "pub const {name}: crate::Text = crate::Text::new({key:?}, &{args:?});"
                    ),
                ));
            }
            ("texts", toml::Value::Table(sub))
                if sub.contains_key("other")
                    && sub.keys().all(|c| CATEGORIES.contains(&c.as_str())) =>
            {
                let mut args = Vec::new();
                for s in sub.values() {
                    placeholders(
                        s.as_str()
                            .unwrap_or_else(|| panic!("{path}: {key}: plural forms are texts")),
                        &mut args,
                    );
                }
                tree.items.push((
                    name.clone(),
                    format!(
                        "pub const {name}: crate::Plural = crate::Plural::new({key:?}, &{args:?});"
                    ),
                ));
            }
            ("lexicon", toml::Value::Array(_)) => tree.items.push((
                name.clone(),
                format!("pub const {name}: crate::Concept = crate::Concept::new({key:?});"),
            )),
            ("patterns", toml::Value::Array(_)) => tree.items.push((
                name.clone(),
                format!("pub const {name}: crate::Pattern = crate::Pattern::new({key:?});"),
            )),
            (_, toml::Value::Table(sub)) => {
                let child = tree.children.entry(k.clone()).or_default();
                walk(section, &key, sub, child, path);
            }
            _ => panic!("{path}: [{section}] {key}: unexpected value"),
        }
    }
}

fn emit(tree: &Tree, out: &mut String, depth: usize) {
    let pad = "    ".repeat(depth);
    for (_, decl) in &tree.items {
        let _ = writeln!(out, "{pad}{decl}");
    }
    // A group of concepts can be gone through (the verbs of the actions).
    let concepts: Vec<&str> = tree
        .items
        .iter()
        .filter(|(_, d)| d.contains("crate::Concept"))
        .map(|(n, _)| n.as_str())
        .collect();
    if !concepts.is_empty() {
        let _ = writeln!(
            out,
            "{pad}pub const ALL: &[crate::Concept] = &[{}];",
            concepts.join(", ")
        );
    }
    for (name, child) in &tree.children {
        let _ = writeln!(out, "{pad}pub mod {name} {{");
        let _ = writeln!(out, "{pad}    #![allow(unused)]");
        emit(child, out, depth + 1);
        let _ = writeln!(out, "{pad}}}");
    }
}

/// The texts for the model (`files/model/<domain>.toml`, English only):
/// compiled in, and their keys typed like the user's texts.
fn model_texts(dir: &Path, out: &mut String) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    let mut tree = Tree::default();
    out.push_str("\n/// The texts for the model: (domain, contents).\n");
    out.push_str("pub(crate) const MODEL_EMBEDDED: &[(&str, &str)] = &[\n");
    for e in entries {
        let p = e.path();
        let path = p.display().to_string();
        println!("cargo:rerun-if-changed={path}");
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        ident(&stem, &path);
        let _ = writeln!(out, "    ({stem:?}, include_str!({path:?})),");
        let src = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{path}: {e}"));
        let v: toml::Table = src.parse().unwrap_or_else(|e| panic!("{path}: {e}"));
        for k in v.keys() {
            if k != "texts" {
                panic!("{path}: unknown section [{k}] (texts)");
            }
        }
        let t = v
            .get("texts")
            .and_then(|t| t.as_table())
            .unwrap_or_else(|| panic!("{path}: no [texts] table"));
        let sub = tree.children.entry(stem.clone()).or_default();
        model_walk(&stem, t, sub, &path);
    }
    out.push_str("];\n\n/// The texts for the model (`files/model/`).\npub mod model {\n");
    emit(&tree, out, 1);
    out.push_str("}\n");
}

fn model_walk(prefix: &str, t: &toml::Table, tree: &mut Tree, path: &str) {
    for (k, v) in t {
        let key = format!("{prefix}.{k}");
        match v {
            toml::Value::String(s) => {
                leaf(k, path);
                let mut args = Vec::new();
                placeholders(s, &mut args);
                let name = k.to_ascii_uppercase();
                tree.items.push((
                    name.clone(),
                    format!(
                        "pub const {name}: crate::ModelText = crate::ModelText::new({key:?}, &{args:?});"
                    ),
                ));
            }
            toml::Value::Table(sub) => {
                ident(k, path);
                let child = tree.children.entry(k.clone()).or_default();
                model_walk(&key, sub, child, path);
            }
            _ => panic!("{path}: {key}: a model text is a string"),
        }
    }
}
