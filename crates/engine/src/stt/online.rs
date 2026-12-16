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

//! Public Hugging Face Whisper ggml files. Only metadata is fetched before approval.
use super::{SttFamily, SttModelInfo};
use crate::{EngineError, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const OFFICIAL: &str = "ggerganov/whisper.cpp";

fn invalid(s: &str) -> EngineError {
    EngineError::Protocol(s.into())
}

fn part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 160
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn hex(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_source(repo: &str, file: &str) -> bool {
    repo.split('/').count() == 2
        && repo.split('/').all(part)
        && file.len() < 500
        && file.split('/').all(part)
        && file.ends_with(".bin")
}

fn model_id(repo: &str, commit: &str, file: &str) -> String {
    format!(
        "hf-{:x}",
        Sha256::digest(format!("{repo}/{commit}/{file}").as_bytes())
    )
}

pub fn source_page(m: &SttModelInfo) -> String {
    format!(
        "https://huggingface.co/{}/blob/{}/README.md",
        m.repo, m.revision
    )
}

#[derive(Deserialize)]
struct Repo {
    sha: String,
    #[serde(rename = "cardData")]
    card: Card,
    siblings: Vec<File>,
}
#[derive(Deserialize)]
struct Card {
    license: Option<String>,
}
#[derive(Deserialize)]
struct File {
    rfilename: String,
    lfs: Option<Lfs>,
}
#[derive(Deserialize)]
struct Lfs {
    sha256: String,
    size: u64,
}

/// A repo/file reference or a variant such as tiny.en-q5_1 from whisper.cpp.
pub async fn resolve(endpoint: &str, reference: &str) -> Result<SttModelInfo> {
    let (repo, file) = if let Some((repo, file)) = reference.split_once(':') {
        (repo, file.to_string())
    } else {
        let variant = reference.strip_prefix("whisper-").unwrap_or(reference);
        (OFFICIAL, format!("ggml-{variant}.bin"))
    };
    if !valid_source(repo, &file) {
        return Err(invalid(
            "Expected owner/repository:filename.bin or a Whisper variant such as tiny.en-q5_1.",
        ));
    }
    let network = |source| EngineError::Network {
        context: format!("reading model metadata for {repo}"),
        source,
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(25))
        .build()
        .map_err(network)?;
    let mut response = client
        .get(format!("{endpoint}/api/models/{repo}"))
        .query(&[("blobs", "true")])
        .send()
        .await
        .map_err(network)?
        .error_for_status()
        .map_err(network)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        if body.len() + chunk.len() > 8 * 1024 * 1024 {
            return Err(invalid("Repository metadata is too large."));
        }
        body.extend_from_slice(&chunk);
    }
    let meta: Repo = serde_json::from_slice(&body)
        .map_err(|_| invalid("No usable model card or file metadata."))?;
    let license = meta
        .card
        .license
        .filter(|l| part(l) && l != "unknown" && l != "other")
        .ok_or_else(|| invalid("The model card does not identify a specific licence."))?;
    let lfs = meta
        .siblings
        .into_iter()
        .find(|f| f.rfilename == file)
        .and_then(|f| f.lfs)
        .ok_or_else(|| {
            invalid(
                "No such ggml weight file with a published size and SHA-256 in this repository.",
            )
        })?;
    let label = file
        .rsplit('/')
        .next()
        .unwrap_or(&file)
        .trim_end_matches(".bin")
        .trim_start_matches("ggml-");
    let quantization = label
        .rsplit('-')
        .next()
        .filter(|q| q.starts_with('q') && q.contains('_'))
        .map(String::from);
    let english = label.split('-').any(|p| p.ends_with(".en"));
    let m = SttModelInfo {
        id: model_id(repo, &meta.sha, &file),
        name: format!("Whisper {label} ({repo})"),
        family: SttFamily::Whisper,
        repo: repo.into(),
        file,
        revision: meta.sha,
        bytes: lfs.size,
        sha256: Some(lfs.sha256),
        license,
        languages: english.then(|| vec!["en".into()]),
        // whisper.cpp's `.en` files are OpenAI's English-only checkpoints.
        optimised_for: if english {
            vec!["en".into()]
        } else {
            Vec::new()
        },
        cautions: Vec::new(),
        forces_language: !english,
        size_class: None,
        quantization,
        attribution: Some(repo.into()),
        installed: false,
        active: false,
        is_default: false,
    };
    if !valid(&m) {
        return Err(invalid("Invalid pinned revision, file size or SHA-256."));
    }
    Ok(m)
}

fn valid(m: &SttModelInfo) -> bool {
    valid_source(&m.repo, &m.file)
        && hex(&m.revision, 40)
        && m.sha256.as_deref().is_some_and(|s| hex(s, 64))
        && m.bytes > 0
        && m.family == SttFamily::Whisper
        && m.id == model_id(&m.repo, &m.revision, &m.file)
}

fn dir(root: &Path) -> PathBuf {
    root.join("whisper/online")
}

pub async fn remember(root: &Path, m: &SttModelInfo) -> Result<()> {
    if !valid(m) {
        return Err(invalid("Invalid Whisper source."));
    }
    let folder = dir(root).join(&m.id);
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(|e| EngineError::io(&folder, e))?;
    let json = serde_json::to_vec(m).map_err(|e| invalid(&e.to_string()))?;
    crate::pyenv::write_atomic(&folder.join("source.json"), &json).await
}

pub fn get(root: &Path, id: &str) -> Option<SttModelInfo> {
    if !id.strip_prefix("hf-").is_some_and(|s| hex(s, 64)) {
        return None;
    }
    let m: SttModelInfo =
        serde_json::from_slice(&std::fs::read(dir(root).join(id).join("source.json")).ok()?)
            .ok()?;
    (m.id == id && valid(&m)).then_some(m)
}

pub fn list(root: &Path) -> Vec<SttModelInfo> {
    let mut out: Vec<_> = std::fs::read_dir(dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| get(root, e.file_name().to_str()?))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Engine, EngineOptions};
    use tokio_util::sync::CancellationToken;

    #[test]
    fn references_are_limited_to_repo_files() {
        assert!(valid_source(
            "ggerganov/whisper.cpp",
            "ggml-tiny.en-q5_1.bin"
        ));
        for file in [
            "../x.bin",
            "/x.bin",
            "folder/%2e%2e/x.bin",
            "adapter.py",
            "x.bin?token=t",
        ] {
            assert!(!valid_source("user/repo", file));
        }
        assert!(!valid_source("https://example.com", "x.bin"));
    }

    #[tokio::test]
    #[ignore = "downloads the official English Whisper weights into a temporary directory"]
    async fn install_and_restore_english_whisper() {
        let tmp = tempfile::tempdir().unwrap();
        let engine = Engine::new(tmp.path(), EngineOptions::default());
        let m = resolve(crate::models::HF_ENDPOINT, "tiny.en-q5_1")
            .await
            .unwrap();
        assert_eq!(m.inference_language(Some("fr")), Some("en"));
        assert!(engine.transcriber().lookup(&m.id).is_none());
        remember(engine.transcriber().models_root(), &m)
            .await
            .unwrap();
        engine
            .install_stt_model(&m.id, &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert!(
            engine
                .list_stt_models()
                .await
                .iter()
                .any(|s| s.id == m.id && s.installed && !s.active)
        );
        engine.select_stt_model(&m.id).await.unwrap();
        let restored = Engine::new(tmp.path(), EngineOptions::default());
        assert_eq!(restored.restore_stt_model(Some(&m.id)).id, m.id);
        let samples = if let Ok(path) = std::env::var("CLONE_STUDIO_TEST_ENGLISH_WAV") {
            hound::WavReader::open(path)
                .unwrap()
                .samples::<i16>()
                .map(|s| s.unwrap() as f32 / 32768.)
                .collect()
        } else {
            vec![0.; 16000]
        };
        let t = restored
            .transcribe(samples, Some("fr".into()))
            .await
            .unwrap();
        assert_eq!(t.model_id, m.id);
        eprintln!("English Whisper transcription: {}", t.text);
        restored.unload_stt().await;
    }
}
