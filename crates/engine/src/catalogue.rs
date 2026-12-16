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

//! The user's catalogue entries ("Model catalogue" in AGENTS.md, layer 2):
//! `<data root>/catalogue/<id>/entry.toml`, data only.
//!
//! An entry here has the format of a shipped one (`tts_models::Manifest`)
//! and is validated the same way, with stricter rules because nobody
//! reviewed it:
//!
//! - the folder holds `entry.toml` and nothing else (no Python, script or
//!   executable: any other file, folder or link makes the entry invalid);
//! - its id is the folder's name and is not a shipped entry's;
//! - its engine kind is `python-host` (the built-in kinds run only their
//!   shipped entry) and its `adapter` names a shipped `python-host` entry,
//!   whose pinned project and adapter it reuses (its environment too):
//!   configuration only. The Python range, devices and environment estimate
//!   are the adapter's when the entry leaves them out, and a Python range
//!   that differs from the adapter's is refused;
//! - every file comes from a Hugging Face repository at a pinned
//!   40-character revision, with its size and SHA-256 (or a gated file
//!   whose hash is resolved at install, as for a shipped entry).
//!
//! An invalid entry is ignored with one log line and kept in the listing
//! with its reason (Models shows it). Valid entries join the catalogue
//! ([`crate::tts_models::register_user_entries`]) when the engine starts,
//! so their ids parse, list and install like the shipped ones.
//!
//! No signature: an entry is trusted because the user accepted it and because
//! it can only name shipped kinds and adapters.

use crate::tts_models::{EngineKind, Manifest};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The folder under the data root.
pub const DIR: &str = "catalogue";
/// The one file an entry's folder holds.
pub const ENTRY_FILE: &str = "entry.toml";
/// An entry larger than this is not read (a shipped one is under 30 kB).
const MAX_ENTRY_BYTES: u64 = 256 * 1024;

/// `UserCatalogueEntry` in api.ts: one folder of the user catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserEntry {
    /// The folder's name (the entry's id when valid).
    pub id: String,
    /// The entry's folder, absolute.
    pub path: String,
    /// Valid and in the catalogue.
    pub valid: bool,
    /// Why it is not valid (English, technical: shown as is).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The entry's product name, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The shipped entry whose adapter it reuses, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
}

/// Where the user catalogue is.
pub fn dir(root: &Path) -> PathBuf {
    root.join(DIR)
}

/// Reads every entry folder under `<root>/catalogue/`, in name order: the
/// valid entries, and the listing of all (invalid ones with their reason).
/// Blocking (a few small reads). A missing folder is an empty catalogue.
pub fn load(root: &Path) -> (Vec<Manifest>, Vec<UserEntry>) {
    let base = dir(root);
    let mut folders: Vec<PathBuf> = match std::fs::read_dir(&base) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(_) => return (Vec::new(), Vec::new()),
    };
    folders.sort();
    let mut valid = Vec::new();
    let mut listing = Vec::new();
    for folder in folders {
        let id = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // A README or a stray file next to the entry folders is not an entry.
        if std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let path = folder.to_string_lossy().into_owned();
        let parsed = read_entry(&folder, &id);
        match parsed {
            Ok(m) => {
                listing.push(UserEntry {
                    id: id.clone(),
                    path,
                    valid: true,
                    reason: None,
                    name: Some(m.name.clone()),
                    adapter: m.adapter.clone(),
                });
                valid.push(m);
            }
            Err((reason, m)) => {
                log::warn!("user catalogue entry {id:?} ignored: {reason}");
                listing.push(UserEntry {
                    id: id.clone(),
                    path,
                    valid: false,
                    reason: Some(reason),
                    name: m.as_ref().map(|m| m.name.clone()),
                    adapter: m.and_then(|m| m.adapter),
                });
            }
        }
    }
    (valid, listing)
}

/// Why an entry is refused, with what parsed of it (for the listing).
type Refusal = (String, Option<Box<Manifest>>);

fn read_entry(folder: &Path, id: &str) -> Result<Manifest, Refusal> {
    let refuse = |r: String| -> Refusal { (r, None) };
    let meta = std::fs::symlink_metadata(folder).map_err(|e| refuse(e.to_string()))?;
    if !meta.is_dir() {
        return Err(refuse("not a folder (a link is not followed)".into()));
    }
    let rd = std::fs::read_dir(folder).map_err(|e| refuse(e.to_string()))?;
    let mut others = Vec::new();
    let mut has_entry = false;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let is_file = e.file_type().is_ok_and(|t| t.is_file());
        if name == ENTRY_FILE && is_file {
            has_entry = true;
        } else {
            others.push(name);
        }
    }
    if !others.is_empty() {
        others.sort();
        return Err(refuse(format!(
            "only {ENTRY_FILE} may be in the folder (data only); found: {}",
            others.join(", ")
        )));
    }
    if !has_entry {
        return Err(refuse(format!("no {ENTRY_FILE}")));
    }
    let file = folder.join(ENTRY_FILE);
    let len = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    if len > MAX_ENTRY_BYTES {
        return Err(refuse(format!("{ENTRY_FILE} is larger than 256 kB")));
    }
    let text = std::fs::read_to_string(&file).map_err(|e| refuse(e.to_string()))?;
    parse_user_entry(&text, id)
}

/// Parses and validates the text of a user entry whose folder is `id`.
/// Pure (reads only the shipped catalogue): also what a proposed entry is
/// checked with before it is saved.
pub fn parse_user_entry(text: &str, id: &str) -> Result<Manifest, Refusal> {
    let mut m: Manifest = toml::from_str(text).map_err(|e| (e.to_string(), None))?;
    let keep = |r: String, m: &Manifest| -> Refusal { (r, Some(Box::new(m.clone()))) };
    if m.id != id {
        return Err(keep(
            format!("its id {:?} is not its folder's name {id:?}", m.id),
            &m,
        ));
    }
    if crate::tts_models::BUILT_IN.iter().any(|(d, _)| *d == m.id)
        || crate::tts_models::SHIPPED.iter().any(|s| s.dir == m.id)
    {
        return Err(keep(
            format!("{:?} is the id of an entry shipped with the app", m.id),
            &m,
        ));
    }
    if m.engine != EngineKind::PythonHost {
        return Err(keep(
            format!(
                "engine {:?}: a user entry is run by the python-host kind (the {} kind runs only its shipped entry)",
                m.engine.as_str(),
                m.engine.as_str()
            ),
            &m,
        ));
    }
    let Some(adapter) = m.adapter.clone() else {
        return Err(keep(
            "adapter is required: the shipped python-host entry whose adapter it reuses".into(),
            &m,
        ));
    };
    let Some(base) = crate::tts_models::manifest(&adapter).filter(|b| b.shipped().is_some()) else {
        return Err(keep(
            format!("adapter {adapter:?} is not a python-host entry shipped with the app"),
            &m,
        ));
    };
    // Configuration of the adapter's environment: its own, never another.
    match &m.python {
        None => m.python = base.python.clone(),
        Some(p) if Some(p) != base.python.as_ref() => {
            return Err(keep(
                format!("python differs from its adapter {adapter:?}'s, whose environment it uses"),
                &m,
            ));
        }
        Some(_) => {}
    }
    if m.environment.is_none() {
        m.environment = base.environment.clone();
    }
    if m.devices.is_empty() {
        m.devices = base.devices.clone();
    }
    for f in &m.files {
        let pinned = f.url.is_none()
            && f.repo.is_some()
            && f.revision
                .as_deref()
                .is_some_and(|r| r.len() == 40 && r.chars().all(|c| c.is_ascii_hexdigit()));
        if !pinned {
            return Err(keep(
                format!(
                    "{}: a user entry's file comes from a Hugging Face repo at a pinned 40-character revision",
                    f.path
                ),
                &m,
            ));
        }
    }
    if let Err(e) = m.validate() {
        return Err(keep(e, &m));
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A user entry reusing Pocket TTS's adapter for one more checkpoint.
    pub(crate) const ENTRY: &str = r#"
id = "pocket-tts-fr-community"
adapter = "pocket-tts"
name = "Pocket TTS French (community)"
description = "A community fine-tune of Pocket TTS's French model, run by the shipped Pocket TTS adapter."
upstream = ["https://huggingface.co/someone/pocket-tts-fr"]
engine_tag = "pocket-tts-fr-community-1"
profile_file = "voice.safetensors"
sample_rate = 24000
residency = "light"
[license]
code = "MIT"
code_url = "https://github.com/kyutai-labs/pocket-tts/blob/main/LICENSE"
weights = "CC-BY-4.0"
weights_url = "https://huggingface.co/someone/pocket-tts-fr"
commercial_use = true
[capabilities]
clones = false
needs_transcript = false
languages = ["fr"]
streaming = false
speed = false
[[presets]]
id = "fr-a"
name = "A"
language = "fr"
[[files]]
path = "languages/fr/model.safetensors"
repo = "someone/pocket-tts-fr"
revision = "0123456789abcdef0123456789abcdef01234567"
size = 3
sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
[memory]
source = "unknown"
"#;

    fn write(root: &Path, id: &str, files: &[(&str, &str)]) {
        let d = dir(root).join(id);
        std::fs::create_dir_all(&d).unwrap();
        for (name, text) in files {
            std::fs::write(d.join(name), text).unwrap();
        }
    }

    #[test]
    fn a_valid_entry_takes_its_adapters_environment() {
        let m = parse_user_entry(ENTRY, "pocket-tts-fr-community").unwrap();
        let base = crate::tts_models::manifest("pocket-tts").unwrap();
        assert_eq!(m.python, base.python);
        assert_eq!(m.devices, base.devices);
        assert_eq!(m.environment, base.environment);
        assert_eq!(m.shipped().map(|s| s.dir), Some("pocket-tts"));
        assert_eq!(
            m.env_dir(Path::new("/r")),
            Path::new("/r/python-envs/pocket-tts")
        );
        assert_eq!(
            m.model_dir(Path::new("/r/models")),
            Path::new("/r/models/tts/pocket-tts-fr-community")
        );
    }

    #[test]
    fn invalid_entries_say_why() {
        let id = "pocket-tts-fr-community";
        let cases: Vec<(String, &str)> = vec![
            (
                ENTRY.replacen("adapter = \"pocket-tts\"\n", "", 1),
                "adapter is required",
            ),
            (
                ENTRY.replacen("adapter = \"pocket-tts\"", "adapter = \"nope\"", 1),
                "not a python-host entry shipped",
            ),
            (
                ENTRY.replacen(
                    "adapter = \"pocket-tts\"",
                    "adapter = \"pocket-tts\"\nengine = \"zonos-server\"",
                    1,
                ),
                "runs only its shipped entry",
            ),
            (
                ENTRY.replacen(
                    "revision = \"0123456789abcdef0123456789abcdef01234567\"",
                    "revision = \"main\"",
                    1,
                ),
                "pinned 40-character revision",
            ),
            (
                ENTRY.replacen(
                    "sha256 = \"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"",
                    "sha256 = \"\"",
                    1,
                ),
                "SHA-256",
            ),
            (
                ENTRY.replacen(
                    "weights_url = \"https://huggingface.co/someone/pocket-tts-fr\"",
                    "weights_url = \"\"",
                    1,
                ),
                "licence",
            ),
            (
                ENTRY.replacen(
                    "residency = \"light\"",
                    "residency = \"light\"\npython = { range = \">=3.9\", managed = \"3.9\" }",
                    1,
                ),
                "python differs",
            ),
            (ENTRY.replacen("size = 3", "size = 0", 1), "no size"),
        ];
        for (text, why) in cases {
            let (reason, _) = parse_user_entry(&text, id).unwrap_err();
            assert!(reason.contains(why), "{why:?} not in {reason:?}");
        }
        let (reason, _) = parse_user_entry(ENTRY, "other-folder").unwrap_err();
        assert!(reason.contains("folder"), "{reason}");
        let shipped = ENTRY.replacen("id = \"pocket-tts-fr-community\"", "id = \"kokoro\"", 1);
        let (reason, _) = parse_user_entry(&shipped, "kokoro").unwrap_err();
        assert!(reason.contains("shipped"), "{reason}");
        let built_in = ENTRY.replacen("id = \"pocket-tts-fr-community\"", "id = \"omnivoice\"", 1);
        assert!(parse_user_entry(&built_in, "omnivoice").is_err());
    }

    #[test]
    fn a_folder_holds_its_entry_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        assert_eq!(load(root), (Vec::new(), Vec::new()));
        write(root, "pocket-tts-fr-community", &[("entry.toml", ENTRY)]);
        let with_code = ENTRY.replace("pocket-tts-fr-community", "with-code");
        write(
            root,
            "with-code",
            &[("entry.toml", &with_code), ("adapter.py", "import os")],
        );
        write(root, "empty", &[]);
        std::fs::write(dir(root).join("README.txt"), "notes").unwrap();
        let (valid, listing) = load(root);
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].id, "pocket-tts-fr-community");
        let ids: Vec<(&str, bool)> = listing.iter().map(|e| (e.id.as_str(), e.valid)).collect();
        assert_eq!(
            ids,
            [
                ("empty", false),
                ("pocket-tts-fr-community", true),
                ("with-code", false)
            ]
        );
        let code = &listing[2];
        assert!(code.reason.as_deref().unwrap().contains("adapter.py"));
        assert_eq!(code.name.as_deref(), None);
        assert!(
            listing[0]
                .reason
                .as_deref()
                .unwrap()
                .contains("no entry.toml")
        );
        let v = serde_json::to_value(&listing[1]).unwrap();
        assert_eq!(v["adapter"], "pocket-tts");
        assert!(v.get("reason").is_none());
    }
}
