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

//! `listArtifacts` and `revealPath` in api.ts: the engine's rows plus the
//! app's own files (generated audio, settings, references in progress).

use cs_engine::{Artifact, ArtifactKind};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};

/// `Artifacts` in api.ts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifacts {
    pub data_dir: String,
    pub items: Vec<Artifact>,
    pub total_bytes: u64,
}

/// The app's own places under the data directory (see `AppState`).
pub struct AppPaths<'a> {
    pub generated: &'a Path,
    pub recordings: &'a Path,
    pub settings: &'a Path,
    /// The owner's voice print and enrolment phrases (`owner/`).
    pub owner: &'a Path,
}

/// The app's rows. Generated audio is always listed, like voices; the
/// settings file only once saved. Reference WAVs only exist while a voice is
/// being created and their folder stays behind empty, so it is listed only
/// when it holds something. Blocking.
pub fn app_rows(p: &AppPaths<'_>) -> Vec<Artifact> {
    let mut generated = Artifact::measure("generated", ArtifactKind::UserData, p.generated, None);
    generated.installed = true;
    let mut out = vec![generated];
    if p.settings.exists() {
        out.push(Artifact::measure(
            "settings",
            ArtifactKind::UserData,
            p.settings,
            None,
        ));
    }
    // The owner's voice print, while there is one: "delete my voice print"
    // removes this whole folder.
    if p.owner.exists() {
        out.push(Artifact::measure(
            "owner-voice",
            ArtifactKind::UserData,
            p.owner,
            None,
        ));
    }
    let recordings = Artifact::measure("recordings", ArtifactKind::Cache, p.recordings, None);
    if recordings.bytes.unwrap_or(0) > 0 {
        out.push(recordings);
    }
    out
}

pub fn summarise(data_dir: &Path, items: Vec<Artifact>) -> Artifacts {
    Artifacts {
        data_dir: data_dir.to_string_lossy().into_owned(),
        total_bytes: items.iter().filter_map(|a| a.bytes).sum(),
        items,
    }
}

/// Only paths under the data directory may be revealed: the UI has no
/// reason to show anything else, and a webview bug should not be able to
/// point the file manager anywhere.
pub fn checked_reveal_path(data_dir: &Path, path: &str) -> Result<PathBuf> {
    let p = PathBuf::from(path);
    let inside = p.is_absolute()
        && p.starts_with(data_dir)
        && !p.components().any(|c| matches!(c, Component::ParentDir));
    if inside {
        Ok(p)
    } else {
        Err(Error::InvalidArgument(format!(
            "not a path of the app's data: {path}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs_engine::{Engine, EngineOptions};

    fn write(path: &Path, len: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![1u8; len]).unwrap();
    }

    #[test]
    fn lists_engine_and_app_rows_with_a_total() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let engine = Engine::new(root, EngineOptions::default());
        write(
            &root.join("models/whisper/ggml-large-v3-turbo-q5_0.bin.part"),
            500,
        );
        write(&root.join("voices/v1/voice.pt"), 30);
        write(&root.join("generated/1.wav"), 40);
        write(&root.join("generated/1.json"), 2);
        write(&root.join("settings.json"), 7);
        let (generated, recordings, settings) = (
            root.join("generated"),
            root.join("recordings"),
            root.join("settings.json"),
        );

        let mut items = tauri::async_runtime::block_on(engine.artifacts()).unwrap();
        items.extend(app_rows(&AppPaths {
            generated: &generated,
            recordings: &recordings,
            settings: &settings,
            owner: &root.join("owner"),
        }));
        let a = summarise(root, items);

        let ids: Vec<_> = a.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "omnivoice-model",
                "whisper-model",
                "parakeet-model",
                "qwen3-asr-model",
                "voxtral-model",
                "nemotron-model",
                "cohere-model",
                "granite-model",
                "canary-qwen-model",
                "vad-model",
                "zonos3-mini-model",
                "chatterbox-model",
                "audiocpp-model",
                "llm-model",
                "cleaner-model",
                "tts-models",
                "python-env",
                "tts-envs",
                "zonos3-mini-runtime",
                "chatterbox-runtime",
                "audiocpp-runtime",
                "llama-runtime",
                "voices",
                // The engine's speaker model (CAM++), listed after the voices.
                "speaker-model",
                "generated",
                "settings",
            ]
        );
        assert_eq!(a.total_bytes, 500 + 30 + 42 + 7);
        assert_eq!(a.data_dir, root.to_string_lossy());
        let whisper = &a.items[1];
        assert_eq!((whisper.installed, whisper.bytes), (false, Some(500)));

        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["totalBytes"], 579);
        assert_eq!(v["items"][19]["id"], "voices");
        assert_eq!(v["items"][19]["kind"], "user-data");
        assert!(v["dataDir"].is_string());
    }

    #[test]
    fn empty_generated_is_listed_without_size() {
        let tmp = tempfile::tempdir().unwrap();
        let recordings = tmp.path().join("recordings");
        std::fs::create_dir_all(&recordings).unwrap();
        let paths = AppPaths {
            generated: &tmp.path().join("generated"),
            recordings: &recordings,
            settings: &tmp.path().join("settings.json"),
            owner: &tmp.path().join("owner"),
        };
        // An empty recordings folder is left over, not worth a row.
        let rows = app_rows(&paths);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "generated");
        assert!(rows[0].installed && rows[0].bytes.is_none());

        write(&recordings.join("reference-1-0.wav"), 44);
        let rows = app_rows(&paths);
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["generated", "recordings"]);
        assert_eq!(rows[1].bytes, Some(44));
        assert_eq!(rows[1].kind, ArtifactKind::Cache);
    }

    #[test]
    fn only_data_paths_can_be_revealed() {
        // An absolute root on every platform.
        let root = std::env::temp_dir().join("app");
        let under = |rel: &str| root.join(rel).to_string_lossy().into_owned();
        let root_str = root.to_string_lossy().into_owned();
        assert!(checked_reveal_path(&root, &under("models/whisper")).is_ok());
        assert!(checked_reveal_path(&root, &root_str).is_ok());
        for bad in [
            under("../secret"),
            format!("{root_str}lication"),
            std::env::temp_dir().to_string_lossy().into_owned(),
            "models/whisper".to_string(),
            String::new(),
        ] {
            assert!(checked_reveal_path(&root, &bad).is_err(), "{bad}");
        }
    }
}
