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

//! Generated audios, one list for all voices: `<root>/<id>.wav` plus
//! `<root>/<id>.json` (its metadata). Each entry keeps a snapshot of the
//! voice it was spoken with, so it still reads right once that voice is
//! renamed or deleted.
//!
//! The JSON is written last, atomically, and removed first, so an entry
//! exists exactly when its JSON does: a crash mid-generation leaves only a
//! WAV without metadata, which is ignored. An entry whose WAV was deleted by
//! hand is dropped from the list.
//!
//! The WAVs are mono 16-bit at the model's rate (24 kHz for OmniVoice,
//! 44.1 kHz for ZONOS3-Mini); playback resamples to the device and export
//! copies the file as is, so nothing here depends on the rate.
//!
//! Every function here does blocking file I/O.

use cs_engine::ModelId;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// `GeneratedClip` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedClip {
    pub id: String,
    pub text: String,
    pub duration_secs: f32,
    /// Unix time in milliseconds.
    pub created_at: u64,
    pub voice_id: String,
    /// The voice's name and language when the audio was generated.
    pub voice_name: String,
    pub language: String,
    /// The model that generated it. Entries saved before models existed
    /// have none: they are OmniVoice audios, hence the default. A model
    /// this version no longer ships keeps its id (`ModelId::retired`).
    #[serde(default, deserialize_with = "model_or_retired")]
    pub model: ModelId,
    /// Seconds making it took (the whole call, a model load included);
    /// absent for audio made before it was timed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation_secs: Option<f64>,
}

/// A clip is a record of what was made: one made by a model since removed
/// from the catalogue stays listed under that model's id. An id no version
/// shipped (a newer one's) still fails, and the clip is skipped.
fn model_or_retired<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ModelId, D::Error> {
    let id = String::deserialize(d)?;
    id.parse()
        .ok()
        .or_else(|| ModelId::retired(&id))
        .ok_or_else(|| serde::de::Error::custom(format!("unknown model {id:?}")))
}

/// Ids become file names: keep them to `[0-9a-z-]`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase() || b == b'-')
}

pub struct GeneratedStore {
    root: PathBuf,
}

impl GeneratedStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.root
    }

    /// The WAV of entry `id`, or `None` for an id that cannot be ours.
    pub fn wav_path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.root.join(format!("{id}.wav")))
    }

    fn json_path(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }

    /// Reserves a new id (derived from `now_ms`, unique in the directory) and
    /// returns it with the path the WAV must be written to.
    pub fn reserve(&self, now_ms: u64) -> io::Result<(String, PathBuf)> {
        let dir = &self.root;
        std::fs::create_dir_all(dir)?;
        for n in 0u32.. {
            let id = if n == 0 {
                format!("{now_ms}")
            } else {
                format!("{now_ms}-{n}")
            };
            // Never reuse the id of an entry whose WAV was deleted by hand:
            // a new WAV would bring its old metadata back.
            if self.json_path(&id).exists() {
                continue;
            }
            let wav = dir.join(format!("{id}.wav"));
            // create_new: two reservations cannot get the same id.
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&wav)
            {
                Ok(_) => return Ok((id, wav)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        unreachable!("u32 ids exhausted")
    }

    /// Makes the entry visible, once its WAV is complete.
    pub fn commit(&self, clip: &GeneratedClip) -> io::Result<()> {
        let path = self.json_path(&clip.id);
        let data = serde_json::to_vec_pretty(clip).map_err(io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, &path)
    }

    /// All entries, newest first. Unreadable entries are skipped.
    pub fn list(&self) -> io::Result<Vec<GeneratedClip>> {
        let dir = &self.root;
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(clip) = std::fs::read(&path)
                .ok()
                .and_then(|d| serde_json::from_slice::<GeneratedClip>(&d).ok())
            else {
                log::warn!("ignoring unreadable {}", path.display());
                continue;
            };
            // The file name is the id: a JSON copied or edited by hand must
            // not point elsewhere.
            let named = path.file_stem().and_then(|s| s.to_str()) == Some(clip.id.as_str());
            let has_wav = self.wav_path(&clip.id).is_some_and(|w| w.is_file());
            if named && has_wav {
                out.push(clip);
            }
        }
        out.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(out)
    }

    /// Removes an entry; parts already gone are not an error.
    pub fn delete(&self, id: &str) -> io::Result<()> {
        let Some(wav) = self.wav_path(id) else {
            return Ok(());
        };
        remove_file(&self.json_path(id))?;
        remove_file(&wav)
    }
}

/// Deletes a file; one that is already gone is not an error.
pub fn remove_file(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(store: &GeneratedStore, voice: &str, text: &str, at: u64) -> GeneratedClip {
        let (id, wav) = store.reserve(at).unwrap();
        std::fs::write(&wav, b"RIFF....WAVE").unwrap();
        let clip = GeneratedClip {
            id,
            text: text.into(),
            duration_secs: 1.5,
            created_at: at,
            voice_id: voice.into(),
            voice_name: format!("Voice {voice}"),
            language: voice.into(),
            model: ModelId::Omnivoice,
            generation_secs: None,
        };
        store.commit(&clip).unwrap();
        clip
    }

    fn ids(list: Vec<GeneratedClip>) -> Vec<String> {
        list.into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn add_list_delete_and_persist() {
        let dir = tempfile::tempdir().unwrap();
        let store = GeneratedStore::new(dir.path());
        assert!(store.list().unwrap().is_empty());
        let a = add(&store, "fr", "Bonjour", 1_000);
        let b = add(&store, "fr", "Salut", 2_000);
        // Same text and same millisecond: still a new entry with its own id.
        let c = add(&store, "fr", "Salut", 2_000);
        assert_ne!(b.id, c.id);
        // One list for every voice.
        let d = add(&store, "de", "Hallo", 3_000);
        assert_eq!(
            ids(store.list().unwrap()),
            [d.id.clone(), c.id.clone(), b.id.clone(), a.id.clone()]
        );
        // A new store over the same directory sees the same entries.
        let reopened = GeneratedStore::new(dir.path());
        assert_eq!(reopened.list().unwrap()[3], a);
        assert_eq!(reopened.list().unwrap()[0].voice_name, "Voice de");

        store.delete(&b.id).unwrap();
        assert_eq!(ids(store.list().unwrap()), [d.id.clone(), c.id, a.id]);
        assert!(!store.wav_path(&b.id).unwrap().exists());
        store.delete(&b.id).unwrap(); // already gone
        store.delete("../../etc").unwrap(); // not an id: nothing to do
    }

    #[test]
    fn tolerates_partial_and_corrupt_entries() {
        let dir = tempfile::tempdir().unwrap();
        let store = GeneratedStore::new(dir.path());
        let kept = add(&store, "fr", "ok", 5);

        // WAV deleted by hand: the entry disappears.
        let gone = add(&store, "fr", "gone", 6);
        std::fs::remove_file(store.wav_path(&gone.id).unwrap()).unwrap();
        // Crash mid-generation: a WAV without metadata is ignored.
        let (_orphan, wav) = store.reserve(7).unwrap();
        std::fs::write(wav, b"RIFF").unwrap();
        // Corrupt metadata, a stray temp file, a JSON that names another id.
        let root = dir.path();
        std::fs::write(root.join("8.json"), b"{oops").unwrap();
        std::fs::write(root.join("8.wav"), b"RIFF").unwrap();
        std::fs::write(root.join("9.json.tmp"), b"{").unwrap();
        let mut forged = kept.clone();
        forged.id = "10".into();
        std::fs::write(root.join("11.json"), serde_json::to_vec(&forged).unwrap()).unwrap();
        std::fs::write(root.join("11.wav"), b"RIFF").unwrap();

        assert_eq!(store.list().unwrap(), std::slice::from_ref(&kept));
        // The id of the entry whose WAV vanished is not handed out again.
        let (id, _) = store.reserve(6).unwrap();
        assert_ne!(id, gone.id);
        assert_eq!(store.list().unwrap(), std::slice::from_ref(&kept));
        // Deleting with the JSON already gone still removes the WAV.
        std::fs::remove_file(root.join(format!("{}.json", kept.id))).unwrap();
        store.delete(&kept.id).unwrap();
        assert!(!store.wav_path(&kept.id).unwrap().exists());
    }

    #[test]
    fn ids_are_file_name_safe() {
        assert!(valid_id("1795125000123"));
        assert!(valid_id("1795125000123-2"));
        assert!(!valid_id(""));
        assert!(!valid_id("../x"));
        assert!(!valid_id("a/b"));
        assert!(!valid_id("A"));
        assert!(GeneratedStore::new("/x").wav_path("..").is_none());
    }

    #[test]
    fn serialises_like_api_ts() {
        let c = GeneratedClip {
            id: "1".into(),
            text: "t".into(),
            duration_secs: 2.5,
            created_at: 42,
            voice_id: "v".into(),
            voice_name: "Ma voix".into(),
            language: "fr".into(),
            model: ModelId::Zonos3Mini,
            generation_secs: None,
        };
        assert_eq!(
            serde_json::to_string(&c).unwrap(),
            r#"{"id":"1","text":"t","durationSecs":2.5,"createdAt":42,"voiceId":"v","voiceName":"Ma voix","language":"fr","model":"zonos3-mini"}"#
        );
        // Timed: how long making it took.
        let timed = GeneratedClip {
            generation_secs: Some(3.25),
            ..c.clone()
        };
        assert!(
            serde_json::to_string(&timed)
                .unwrap()
                .ends_with(r#""generationSecs":3.25}"#)
        );
    }

    /// A clip of a model removed from the catalogue stays listed under its
    /// id; one of a model no version shipped is skipped.
    #[test]
    fn a_retired_model_keeps_its_clips() {
        let dir = tempfile::tempdir().unwrap();
        let store = GeneratedStore::new(dir.path());
        for (id, model) in [("5", "qwen3-tts-base-0.6b"), ("6", "future-model")] {
            std::fs::write(
                dir.path().join(format!("{id}.json")),
                format!(
                    r#"{{"id":"{id}","text":"Bonjour","durationSecs":1.5,"createdAt":{id},"voiceId":"v","voiceName":"Ma voix","language":"fr","model":"{model}"}}"#
                ),
            )
            .unwrap();
            std::fs::write(dir.path().join(format!("{id}.wav")), b"RIFF").unwrap();
        }
        let list = store.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "5");
        assert_eq!(list[0].model.as_str(), "qwen3-tts-base-0.6b");
        assert!(list[0].model.entry().is_none());
        assert!(
            serde_json::to_string(&list[0])
                .unwrap()
                .contains(r#""model":"qwen3-tts-base-0.6b""#)
        );
    }

    #[test]
    fn entries_from_before_models_are_omnivoice() {
        let dir = tempfile::tempdir().unwrap();
        let store = GeneratedStore::new(dir.path());
        // As committed by the version without models.
        std::fs::write(
            dir.path().join("7.json"),
            br#"{"id":"7","text":"Bonjour","durationSecs":1.5,"createdAt":7,"voiceId":"v","voiceName":"Ma voix","language":"fr"}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("7.wav"), b"RIFF").unwrap();
        let mut zonos = add(&store, "fr", "Salut", 8);
        zonos.model = ModelId::Zonos3Mini;
        store.commit(&zonos).unwrap();

        let list = store.list().unwrap();
        assert_eq!(
            list.iter()
                .map(|c| (c.id.as_str(), c.model))
                .collect::<Vec<_>>(),
            [
                (zonos.id.as_str(), ModelId::Zonos3Mini),
                ("7", ModelId::Omnivoice)
            ]
        );
    }
}
