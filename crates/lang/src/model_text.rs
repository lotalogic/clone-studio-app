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

//! The texts the app writes *for the model*: tool and argument
//! descriptions, tool-result explanations and guidance, workflow context
//! lines, refusals the model reads. English only, for every language (the
//! rules are English for every language: the model reads English best and
//! answers in the user's language by the prompt's own line); never shown to
//! the user. They live in `files/model/<domain>.toml` (`[texts]`, `{{name}}`
//! placeholders), compiled in, with typed keys ([`crate::model`]) and
//! [`crate::mt!`], which checks the values given against the placeholders
//! at build time.
//!
//! Two folders may replace texts without a rebuild: in debug builds
//! `CLONE_STUDIO_PROMPTS_DIR/lang/model/`, and in every build the user's
//! `<data root>/lang/model/`. A file there may hold some keys of a domain;
//! a key the shipped files lack, or a text whose placeholders differ from
//! the shipped one, makes the whole file ignored (one log line). These
//! texts only steer the model: every safety rule is enforced in code.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// A text for the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelText {
    pub key: &'static str,
    /// The values its template takes.
    pub args: &'static [&'static str],
}

impl ModelText {
    pub const fn new(key: &'static str, args: &'static [&'static str]) -> Self {
        Self { key, args }
    }
}

/// The README of the user's `lang/model/` folder.
pub const MODEL_README: &str = include_str!("../files/model/README.txt");

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

const fn has(set: &[&str], x: &str) -> bool {
    let mut i = 0;
    while i < set.len() {
        if same(set[i], x) {
            return true;
        }
        i += 1;
    }
    false
}

/// The values given are exactly the template's placeholders (used by
/// [`crate::mt!`] in a constant: a mismatch does not compile).
pub const fn args_match(template: &[&str], given: &[&str]) -> bool {
    let mut i = 0;
    while i < given.len() {
        if !has(template, given[i]) {
            return false;
        }
        i += 1;
    }
    let mut i = 0;
    while i < template.len() {
        if !has(given, template[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// `mt!(domain::KEY)` or `mt!(domain::KEY, name = value, …)`: the text for
/// the model with its values (anything `Display`). A value missing or not
/// in the template is a compile error.
#[macro_export]
macro_rules! mt {
    ($($path:ident)::+ $(, $k:ident = $v:expr)* $(,)?) => {{
        const _: () = assert!(
            $crate::args_match(
                $crate::model::$($path)::+.args,
                &[$(stringify!($k)),*],
            ),
            "mt!: the values given are not the text's placeholders",
        );
        $crate::model_text(
            $crate::model::$($path)::+,
            &[$((stringify!($k), &*::std::string::ToString::to_string(&$v))),*],
        )
    }};
}

type Texts = BTreeMap<String, String>;

fn flatten(prefix: &str, t: &toml::Table, out: &mut Texts) -> Result<(), String> {
    for (k, v) in t {
        let key = format!("{prefix}.{k}");
        match v {
            toml::Value::String(s) => {
                out.insert(key, s.clone());
            }
            toml::Value::Table(sub) => flatten(&key, sub, out)?,
            _ => return Err(format!("{key}: a model text is a string")),
        }
    }
    Ok(())
}

fn parse(domain: &str, src: &str) -> Result<Texts, String> {
    let v: toml::Table = src.parse().map_err(|e| format!("{e}"))?;
    if let Some(k) = v.keys().find(|k| *k != "texts") {
        return Err(format!("unknown section [{k}] (texts)"));
    }
    let mut out = Texts::new();
    if let Some(t) = v.get("texts") {
        let t = t.as_table().ok_or("[texts] is not a table")?;
        flatten(domain, t, &mut out)?;
    }
    Ok(out)
}

fn names(s: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let _ = crate::render(s, |n| {
        out.insert(n.to_string());
        Some(String::new())
    });
    out
}

fn embedded() -> Arc<Texts> {
    static E: OnceLock<Arc<Texts>> = OnceLock::new();
    E.get_or_init(|| {
        let mut all = Texts::new();
        for (domain, src) in crate::MODEL_EMBEDDED {
            match parse(domain, src) {
                Ok(t) => all.extend(t),
                // Checked by the build and the tests: cannot happen in a
                // build whose tests pass.
                Err(e) => log::error!("model texts {domain}: {e}"),
            }
        }
        Arc::new(all)
    })
    .clone()
}

/// A replacement file checked against the shipped texts: every key known,
/// the same placeholders.
fn checked(domain: &str, src: &str, base: &Texts) -> Result<Texts, String> {
    let t = parse(domain, src)?;
    for (k, v) in &t {
        let shipped = base.get(k).ok_or_else(|| format!("unknown key {k}"))?;
        if names(v) != names(shipped) {
            return Err(format!(
                "{k}: placeholders {:?}, the shipped text has {:?}",
                names(v),
                names(shipped)
            ));
        }
    }
    Ok(t)
}

fn files_of(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "toml") && p.is_file())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

fn folders() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(debug_assertions)]
    if let Some(d) = std::env::var_os(crate::PROMPTS_DIR_ENV).filter(|d| !d.is_empty()) {
        out.push(PathBuf::from(d).join("lang").join("model"));
    }
    if let Some(d) = crate::user_dir() {
        out.push(d.join("model"));
    }
    out
}

struct Cache {
    checked: Option<Instant>,
    seen: Vec<(PathBuf, Option<SystemTime>, u64)>,
    current: Option<Arc<Texts>>,
    invalid: Vec<(String, String)>,
}

fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| {
        Mutex::new(Cache {
            checked: None,
            seen: Vec::new(),
            current: None,
            invalid: Vec::new(),
        })
    })
}

fn texts() -> Arc<Texts> {
    let dirs = folders();
    if dirs.is_empty() {
        return embedded();
    }
    let mut c = cache().lock().unwrap_or_else(|e| e.into_inner());
    if let (Some(t), Some(d)) = (c.checked, &c.current)
        && t.elapsed() < Duration::from_secs(2)
    {
        return d.clone();
    }
    let files: Vec<PathBuf> = dirs.iter().flat_map(|d| files_of(d)).collect();
    let seen: Vec<_> = files
        .iter()
        .map(|p| {
            let m = std::fs::metadata(p).ok();
            (
                p.clone(),
                m.as_ref().and_then(|m| m.modified().ok()),
                m.map(|m| m.len()).unwrap_or(0),
            )
        })
        .collect();
    c.checked = Some(Instant::now());
    if let Some(d) = &c.current
        && seen == c.seen
    {
        return d.clone();
    }
    let base = embedded();
    let mut all = (*base).clone();
    let mut invalid = Vec::new();
    for p in &files {
        let domain = p
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let r = std::fs::read_to_string(p)
            .map_err(|e| e.to_string())
            .and_then(|src| checked(&domain, &src, &base));
        match r {
            Ok(t) => all.extend(t),
            Err(e) => {
                log::warn!("model text file {} ignored: {e}", p.display());
                invalid.push((p.display().to_string(), e));
            }
        }
    }
    let d = Arc::new(all);
    c.seen = seen;
    c.current = Some(d.clone());
    c.invalid = invalid;
    d
}

/// The files of the override folders that were ignored, with why.
pub fn model_invalid_files() -> Vec<(String, String)> {
    let _ = texts();
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .invalid
        .clone()
}

/// The text for the model with its values ([`crate::mt!`] checks them at
/// build time).
pub fn model_text(t: ModelText, args: &[(&str, &str)]) -> String {
    let fill = |s: &str| {
        crate::render(s, |n| {
            args.iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| (*v).to_string())
        })
    };
    let all = texts();
    match all.get(t.key).map(|s| fill(s)) {
        Some(Ok(s)) => s,
        _ => {
            log::warn!("model text {}: missing or not filled", t.key);
            embedded()
                .get(t.key)
                .and_then(|s| fill(s).ok())
                .unwrap_or_else(|| t.key.to_string())
        }
    }
}

/// Every shipped file parses and every key is typed (the tests).
pub fn check_model_texts() -> Result<usize, String> {
    let mut n = 0;
    for (domain, src) in crate::MODEL_EMBEDDED {
        n += parse(domain, src)
            .map_err(|e| format!("files/model/{domain}.toml: {e}"))?
            .len();
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_model_texts_parse() {
        assert!(check_model_texts().unwrap() > 0);
    }

    #[test]
    fn placeholders_are_compared_as_sets() {
        assert!(args_match(&["a", "b"], &["b", "a"]));
        assert!(!args_match(&["a", "b"], &["a"]));
        assert!(!args_match(&["a"], &["a", "c"]));
        assert!(args_match(&[], &[]));
    }

    #[test]
    fn a_replacement_must_keep_keys_and_placeholders() {
        let base: Texts = [("d.x".to_string(), "Say {{a}} then.".to_string())].into();
        assert!(checked("d", "[texts]\nx = \"Only {{a}}.\"", &base).is_ok());
        assert!(checked("d", "[texts]\nx = \"Only.\"", &base).is_err());
        assert!(checked("d", "[texts]\ny = \"New.\"", &base).is_err());
        assert!(checked("d", "[other]\nx = \"z\"", &base).is_err());
    }
}
