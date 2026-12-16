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

//! What the engine keeps on disk under the app root, with the space each
//! item uses (`Artifact` in api.ts). The app adds its own rows (generated
//! audio, settings) with [`Artifact::measure`].
//!
//! Sizes are the sum of file lengths, walked without following symlinks: a
//! venv links to its base interpreter, which is not ours and may be huge.
//! Files shared between the uv cache and the venv (APFS clones, hard links)
//! are counted in both, so a total can exceed the space really used.

use crate::llm::{LLM_DIR, LLM_MODELS, LlamaRuntime};
use crate::models::{ModelStore, OMNIVOICE, ZONOS3_MINI};
use crate::pyenv::PythonEnv;
use crate::stt::{STT_MODELS, SttFamily};
use crate::zonos::Runtime;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// `ArtifactKind` in api.ts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArtifactKind {
    Model,
    Runtime,
    UserData,
    Cache,
}

/// `Artifact` in api.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    /// `ArtifactId` in api.ts: the UI names the row from it.
    pub id: String,
    pub kind: ArtifactKind,
    /// Absolute. Lossy on non-UTF-8 paths, which the app never creates.
    pub path: String,
    /// Complete and usable. For plain data (voices, caches): present.
    pub installed: bool,
    /// `None` when nothing is at `path`; a partial download has a size and
    /// `installed: false`.
    pub bytes: Option<u64>,
    /// The download memory only: the links it remembers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sources: Option<usize>,
    /// The download memory only: one video alone is over the cap (kept
    /// until it is replaced).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_cap: Option<bool>,
    /// A runtime chosen per machine (audio.cpp): the build installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<RuntimeBuild>,
}

/// The build of a runtime in place, as the Artifacts screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeBuild {
    /// Its `--backend`: `cuda`, `vulkan`, `metal` or `cpu`.
    pub backend: String,
    /// Upstream's name for it; empty for a local build.
    pub variant: String,
    /// Pinned but never run by us on such a machine.
    pub untested: bool,
}

impl Artifact {
    /// Measures `path` (blocking: walks the whole tree). `installed: None`
    /// means "installed when present".
    pub fn measure(id: &str, kind: ArtifactKind, path: &Path, installed: Option<bool>) -> Self {
        let bytes = disk_usage(path);
        Self {
            id: id.to_string(),
            kind,
            path: path.to_string_lossy().into_owned(),
            installed: installed.unwrap_or(bytes.is_some()),
            bytes,
            sources: None,
            over_cap: None,
            build: None,
        }
    }
}

/// Sum of the lengths of the files at or under `path`, `None` if nothing is
/// there. Symlinks inside are not followed and count for nothing; `path`
/// itself is followed (a heavy folder the user put in a models folder is a
/// link: `data_location`). Unreadable entries are skipped rather than
/// failing the walk: an approximate size is more useful than none.
/// Blocking.
pub fn disk_usage(path: &Path) -> Option<u64> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log::debug!("disk usage: cannot stat {}: {e}", path.display());
            return Some(0);
        }
    };
    if !meta.is_dir() {
        return Some(if meta.is_file() { meta.len() } else { 0 });
    }
    // Iterative: a venv is deep enough that recursion is not worth the risk.
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) => {
                log::debug!("disk usage: cannot list {}: {e}", dir.display());
                continue;
            }
        };
        for entry in entries.flatten() {
            // DirEntry::file_type and ::metadata do not traverse symlinks.
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                total += entry.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    Some(total)
}

/// Where the engine's things live. Built by `Engine::artifacts` from the
/// same objects the engine uses, so paths cannot drift.
pub(crate) struct Layout<'a> {
    pub root: &'a Path,
    pub pyenv: &'a PythonEnv,
    pub zonos_runtime: &'a Runtime,
    pub chatterbox_runtime: &'a Runtime,
    pub audiocpp_runtime: &'a crate::audiocpp::AudiocppRuntime,
    pub llama_runtime: &'a LlamaRuntime,
    pub voices: &'a Path,
    pub yt_dlp: &'a Path,
    /// Whether any cleaner is installed; `None` when the build offers none.
    pub cleaners: Option<bool>,
    /// Whether any manifest voice model (`tts_models`) is installed.
    pub tts_models: bool,
    /// The download memory's figures (`None`: not listed).
    pub downloads: Option<crate::downloads::Summary>,
}

/// Every engine artifact, in display order. Models and runtimes are always
/// listed (absent ones with no size); helpers the app only downloads when
/// the machine lacks them (uv, Python, yt-dlp) and the caches only when
/// present. Blocking.
pub(crate) fn scan(l: &Layout<'_>) -> Vec<Artifact> {
    use ArtifactKind::*;
    let models = ModelStore::new(l.root.join("models"));
    let mut out = vec![Artifact::measure(
        "omnivoice-model",
        Model,
        &models.dir(&OMNIVOICE),
        Some(models.is_complete(&OMNIVOICE)),
    )];
    // Every speech-to-text file of a family, installed or partial, lives in
    // the family's folder; a row is installed when at least one model of
    // its family is (the per-model state is `listSttModels`).
    for family in SttFamily::ALL {
        out.push(Artifact::measure(
            stt_artifact_id(family),
            Model,
            &models.root().join(family.dir()),
            Some(
                STT_MODELS
                    .iter()
                    .any(|m| m.family == family && m.installed_in(models.root()))
                    || (family == SttFamily::Whisper
                        && crate::stt::online::list(models.root())
                            .iter()
                            .any(|m| m.installed_in(models.root()))),
            ),
        ));
    }
    out.extend([
        // The hands-free speech detector, a single small file.
        Artifact::measure(
            "vad-model",
            Model,
            &models.root().join(crate::stt::vad::VAD_DIR),
            Some(crate::stt::vad::vad_installed(models.root())),
        ),
        Artifact::measure(
            "zonos3-mini-model",
            Model,
            &models.dir(&ZONOS3_MINI),
            Some(models.is_complete(&ZONOS3_MINI)),
        ),
        Artifact::measure(
            "chatterbox-model",
            Model,
            &models.dir(&crate::models::CHATTERBOX),
            Some(models.is_complete(&crate::models::CHATTERBOX)),
        ),
        Artifact::measure(
            "audiocpp-model",
            Model,
            &crate::models::AUDIOCPP
                .first()
                .and_then(|(_, s)| models.dir(s).parent().map(Path::to_path_buf))
                .unwrap_or_default(),
            Some(
                crate::models::AUDIOCPP
                    .iter()
                    .any(|(_, s)| models.is_complete(s)),
            ),
        ),
        // Every language model file, installed or partial; installed when
        // at least one model is (per model: `listLlmModels`).
        Artifact::measure(
            "llm-model",
            Model,
            &models.root().join(LLM_DIR),
            Some(LLM_MODELS.iter().any(|m| m.installed_in(models.root()))),
        ),
    ]);
    // The reference cleaners' models, one folder each under `cleaners/`;
    // installed when at least one cleaner is.
    if let Some(installed) = l.cleaners {
        out.push(Artifact::measure(
            "cleaner-model",
            Model,
            &models.root().join(crate::clean::CLEANERS_DIR),
            Some(installed),
        ));
    }
    // The voice separators and Sortformer: listed when on disk (the
    // speaker model has its own row, `Engine::artifacts`).
    for (id, dir) in [
        ("separator-model", "separators"),
        ("diarize-model", crate::isolate::sortformer::DIR),
    ] {
        let d = models.root().join(dir);
        if d.exists() {
            out.push(Artifact::measure(id, Model, &d, Some(true)));
        }
    }
    // The manifest voice models' files, one folder each under `tts/`.
    out.push(Artifact::measure(
        "tts-models",
        Model,
        &models.root().join("tts"),
        Some(l.tts_models),
    ));
    out.extend([
        // The whole sidecar project: the venv plus the embedded script and
        // lock, which are a few kB.
        Artifact::measure(
            "python-env",
            Runtime,
            &l.pyenv.project_dir(),
            Some(l.pyenv.is_ready()),
        ),
    ]);
    // Their Python environments, one each under `python-envs/`.
    out.push(Artifact::measure(
        "tts-envs",
        Runtime,
        &l.root.join("python-envs"),
        Some(l.tts_models),
    ));
    let uv = l.pyenv.bundled_uv_path();
    if uv.exists() {
        out.push(Artifact::measure("uv", Runtime, &uv, None));
    }
    let python = l.pyenv.managed_python_dir();
    if has_managed_python(&python) {
        out.push(Artifact::measure("python", Runtime, &python, None));
    }
    out.push(Artifact::measure(
        "zonos3-mini-runtime",
        Runtime,
        l.zonos_runtime.dir(),
        Some(l.zonos_runtime.is_installed()),
    ));
    out.push(Artifact::measure(
        "chatterbox-runtime",
        Runtime,
        l.chatterbox_runtime.dir(),
        Some(l.chatterbox_runtime.is_installed()),
    ));
    let mut audiocpp = Artifact::measure(
        "audiocpp-runtime",
        Runtime,
        l.audiocpp_runtime.dir(),
        Some(l.audiocpp_runtime.is_installed()),
    );
    if audiocpp.installed {
        let variant = l.audiocpp_runtime.variant();
        audiocpp.build = l.audiocpp_runtime.backend().map(|backend| RuntimeBuild {
            backend,
            variant: variant.map_or("", |v| v.id).to_string(),
            untested: variant.is_some_and(|v| !v.ran),
        });
    }
    out.push(audiocpp);
    out.push(Artifact::measure(
        "llama-runtime",
        Runtime,
        l.llama_runtime.dir(),
        Some(l.llama_runtime.is_installed()),
    ));
    if l.yt_dlp.exists() {
        out.push(Artifact::measure("yt-dlp", Runtime, l.yt_dlp, None));
    }
    // The user's model catalogue entries: listed once the folder exists.
    let catalogue = crate::catalogue::dir(l.root);
    if catalogue.exists() {
        out.push(Artifact::measure("catalogue", UserData, &catalogue, None));
    }
    // The durable timings of clones and generations (`stats`).
    let stats = l.root.join("stats");
    if stats.exists() {
        let mut row = Artifact::measure("stats", UserData, &stats, None);
        row.installed = true;
        out.push(row);
    }
    // Voices are always listed: "none yet" is worth seeing.
    let mut voices = Artifact::measure("voices", UserData, l.voices, None);
    voices.installed = true;
    out.push(voices);
    // The download memory (videos' audio, isolated voices, its index):
    // listed when present, with how many links it remembers.
    let downloads = l.root.join(crate::downloads::DIR);
    if downloads.exists() {
        let mut row = Artifact::measure("downloads", Cache, &downloads, None);
        if let Some(s) = l.downloads {
            row.sources = Some(s.sources);
            row.over_cap = Some(s.over_cap);
        }
        out.push(row);
    }
    // uv's package cache, yt-dlp's and the sidecar's library caches (see
    // `sidecar_env`) live here.
    let cache = l.root.join("cache");
    if cache.exists() {
        out.push(Artifact::measure("cache", Cache, &cache, None));
    }
    out
}

/// `ArtifactId` in api.ts of a speech-to-text family's folder.
fn stt_artifact_id(family: SttFamily) -> &'static str {
    match family {
        SttFamily::Whisper => "whisper-model",
        SttFamily::Parakeet => "parakeet-model",
        SttFamily::Qwen3Asr => "qwen3-asr-model",
        SttFamily::Voxtral => "voxtral-model",
        SttFamily::Nemotron => "nemotron-model",
        SttFamily::Cohere => "cohere-model",
        SttFamily::Granite => "granite-model",
        SttFamily::CanaryQwen => "canary-qwen-model",
    }
}

/// uv creates `python/` with only its lock and temp files (dot-names) even
/// when it uses a system interpreter; an interpreter it downloaded is a
/// `cpython-…` folder.
fn has_managed_python(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|rd| {
        rd.flatten()
            .any(|e| !e.file_name().to_string_lossy().starts_with('.'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, EngineOptions};

    fn write(path: &Path, len: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7u8; len]).unwrap();
    }

    #[test]
    fn disk_usage_sums_files_and_skips_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tmp.path().join("outside");
        write(&outside.join("huge.bin"), 10_000);
        let d = tmp.path().join("d");
        write(&d.join("a.bin"), 100);
        write(&d.join("sub/b.bin"), 20);
        write(&d.join("sub/deeper/c.bin"), 3);
        std::fs::create_dir_all(d.join("empty")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("huge.bin"), d.join("link.bin")).unwrap();
            std::os::unix::fs::symlink(&outside, d.join("sub/linkdir")).unwrap();
            // A loop would hang a walk that followed links.
            std::os::unix::fs::symlink(&d, d.join("sub/deeper/loop")).unwrap();
        }
        assert_eq!(disk_usage(&d), Some(123));
        assert_eq!(disk_usage(&d.join("a.bin")), Some(100));
        assert_eq!(disk_usage(&d.join("empty")), Some(0));
        assert_eq!(disk_usage(&tmp.path().join("missing")), None);
        // The path asked about is followed (a heavy folder that is a link).
        #[cfg(unix)]
        assert_eq!(disk_usage(&d.join("link.bin")), Some(10_000));
    }

    #[cfg(unix)]
    #[test]
    fn disk_usage_skips_unreadable_directories() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("d");
        write(&d.join("a.bin"), 5);
        write(&d.join("locked/b.bin"), 7);
        let locked = d.join("locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads everything; the point is only that nothing fails.
        let n = disk_usage(&d);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(n, Some(5) | Some(12)), "{n:?}");
    }

    fn row<'a>(rows: &'a [Artifact], id: &str) -> &'a Artifact {
        rows.iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("no row {id}: {rows:?}"))
    }

    #[tokio::test]
    async fn fresh_root_lists_models_and_runtimes_as_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(tmp.path(), EngineOptions::default());
        let rows = engine.artifacts().await.unwrap();
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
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
                // A speaker model is registered (CAM++): its row is listed.
                "speaker-model",
            ]
        );
        for r in rows.iter().filter(|row| row.id != "voices") {
            assert!(!r.installed && r.bytes.is_none(), "{r:?}");
            assert!(Path::new(&r.path).starts_with(tmp.path()), "{r:?}");
        }
        let voices = row(&rows, "voices");
        assert!(voices.installed && voices.bytes.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn lists_what_is_on_disk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let engine = Engine::new(&root, EngineOptions::default());

        // A partial OmniVoice download: a size, not installed.
        write(&root.join("models/omnivoice/model.safetensors.part"), 1000);
        // A ready venv on a base interpreter outside the root, which must
        // not be counted.
        let base = tmp.path().join("base/bin/python3.12");
        write(&base, 50_000);
        let env = engine.python_env();
        write(&env.venv_dir().join("lib/site.py"), 300);
        std::fs::create_dir_all(env.python_path().parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&base, env.python_path()).unwrap();
        std::fs::write(
            env.venv_dir().join("pyvenv.cfg"),
            format!("home = {}\n", base.parent().unwrap().display()),
        )
        .unwrap();
        std::fs::write(
            env.project_dir().join(".installed"),
            format!(
                "{}\n{}\n3.12.13\nsystem\n",
                PythonEnv::deps_hash(),
                base.display()
            ),
        )
        .unwrap();
        // Downloaded helpers, a downloaded Python, caches, voices.
        write(&env.bundled_uv_path(), 40);
        write(&root.join("python/cpython-3.12-macos/bin/python3"), 60);
        write(&engine.media().bundled_yt_dlp_path(), 70);
        write(&root.join("cache/uv/wheel.whl"), 80);
        write(&root.join("cache/media/x.m4a"), 9);
        write(&root.join("downloads/media/aqz-KE-bpKQ.m4a"), 5);
        write(&root.join("voices/abc/voice.pt"), 11);
        write(&root.join("voices/abc/voice.json"), 2);

        let rows = engine.artifacts().await.unwrap();
        let ids: Vec<_> = rows.iter().map(|r| r.id.as_str()).collect();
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
                "uv",
                "python",
                "zonos3-mini-runtime",
                "chatterbox-runtime",
                "audiocpp-runtime",
                "llama-runtime",
                "yt-dlp",
                "voices",
                "downloads",
                "cache",
                "speaker-model",
            ]
        );
        let dl = row(&rows, "downloads");
        assert_eq!(
            (dl.bytes, dl.sources, dl.over_cap),
            (Some(5), Some(0), Some(false))
        );
        assert_eq!(
            serde_json::to_value(dl).unwrap()["sources"],
            serde_json::json!(0)
        );
        let omni = row(&rows, "omnivoice-model");
        assert_eq!((omni.installed, omni.bytes), (false, Some(1000)));
        assert_eq!(
            omni.path,
            root.join("models/omnivoice").to_string_lossy().as_ref()
        );
        let py = row(&rows, "python-env");
        assert!(py.installed, "{py:?}");
        let marker = std::fs::metadata(env.project_dir().join(".installed"))
            .unwrap()
            .len();
        let cfg = std::fs::metadata(env.venv_dir().join("pyvenv.cfg"))
            .unwrap()
            .len();
        assert_eq!(py.bytes, Some(300 + marker + cfg));
        assert_eq!(row(&rows, "uv").bytes, Some(40));
        assert_eq!(row(&rows, "python").bytes, Some(60));
        assert_eq!(row(&rows, "yt-dlp").bytes, Some(70));
        assert_eq!(row(&rows, "voices").bytes, Some(13));
        assert_eq!(row(&rows, "cache").bytes, Some(89));
        assert!(row(&rows, "cache").installed);
        let rt = row(&rows, "zonos3-mini-runtime");
        assert_eq!((rt.installed, rt.bytes), (false, None));
    }

    #[tokio::test]
    async fn the_cleaner_row_is_the_cleaners_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let engine = Engine::new(root, EngineOptions::default());
        let cleaner = |rows: &[Artifact]| row(rows, "cleaner-model").clone();
        let model = root.join("models/cleaners/deepfilternet3/DeepFilterNet3_onnx.tar.gz");
        // A partial download: a size, not installed.
        write(&model.with_extension("gz.part"), 1000);
        let r = cleaner(&engine.artifacts().await.unwrap());
        assert_eq!((r.installed, r.bytes), (false, Some(1000)));
        assert_eq!(
            r.path,
            root.join("models").join("cleaners").to_string_lossy()
        );
        assert_eq!(r.kind, ArtifactKind::Model);
        // The model at its pinned size: installed.
        std::fs::remove_file(model.with_extension("gz.part")).unwrap();
        let f = std::fs::File::create(&model).unwrap();
        f.set_len(crate::clean::deepfilter::MODEL_FILE.size)
            .unwrap();
        let r = cleaner(&engine.artifacts().await.unwrap());
        assert_eq!(
            (r.installed, r.bytes),
            (true, Some(crate::clean::deepfilter::MODEL_FILE.size))
        );
        // Removed through the engine: gone.
        engine.remove_cleaner("deepfilternet3").await.unwrap();
        engine.remove_cleaner("deepfilternet3").await.unwrap();
        let r = cleaner(&engine.artifacts().await.unwrap());
        assert_eq!((r.installed, r.bytes), (false, Some(0)));
        assert!(matches!(
            engine.remove_cleaner("nope").await,
            Err(crate::error::EngineError::UnknownCleaner(_))
        ));
    }

    #[tokio::test]
    async fn whisper_row_counts_every_speech_to_text_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let engine = Engine::new(root, EngineOptions::default());
        let whisper = |rows: &[Artifact]| row(rows, "whisper-model").clone();
        // A partial download only: a size, not installed.
        write(&root.join("models/whisper/ggml-base.bin.part"), 700);
        let r = whisper(&engine.artifacts().await.unwrap());
        assert_eq!((r.installed, r.bytes), (false, Some(700)));
        assert_eq!(
            r.path,
            root.join("models").join("whisper").to_string_lossy()
        );
        // Two complete models (sparse, at their pinned sizes), the partial
        // one, and the manifest the single-model versions left.
        let mut total = 700;
        for id in ["whisper-small-q5_1", "whisper-medium"] {
            let m = crate::stt::stt_model(id).unwrap();
            std::fs::File::create(m.path_in(&root.join("models")))
                .unwrap()
                .set_len(m.file.size)
                .unwrap();
            total += m.file.size;
        }
        write(&root.join("models/whisper/.manifest.json"), 20);
        let r = whisper(&engine.artifacts().await.unwrap());
        assert_eq!((r.installed, r.bytes), (true, Some(total + 20)));
        // Parakeet files are counted in their own row, not in Whisper's.
        let parakeet = |rows: &[Artifact]| row(rows, "parakeet-model").clone();
        let p = parakeet(&engine.artifacts().await.unwrap());
        assert_eq!((p.installed, p.bytes), (false, None));
        assert_eq!(
            p.path,
            root.join("models").join("parakeet").to_string_lossy()
        );
        let m = crate::stt::stt_model("parakeet-tdt-0.6b-v3-q8_0").unwrap();
        let file = m.path_in(&root.join("models"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::File::create(&file)
            .unwrap()
            .set_len(m.file.size)
            .unwrap();
        write(
            &root.join("models/parakeet/parakeet-ultra-Q8_0.gguf.part"),
            5,
        );
        let rows = engine.artifacts().await.unwrap();
        let p = parakeet(&rows);
        assert_eq!((p.installed, p.bytes), (true, Some(m.file.size + 5)));
        assert_eq!(whisper(&rows).bytes, Some(total + 20));
    }

    #[test]
    fn python_dir_with_only_uv_bookkeeping_is_not_a_python() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("python");
        assert!(!has_managed_python(&d));
        write(&d.join(".lock"), 0);
        write(&d.join(".temp/x"), 0);
        assert!(!has_managed_python(&d));
        write(&d.join("cpython-3.12.13-macos-aarch64-none/bin/python3"), 1);
        assert!(has_managed_python(&d));
    }

    #[test]
    fn serialises_like_api_ts() {
        let a = Artifact {
            id: "voices".into(),
            kind: ArtifactKind::UserData,
            path: "/r/voices".into(),
            installed: true,
            bytes: None,
            sources: None,
            over_cap: None,
            build: None,
        };
        assert_eq!(
            serde_json::to_value(&a).unwrap(),
            serde_json::json!({
                "id": "voices",
                "kind": "user-data",
                "path": "/r/voices",
                "installed": true,
                "bytes": null,
            })
        );
    }
}
