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

//! Model store: checks and downloads the OmniVoice snapshot, the ZONOS3-Mini
//! files and the speech-to-text files straight from Hugging Face over HTTPS,
//! without Python and without the Hugging Face cache.
//!
//! A TTS model lives in its own directory with a `.manifest.json` written
//! once the file list is known. A model is complete when the manifest matches the
//! pinned revision and every listed file exists with the listed size, which is
//! a handful of `stat` calls and needs no network. Speech-to-text models are
//! one pinned file each and share a directory, so they have no manifest:
//! [`ModelStore::ensure_file`] downloads one, and the file at its pinned size
//! is the model installed.

use crate::error::{EngineError, Result};
use crate::progress::Throttle;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

pub const HF_ENDPOINT: &str = "https://huggingface.co";
const MANIFEST: &str = ".manifest.json";
const PART_SUFFIX: &str = ".part";
/// Attempts per file in a row that make no progress before giving up.
const MAX_STALLED_ATTEMPTS: u32 = 5;

/// A model hosted on Hugging Face, pinned to a commit so every install gets
/// the same bytes and a manifest stays valid.
#[derive(Debug, Clone, Copy)]
pub struct ModelSpec {
    /// Shown to the user, e.g. in "The OmniVoice model is not downloaded".
    pub name: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    /// Directory under the models root.
    pub dir: &'static str,
    /// Which repo files to download.
    pub select: fn(&str) -> bool,
    /// List the repo recursively (needed for OmniVoice's `audio_tokenizer/`).
    pub recursive: bool,
    /// When not empty, the exact files to fetch: the repo is not listed (an
    /// install from files already in place needs no network), and each
    /// downloaded file is checked against its SHA-256.
    pub pinned: &'static [PinnedFile],
}

/// A file of a pinned model, with the size and LFS SHA-256 that Hugging Face
/// reports for it at the pinned revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedFile {
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The entry run by `kind`: a kind with its own runner has exactly one.
fn built_in_entry(kind: crate::tts_models::EngineKind) -> &'static crate::tts_models::Manifest {
    crate::tts_models::entries()
        .into_iter()
        .find(|m| m.engine == kind)
        // A test (`built_in_entries_are_valid`) parses both shipped entries.
        .unwrap_or_else(|| panic!("the {} entry is shipped with the app", kind.as_str()))
}

/// OmniVoice's weights: its catalogue entry's snapshot, the whole
/// repository at the pinned revision (README and LICENSE are kept: licence).
pub static OMNIVOICE: LazyLock<ModelSpec> = LazyLock::new(|| {
    let m = built_in_entry(crate::tts_models::EngineKind::OmnivoiceSidecar);
    let s = m.snapshot.as_ref();
    ModelSpec {
        name: m.name.as_str(),
        repo: s.map_or("", |s| s.repo.as_str()),
        revision: s.map_or("", |s| s.revision.as_str()),
        dir: m.id.as_str(),
        // Everything except git metadata.
        select: |p| !p.rsplit('/').next().unwrap_or(p).starts_with(".git"),
        recursive: true,
        pinned: &[],
    }
});

/// ZONOS3-Mini's native (ggml) files, from its catalogue entry: the default
/// backbone, the waveform decoder the server requires next to it, and the
/// speaker encoder that turns a reference into the embedding a voice is
/// made of.
pub static ZONOS3_MINI: LazyLock<ModelSpec> = LazyLock::new(|| {
    pinned_spec(crate::tts_models::EngineKind::ZonosServer, |p| {
        ZONOS3_MINI.pinned.iter().any(|f| f.path == p)
    })
});

/// The two GGUF files `chatterbox-server` loads, from its catalogue entry:
/// T3 first, S3Gen second.
pub static CHATTERBOX: LazyLock<ModelSpec> = LazyLock::new(|| {
    pinned_spec(crate::tts_models::EngineKind::ChatterboxServer, |p| {
        CHATTERBOX.pinned.iter().any(|f| f.path == p)
    })
});

/// The one GGUF file of each entry `audiocpp_server` runs, kept under
/// `models/audiocpp/<id>/`.
pub static AUDIOCPP: LazyLock<Vec<(crate::ModelId, ModelSpec)>> = LazyLock::new(|| {
    crate::tts_models::entries()
        .into_iter()
        .filter(|m| m.engine == crate::tts_models::EngineKind::AudiocppServer)
        .map(|m| {
            let mut spec = pinned_spec_of(m, |_| true);
            spec.dir = Box::leak(format!("{AUDIOCPP_DIR}/{}", m.id).into_boxed_str());
            (crate::ModelId::from_static(m.id.as_str()), spec)
        })
        .collect()
});
/// The folder under `models/` that holds every audio.cpp model.
pub const AUDIOCPP_DIR: &str = "audiocpp";

/// The download spec of an entry `audiocpp_server` runs.
pub fn audiocpp_spec(model: crate::ModelId) -> Option<&'static ModelSpec> {
    AUDIOCPP.iter().find(|(m, _)| *m == model).map(|(_, s)| s)
}

/// The pinned files of the entry a native server kind runs, all from one
/// repository at one revision, kept under `models/<id>/`.
fn pinned_spec(kind: crate::tts_models::EngineKind, select: fn(&str) -> bool) -> ModelSpec {
    pinned_spec_of(built_in_entry(kind), select)
}

fn pinned_spec_of(m: &'static crate::tts_models::Manifest, select: fn(&str) -> bool) -> ModelSpec {
    let pinned: Vec<PinnedFile> = m
        .files
        .iter()
        .map(|f| PinnedFile {
            path: f.repo_path.as_deref().unwrap_or(&f.path),
            size: f.size,
            sha256: f.sha256.as_str(),
        })
        .collect();
    let first = m.files.first();
    ModelSpec {
        name: m.name.as_str(),
        repo: first.and_then(|f| f.repo.as_deref()).unwrap_or(""),
        revision: first.and_then(|f| f.revision.as_deref()).unwrap_or(""),
        dir: m.id.as_str(),
        select,
        recursive: false,
        pinned: Box::leak(pinned.into_boxed_slice()),
    }
}

/// One file of a model, as listed by the Hugging Face tree API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    repo: String,
    revision: String,
    files: Vec<RemoteFile>,
}

/// Aggregate byte progress over all files of one model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    /// File being downloaded, relative to the model directory.
    pub file: String,
}

/// Parses the JSON returned by `/api/models/<repo>/tree/<rev>`, keeping files
/// that `select` accepts. Directories are skipped. For LFS files `size` is
/// the real size (not the pointer size), which is what the API returns.
pub fn parse_tree(json: &str, select: fn(&str) -> bool) -> Result<Vec<RemoteFile>> {
    #[derive(Deserialize)]
    struct Entry {
        #[serde(rename = "type")]
        kind: String,
        path: String,
        size: u64,
        lfs: Option<Lfs>,
    }
    #[derive(Deserialize)]
    struct Lfs {
        size: u64,
    }
    let entries: Vec<Entry> = serde_json::from_str(json)
        .map_err(|e| EngineError::Protocol(format!("unexpected Hugging Face file list: {e}")))?;
    let mut files: Vec<RemoteFile> = entries
        .into_iter()
        .filter(|e| e.kind == "file" && select(&e.path))
        .map(|e| RemoteFile {
            size: e.lfs.map_or(e.size, |l| l.size),
            path: e.path,
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Rejects paths that could escape the model directory.
pub(crate) fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

#[derive(Clone)]
pub struct ModelStore {
    root: PathBuf,
    endpoint: String,
    client: reqwest::Client,
    /// Follows no redirect: the one request that carries a Hugging Face
    /// token goes through it, and its redirect is followed by hand,
    /// without the token.
    first_hop: reqwest::Client,
    /// Optional read-only models folder (the real app's `models/` in
    /// `--first-run` mode): files already present there with matching size
    /// and SHA-256 are hard-linked (or copied) instead of re-downloaded.
    seed_dir: Option<PathBuf>,
    /// Shared across clones (including `SpeakerService`): toggled off when
    /// the user explicitly asks to re-download from the network.
    reuse_seed: Arc<AtomicBool>,
}

impl ModelStore {
    /// `root` is the models directory (`<app data>/models`).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_endpoint(root, HF_ENDPOINT)
    }

    /// Reuses already-downloaded files from `dir` (read-only, verified by
    /// size and SHA-256, hard-linked or copied) unless disabled with
    /// [`set_reuse_seed`](Self::set_reuse_seed).
    pub fn with_seed_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.reuse_seed.store(dir.is_some(), Ordering::Relaxed);
        self.seed_dir = dir;
        self
    }

    /// Turns local seed reuse on or off at runtime (shared with clones).
    pub fn set_reuse_seed(&self, reuse: bool) {
        self.reuse_seed
            .store(reuse && self.seed_dir.is_some(), Ordering::Relaxed);
    }

    /// Same as `new` against another server (tests, mirrors).
    pub fn with_endpoint(root: impl Into<PathBuf>, endpoint: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("clone-studio/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .build()
            // Only fails if the TLS backend cannot initialise; the default
            // client has the same configuration minus timeouts.
            .unwrap_or_default();
        let first_hop = reqwest::Client::builder()
            .user_agent(concat!("clone-studio/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            root: root.into(),
            endpoint: endpoint.trim_end_matches('/').to_string(),
            client,
            first_hop,
            seed_dir: None,
            reuse_seed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Whether a Hugging Face token may be sent with a request to `url`:
    /// only to the Hub itself (this store's endpoint), over https (plain
    /// http only to a loopback test server), never to another host.
    pub fn may_carry_token(&self, url: &str) -> bool {
        let secure = self.endpoint.starts_with("https://")
            || self.endpoint.starts_with("http://127.0.0.1:")
            || self.endpoint.starts_with("http://localhost:");
        secure && url.starts_with(&format!("{}/", self.endpoint))
    }

    /// The SHA-256 of a gated file at its pinned revision, as the Hub
    /// gives it to `token` (its tree listing's LFS object id), with the
    /// size checked against the manifest's.
    pub async fn resolve_sha256(
        &self,
        f: &crate::tts_models::ModelFile,
        token: &str,
    ) -> Result<String> {
        let (Some(repo), Some(rev)) = (&f.repo, &f.revision) else {
            return Err(EngineError::Internal(format!("{}: no repository", f.path)));
        };
        let repo_path = f.repo_path.as_deref().unwrap_or(&f.path);
        let dir = repo_path.rsplit_once('/').map_or("", |(d, _)| d);
        let url = format!("{}/api/models/{repo}/tree/{rev}/{dir}", self.endpoint);
        if !self.may_carry_token(&url) {
            return Err(EngineError::Internal(format!(
                "{}: not a Hub address",
                f.path
            )));
        }
        let resp = self
            .first_hop
            .get(&url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| EngineError::Download {
                file: f.path.clone(),
                reason: e.to_string(),
            })?;
        if let Some(reason) = access_refused(resp.status().as_u16(), true) {
            return Err(EngineError::HfAccess {
                file: f.path.clone(),
                reason,
            });
        }
        let body = resp.text().await.map_err(|e| EngineError::Download {
            file: f.path.clone(),
            reason: e.to_string(),
        })?;
        let items: Vec<serde_json::Value> =
            serde_json::from_str(&body).map_err(|e| EngineError::Download {
                file: f.path.clone(),
                reason: format!("unexpected listing: {e}"),
            })?;
        let item = items
            .iter()
            .find(|i| i["path"] == repo_path)
            .ok_or_else(|| EngineError::Download {
                file: f.path.clone(),
                reason: "not in the pinned revision".into(),
            })?;
        let sha = item["lfs"]["oid"].as_str().unwrap_or("");
        let size = item["lfs"]["size"].as_u64().or(item["size"].as_u64());
        if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            // The Hub masks the hash of a gated file from an account that
            // has not accepted its terms.
            return Err(EngineError::HfAccess {
                file: f.path.clone(),
                reason: crate::error::HfAccessReason::TermsNotAccepted,
            });
        }
        if size != Some(f.size) {
            return Err(EngineError::Download {
                file: f.path.clone(),
                reason: "its size differs from the one pinned".into(),
            });
        }
        Ok(sha.to_ascii_lowercase())
    }

    pub fn dir(&self, spec: &ModelSpec) -> PathBuf {
        self.root.join(spec.dir)
    }

    /// The Hugging Face server files are fetched from.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Directory to pass to `OmniVoice.from_pretrained`.
    pub fn omnivoice_dir(&self) -> PathBuf {
        self.dir(&OMNIVOICE)
    }

    /// The models root (`<app data>/models`).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Cheap and offline: manifest present for the pinned revision and every
    /// file present with its size. Blocking file metadata calls only.
    pub fn is_complete(&self, spec: &ModelSpec) -> bool {
        let dir = self.dir(spec);
        let Some(manifest) = read_manifest(&dir) else {
            return false;
        };
        manifest.repo == spec.repo
            && manifest.revision == spec.revision
            && !manifest.files.is_empty()
            && manifest.files.iter().all(|f| {
                std::fs::metadata(dir.join(&f.path)).is_ok_and(|m| m.is_file() && m.len() == f.size)
            })
    }

    /// Lists the files of `spec` on the server.
    pub async fn list_remote(&self, spec: &ModelSpec) -> Result<Vec<RemoteFile>> {
        let url = format!(
            "{}/api/models/{}/tree/{}{}",
            self.endpoint,
            spec.repo,
            spec.revision,
            if spec.recursive {
                "?recursive=true"
            } else {
                ""
            }
        );
        let context = format!("listing the {} model files", spec.name);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| EngineError::network(&context, e))?;
        let body = resp
            .text()
            .await
            .map_err(|e| EngineError::network(&context, e))?;
        let files = parse_tree(&body, spec.select)?;
        if files.is_empty() {
            return Err(EngineError::Download {
                file: spec.repo.to_string(),
                reason: "the repository lists no model files".into(),
            });
        }
        if let Some(bad) = files.iter().find(|f| !safe_relative(&f.path)) {
            return Err(EngineError::Protocol(format!(
                "refusing unsafe file path {:?}",
                bad.path
            )));
        }
        Ok(files)
    }

    /// Downloads whatever is missing for `spec`. Complete files are skipped,
    /// partial `.part` files are resumed, and `progress` gets aggregate byte
    /// counts (at most ~10 calls per second, plus one at the end).
    pub async fn ensure(
        &self,
        spec: &ModelSpec,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        if self.is_complete(spec) {
            if let Some(m) = read_manifest(&self.dir(spec)) {
                let total = m.files.iter().map(|f| f.size).sum();
                progress(DownloadProgress {
                    downloaded_bytes: total,
                    total_bytes: total,
                    file: String::new(),
                });
            }
            return Ok(());
        }
        let dir = self.dir(spec);
        let files = if spec.pinned.is_empty() {
            tokio::select! {
                _ = cancel.cancelled() => return Err(EngineError::Cancelled),
                r = self.list_remote(spec) => r?,
            }
        } else {
            spec.pinned
                .iter()
                .map(|f| RemoteFile {
                    path: f.path.to_string(),
                    size: f.size,
                })
                .collect()
        };
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| EngineError::io(&dir, e))?;
        // Written before downloading so `is_complete` knows the expected sizes.
        write_manifest(
            &dir,
            &Manifest {
                repo: spec.repo.to_string(),
                revision: spec.revision.to_string(),
                files: files.clone(),
            },
        )
        .await?;

        let total: u64 = files.iter().map(|f| f.size).sum();
        let mut done = 0u64;
        for f in &files {
            done += existing_bytes(&dir.join(&f.path), f.size).await;
        }
        let mut tracker = Tracker {
            downloaded: done,
            total,
            throttle: Throttle::new(Duration::from_millis(100)),
            progress,
        };
        tracker.emit("", true);

        for f in &files {
            let url = format!(
                "{}/{}/resolve/{}/{}",
                self.endpoint, spec.repo, spec.revision, f.path
            );
            let sha256 = spec
                .pinned
                .iter()
                .find(|p| p.path == f.path)
                .map(|p| p.sha256);
            self.download_file(
                &url,
                &dir.join(&f.path),
                f,
                sha256,
                None,
                &mut tracker,
                cancel,
            )
            .await?;
        }
        tracker.emit("", true);
        Ok(())
    }

    /// Downloads one pinned file of `repo` at `revision` to `dest` (absolute),
    /// unless it is already there with its size. Resumes a `.part` left by
    /// an earlier attempt, checks the SHA-256 when `file.sha256` is not
    /// empty, and reports bytes of this file like [`ModelStore::ensure`].
    pub async fn ensure_file(
        &self,
        repo: &str,
        revision: &str,
        file: &PinnedFile,
        dest: &Path,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        if !safe_relative(file.path) {
            return Err(EngineError::Protocol(format!(
                "refusing unsafe file path {:?}",
                file.path
            )));
        }
        let url = format!("{}/{repo}/resolve/{revision}/{}", self.endpoint, file.path);
        let sha256 = (!file.sha256.is_empty()).then_some(file.sha256);
        self.ensure_url(&url, file.path, file.size, sha256, dest, progress, cancel)
            .await
    }

    /// Downloads `url` to `dest` (absolute) unless it is already there with
    /// `size` bytes, like [`ModelStore::ensure_file`] for any HTTPS URL (a
    /// GitHub release asset, for instance): resumes a `.part`, checks the
    /// SHA-256 when given, and reports this file's bytes. `label` names the
    /// file in errors and progress.
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_url(
        &self,
        url: &str,
        label: &str,
        size: u64,
        sha256: Option<&str>,
        dest: &Path,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let remote = RemoteFile {
            path: label.to_string(),
            size,
        };
        let mut tracker = Tracker {
            downloaded: existing_bytes(dest, size).await,
            total: size,
            throttle: Throttle::new(Duration::from_millis(100)),
            progress,
        };
        tracker.emit("", true);
        if tracker.downloaded == size && file_len(dest).await == Some(size) {
            return Ok(());
        }
        let sha256 = sha256.filter(|s| !s.is_empty());
        self.download_file(url, dest, &remote, sha256, None, &mut tracker, cancel)
            .await?;
        tracker.emit("", true);
        Ok(())
    }

    /// [`ModelStore::ensure_url`] for a gated Hugging Face file: the token
    /// goes, as `Authorization: Bearer`, with the first request only and
    /// only to the Hub ([`ModelStore::may_carry_token`]); its redirect (the
    /// CDN's signed address) is followed without it. A refusal is
    /// [`EngineError::HfAccess`].
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_url_authorized(
        &self,
        url: &str,
        label: &str,
        size: u64,
        sha256: Option<&str>,
        dest: &Path,
        token: Option<&str>,
        progress: &(dyn Fn(DownloadProgress) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let remote = RemoteFile {
            path: label.to_string(),
            size,
        };
        let mut tracker = Tracker {
            downloaded: existing_bytes(dest, size).await,
            total: size,
            throttle: Throttle::new(Duration::from_millis(100)),
            progress,
        };
        tracker.emit("", true);
        if tracker.downloaded == size && file_len(dest).await == Some(size) {
            return Ok(());
        }
        let sha256 = sha256.filter(|s| !s.is_empty());
        let token = token.filter(|t| !t.is_empty());
        self.download_file(
            url,
            dest,
            &remote,
            sha256,
            Some(token),
            &mut tracker,
            cancel,
        )
        .await?;
        tracker.emit("", true);
        Ok(())
    }

    /// `gated`: `Some(token)` for a gated file (`Some(None)`: no token).
    #[allow(clippy::too_many_arguments)]
    async fn download_file(
        &self,
        url: &str,
        dest: &Path,
        file: &RemoteFile,
        sha256: Option<&str>,
        gated: Option<Option<&str>>,
        tracker: &mut Tracker<'_>,
        cancel: &CancellationToken,
    ) -> Result<()> {
        if file_len(dest).await == Some(file.size) {
            return Ok(());
        }
        // In `--first-run` mode, reuse a matching file already downloaded in
        // the real models directory (verified by size and SHA-256) unless the
        // user explicitly asked to re-download.
        if self.reuse_seed.load(Ordering::Relaxed)
            && let Some(seed) = &self.seed_dir
            && let Ok(rel) = dest.strip_prefix(&self.root)
        {
            let candidate = seed.join(rel);
            if file_len(&candidate).await == Some(file.size) {
                let hash_ok = match sha256 {
                    Some(expected) => {
                        // Hashing gigabytes takes long: the bytes checked
                        // count as this file's progress, and a cancel stops
                        // it within a megabyte.
                        let p = candidate.clone();
                        let read = Arc::new(std::sync::atomic::AtomicU64::new(0));
                        let (seen, stop) = (read.clone(), cancel.clone());
                        let mut work = tokio::task::spawn_blocking(move || {
                            sha256_file_watched(&p, &seen, &|| stop.is_cancelled())
                        });
                        let mut tick = tokio::time::interval(Duration::from_millis(250));
                        let base = tracker.downloaded;
                        let actual = loop {
                            tokio::select! {
                                done = &mut work => break done.ok().and_then(|r| r.ok()),
                                _ = tick.tick() => {
                                    let read = read.load(Ordering::Relaxed).min(file.size);
                                    tracker.downloaded = (base + read).min(tracker.total);
                                    tracker.emit(&file.path, true);
                                }
                            }
                        };
                        tracker.downloaded = base;
                        match actual {
                            // Stopped by the cancel.
                            Some(None) => return Err(EngineError::Cancelled),
                            Some(Some(actual)) => actual.eq_ignore_ascii_case(expected),
                            None => false,
                        }
                    }
                    None => true,
                };
                if hash_ok {
                    if let Some(parent) = dest.parent() {
                        tokio::fs::create_dir_all(parent)
                            .await
                            .map_err(|e| EngineError::io(parent, e))?;
                    }
                    if dest.exists() {
                        let _ = tokio::fs::remove_file(dest).await;
                    }
                    let part = part_path(dest);
                    let partial = file_len(&part).await.unwrap_or(0).min(file.size);
                    if part.exists() {
                        let _ = tokio::fs::remove_file(&part).await;
                    }
                    if tokio::fs::hard_link(&candidate, dest).await.is_err() {
                        tokio::fs::copy(&candidate, dest)
                            .await
                            .map_err(|e| EngineError::io(dest, e))?;
                    }
                    tracker.downloaded = tracker
                        .downloaded
                        .saturating_add(file.size.saturating_sub(partial));
                    tracker.emit(&file.path, true);
                    log::info!(
                        "reused already-downloaded model file {} from {}",
                        dest.display(),
                        candidate.display()
                    );
                    return Ok(());
                }
            }
        }
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| EngineError::io(parent, e))?;
        }
        // A stale complete-looking file with the wrong size: start over.
        if dest.exists() {
            tokio::fs::remove_file(dest)
                .await
                .map_err(|e| EngineError::io(dest, e))?;
        }
        let part = part_path(dest);
        let mut stalled = 0u32;
        loop {
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let before = file_len(&part).await.unwrap_or(0);
            match self.attempt(url, &part, file, gated, tracker, cancel).await {
                Ok(()) => break,
                Err(Attempt::Fatal(e)) => return Err(e),
                Err(Attempt::Retry(reason)) => {
                    let after = file_len(&part).await.unwrap_or(0);
                    stalled = if after > before { 0 } else { stalled + 1 };
                    if stalled >= MAX_STALLED_ATTEMPTS {
                        return Err(EngineError::Download {
                            file: file.path.clone(),
                            reason,
                        });
                    }
                    log::warn!("download of {} interrupted ({reason}), resuming", file.path);
                    let backoff = Duration::from_millis(500 * 2u64.pow(stalled.min(4)));
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(EngineError::Cancelled),
                        _ = tokio::time::sleep(backoff) => {}
                    }
                }
            }
        }
        if let Some(expected) = sha256 {
            let p = part.clone();
            let actual = tokio::task::spawn_blocking(move || sha256_file(&p))
                .await
                .map_err(|e| EngineError::Internal(format!("hash task: {e}")))?
                .map_err(|e| EngineError::io(&part, e))?;
            if !actual.eq_ignore_ascii_case(expected) {
                // Corrupt bytes cannot be resumed: start this file over next time.
                truncate(&part, tracker, file.size).await?;
                return Err(EngineError::Corrupt {
                    file: file.path.clone(),
                });
            }
        }
        tokio::fs::rename(&part, dest)
            .await
            .map_err(|e| EngineError::io(dest, e))
    }

    /// One HTTP request, appending to `part` from its current length.
    /// Leaves `part` at exactly `file.size` bytes on success.
    async fn attempt(
        &self,
        url: &str,
        part: &Path,
        file: &RemoteFile,
        gated: Option<Option<&str>>,
        tracker: &mut Tracker<'_>,
        cancel: &CancellationToken,
    ) -> Result<(), Attempt> {
        let mut offset = file_len(part).await.unwrap_or(0);
        if offset > file.size {
            truncate(part, tracker, offset).await?;
            offset = 0;
        }
        if offset == file.size {
            return Ok(());
        }

        let range = (offset > 0).then(|| format!("bytes={offset}-"));
        let resp = match gated {
            None => {
                let mut req = self.client.get(url);
                if let Some(r) = &range {
                    req = req.header(reqwest::header::RANGE, r);
                }
                tokio::select! {
                    _ = cancel.cancelled() => return Err(Attempt::Fatal(EngineError::Cancelled)),
                    r = req.send() => r.map_err(|e| Attempt::Retry(e.to_string()))?,
                }
            }
            Some(token) => {
                // The token goes to the Hub only, on this first request;
                // its redirect is followed by hand, without it.
                let token = token.filter(|_| self.may_carry_token(url));
                let mut req = self.first_hop.get(url);
                if let Some(t) = token {
                    req = req.bearer_auth(t);
                }
                if let Some(r) = &range {
                    req = req.header(reqwest::header::RANGE, r);
                }
                let first = tokio::select! {
                    _ = cancel.cancelled() => return Err(Attempt::Fatal(EngineError::Cancelled)),
                    r = req.send() => r.map_err(|e| Attempt::Retry(e.to_string()))?,
                };
                if let Some(reason) = access_refused(first.status().as_u16(), token.is_some()) {
                    return Err(Attempt::Fatal(EngineError::HfAccess {
                        file: file.path.clone(),
                        reason,
                    }));
                }
                if first.status().is_redirection() {
                    let next = first
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|l| first.url().join(l).ok())
                        .ok_or_else(|| Attempt::Retry("redirect without a location".into()))?;
                    let local = next.host_str().is_some_and(|h| h == "127.0.0.1")
                        && self.endpoint.starts_with("http://127.0.0.1:");
                    if next.scheme() != "https" && !local {
                        return Err(Attempt::Fatal(EngineError::Download {
                            file: file.path.clone(),
                            reason: "redirected to an address that is not https".into(),
                        }));
                    }
                    let mut req = self.client.get(next);
                    if let Some(r) = &range {
                        req = req.header(reqwest::header::RANGE, r);
                    }
                    tokio::select! {
                        _ = cancel.cancelled() => return Err(Attempt::Fatal(EngineError::Cancelled)),
                        r = req.send() => r.map_err(|e| Attempt::Retry(e.to_string()))?,
                    }
                } else {
                    first
                }
            }
        };
        let status = resp.status();
        match status.as_u16() {
            206 => {
                let start = resp
                    .headers()
                    .get(reqwest::header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_content_range_start);
                if start != Some(offset) {
                    // The server resumed somewhere else; restart cleanly.
                    truncate(part, tracker, offset).await?;
                    return Err(Attempt::Retry("server resumed at the wrong offset".into()));
                }
            }
            200 => {
                if offset > 0 {
                    // Range ignored: the body is the whole file.
                    truncate(part, tracker, offset).await?;
                    offset = 0;
                }
            }
            416 => {
                truncate(part, tracker, offset).await?;
                return Err(Attempt::Retry("server rejected the resume range".into()));
            }
            s if (500..600).contains(&s) || s == 429 => {
                return Err(Attempt::Retry(format!("server answered HTTP {status}")));
            }
            _ => {
                return Err(Attempt::Fatal(EngineError::Download {
                    file: file.path.clone(),
                    reason: format!("server answered HTTP {status}"),
                }));
            }
        }

        let mut out = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(part)
            .await
            .map_err(|e| Attempt::Fatal(EngineError::io(part, e)))?;
        let mut written = offset;
        let mut stream = resp.bytes_stream();
        let result: Result<(), Attempt> = loop {
            let next = tokio::select! {
                _ = cancel.cancelled() => break Err(Attempt::Fatal(EngineError::Cancelled)),
                n = stream.next() => n,
            };
            match next {
                None => break Ok(()),
                Some(Err(e)) => break Err(Attempt::Retry(e.to_string())),
                Some(Ok(chunk)) => {
                    if written + chunk.len() as u64 > file.size {
                        break Err(Attempt::Fatal(EngineError::Download {
                            file: file.path.clone(),
                            reason: "server sent more data than the expected size".into(),
                        }));
                    }
                    if let Err(e) = out.write_all(&chunk).await {
                        break Err(Attempt::Fatal(EngineError::io(part, e)));
                    }
                    written += chunk.len() as u64;
                    tracker.add(chunk.len() as u64, &file.path);
                }
            }
        };
        // Flush what was received even on error so a resume starts after it.
        let flushed = out.flush().await;
        drop(out);
        result?;
        flushed.map_err(|e| Attempt::Fatal(EngineError::io(part, e)))?;
        if written != file.size {
            return Err(Attempt::Retry(format!(
                "connection closed after {written} of {} bytes",
                file.size
            )));
        }
        Ok(())
    }
}

enum Attempt {
    Retry(String),
    Fatal(EngineError),
}

/// A gated download refused by the Hub: why, from its status.
fn access_refused(status: u16, token_sent: bool) -> Option<crate::error::HfAccessReason> {
    use crate::error::HfAccessReason as R;
    match (status, token_sent) {
        (401, false) => Some(R::TokenMissing),
        (401, true) => Some(R::TokenInvalid),
        (403, _) => Some(R::TermsNotAccepted),
        _ => None,
    }
}

impl From<EngineError> for Attempt {
    fn from(e: EngineError) -> Self {
        Attempt::Fatal(e)
    }
}

struct Tracker<'a> {
    downloaded: u64,
    total: u64,
    throttle: Throttle,
    progress: &'a (dyn Fn(DownloadProgress) + Send + Sync),
}

impl Tracker<'_> {
    fn add(&mut self, bytes: u64, file: &str) {
        self.downloaded += bytes;
        self.emit(file, false);
    }

    fn sub(&mut self, bytes: u64) {
        self.downloaded = self.downloaded.saturating_sub(bytes);
    }

    fn emit(&mut self, file: &str, force: bool) {
        if force || self.throttle.ready() {
            (self.progress)(DownloadProgress {
                downloaded_bytes: self.downloaded,
                total_bytes: self.total,
                file: file.to_string(),
            });
        }
    }
}

async fn truncate(part: &Path, tracker: &mut Tracker<'_>, counted: u64) -> Result<()> {
    tracker.sub(counted);
    match tokio::fs::remove_file(part).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(EngineError::io(part, e)),
    }
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(PART_SUFFIX);
    PathBuf::from(s)
}

async fn file_len(path: &Path) -> Option<u64> {
    tokio::fs::metadata(path).await.ok().map(|m| m.len())
}

/// Bytes already on disk for a file, complete or partial, as counted by the
/// progress total. Oversized leftovers count as zero (they get discarded).
async fn existing_bytes(dest: &Path, size: u64) -> u64 {
    if file_len(dest).await == Some(size) {
        return size;
    }
    match file_len(&part_path(dest)).await {
        Some(n) if n <= size => n,
        _ => 0,
    }
}

/// Hex SHA-256 of a file. Blocking.
pub(crate) fn sha256_file(path: &Path) -> std::io::Result<String> {
    sha256_file_watched(path, &std::sync::atomic::AtomicU64::new(0), &|| false)
        .map(|sha| sha.unwrap_or_default())
}

/// The hash of a large file, for a caller that shows progress: `read`
/// counts the bytes hashed so far, and `stop` is asked once per megabyte
/// (`None` when it said yes: hashing gigabytes takes seconds, minutes in an
/// unoptimised build, and a cancel must not wait for it).
pub(crate) fn sha256_file_watched(
    path: &Path,
    read: &std::sync::atomic::AtomicU64,
    stop: &dyn Fn() -> bool,
) -> std::io::Result<Option<String>> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if stop() {
            return Ok(None);
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        read.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(Some(
        h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

/// `bytes 100-199/200` -> 100.
fn parse_content_range_start(v: &str) -> Option<u64> {
    let rest = v.trim().strip_prefix("bytes")?.trim_start();
    rest.split('-').next()?.trim().parse().ok()
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    let data = std::fs::read(dir.join(MANIFEST)).ok()?;
    serde_json::from_slice(&data).ok()
}

async fn write_manifest(dir: &Path, m: &Manifest) -> Result<()> {
    let path = dir.join(MANIFEST);
    let data = serde_json::to_vec_pretty(m)
        .map_err(|e| EngineError::Internal(format!("manifest encoding: {e}")))?;
    let tmp = dir.join(format!("{MANIFEST}.tmp"));
    tokio::fs::write(&tmp, data)
        .await
        .map_err(|e| EngineError::io(&tmp, e))?;
    tokio::fs::rename(&tmp, &path)
        .await
        .map_err(|e| EngineError::io(&path, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Fault, FileServer};
    use std::sync::{Arc, Mutex};

    fn data(n: usize, seed: u8) -> Vec<u8> {
        (0..n)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    const SPEC: ModelSpec = ModelSpec {
        name: "Test",
        repo: "org/model",
        revision: "abc",
        dir: "test",
        select: |p| !p.ends_with(".gitattributes"),
        recursive: true,
        pinned: &[],
    };

    fn tree_json(files: &[(&str, usize)]) -> String {
        let mut entries =
            vec![serde_json::json!({"type":"directory","oid":"x","size":0,"path":"sub"})];
        entries
            .push(serde_json::json!({"type":"file","oid":"x","size":10,"path":".gitattributes"}));
        for (p, n) in files {
            entries.push(serde_json::json!({"type":"file","oid":"x","size":134,
                "lfs":{"oid":"y","size":n,"pointerSize":134},"path":p}));
        }
        serde_json::Value::Array(entries).to_string()
    }

    fn server(files: &[(&str, Vec<u8>)]) -> FileServer {
        let listing: Vec<(&str, usize)> = files.iter().map(|(p, d)| (*p, d.len())).collect();
        let mut routes = vec![(
            "/api/models/org/model/tree/abc?recursive=true".to_string(),
            tree_json(&listing).into_bytes(),
        )];
        for (p, d) in files {
            routes.push((format!("/org/model/resolve/abc/{p}"), d.clone()));
        }
        FileServer::start(routes)
    }

    type Events = Arc<Mutex<Vec<DownloadProgress>>>;

    fn recorder() -> (Events, impl Fn(DownloadProgress) + Send + Sync) {
        let events: Events = Arc::default();
        let e2 = events.clone();
        (events, move |p| e2.lock().unwrap().push(p))
    }

    #[test]
    fn parses_tree_listing() {
        let json = r#"[
          {"type":"directory","oid":"1","size":0,"path":"audio_tokenizer"},
          {"type":"file","oid":"2","size":1570,"path":".gitattributes"},
          {"type":"file","oid":"3","size":2238,"path":"config.json"},
          {"type":"file","oid":"4","size":135,"lfs":{"oid":"z","size":2450344112,"pointerSize":135},"xetHash":"h","path":"model.safetensors"},
          {"type":"file","oid":"5","size":1519,"path":"audio_tokenizer/.gitattributes"}
        ]"#;
        let files = parse_tree(json, OMNIVOICE.select).unwrap();
        assert_eq!(
            files,
            vec![
                RemoteFile {
                    path: "config.json".into(),
                    size: 2238
                },
                RemoteFile {
                    path: "model.safetensors".into(),
                    size: 2450344112
                },
            ]
        );
        let w = parse_tree(
            r#"[{"type":"file","size":5,"path":"ggml-large-v3-turbo-q5_0.bin"},{"type":"file","size":5,"path":"ggml-tiny.bin"}]"#,
            |p| p == "ggml-tiny.bin",
        )
        .unwrap();
        assert_eq!(w.len(), 1);
        assert!(parse_tree("{}", ZONOS3_MINI.select).is_err());
    }

    #[test]
    fn content_range_and_paths() {
        assert_eq!(parse_content_range_start("bytes 100-199/200"), Some(100));
        assert_eq!(parse_content_range_start("bytes */200"), None);
        assert!(safe_relative("audio_tokenizer/config.json"));
        assert!(!safe_relative("../x"));
        assert!(!safe_relative("/etc/passwd"));
        assert!(!safe_relative("a//b"));
    }

    #[tokio::test]
    async fn downloads_everything_and_reports_total() {
        let a = data(300_000, 1);
        let b = data(1234, 2);
        let srv = server(&[("model.bin", a.clone()), ("sub/config.json", b.clone())]);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        assert!(!store.is_complete(&SPEC));
        let (events, cb) = recorder();
        store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert!(store.is_complete(&SPEC));
        let dir = store.dir(&SPEC);
        assert_eq!(std::fs::read(dir.join("model.bin")).unwrap(), a);
        assert_eq!(std::fs::read(dir.join("sub/config.json")).unwrap(), b);
        assert!(!dir.join(".gitattributes").exists());
        let ev = events.lock().unwrap();
        let last = ev.last().unwrap();
        assert_eq!(last.total_bytes, 301_234);
        assert_eq!(last.downloaded_bytes, 301_234);
        assert!(
            ev.windows(2)
                .all(|w| w[0].downloaded_bytes <= w[1].downloaded_bytes)
        );
    }

    #[tokio::test]
    async fn resumes_after_dropped_connection() {
        let a = data(500_000, 3);
        let srv = server(&[("model.bin", a.clone())]);
        // First request dies after 200 000 bytes; the retry must use a Range.
        srv.set_fault(
            "/org/model/resolve/abc/model.bin",
            Fault::DropAfter(200_000),
        );
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let (events, cb) = recorder();
        store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(store.dir(&SPEC).join("model.bin")).unwrap(),
            a
        );
        let ranges = srv.ranges("/org/model/resolve/abc/model.bin");
        assert_eq!(ranges.len(), 2, "{ranges:?}");
        assert_eq!(ranges[0], None);
        assert!(ranges[1].as_deref().unwrap().starts_with("bytes="));
        let last = events.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.downloaded_bytes, 500_000);
    }

    #[tokio::test]
    async fn resumes_existing_part_file_and_skips_complete_files() {
        let a = data(100_000, 4);
        let b = data(5_000, 5);
        let srv = server(&[("a.bin", a.clone()), ("b.bin", b.clone())]);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let dir = store.dir(&SPEC);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin.part"), &a[..40_000]).unwrap();
        std::fs::write(dir.join("b.bin"), &b).unwrap();
        let (events, cb) = recorder();
        store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(std::fs::read(dir.join("a.bin")).unwrap(), a);
        assert!(!dir.join("a.bin.part").exists());
        assert_eq!(
            srv.ranges("/org/model/resolve/abc/a.bin"),
            vec![Some("bytes=40000-".to_string())]
        );
        assert!(srv.ranges("/org/model/resolve/abc/b.bin").is_empty());
        let ev = events.lock().unwrap();
        assert_eq!(
            ev[0].downloaded_bytes, 45_000,
            "existing bytes counted up front"
        );
        assert_eq!(ev.last().unwrap().downloaded_bytes, 105_000);
    }

    #[tokio::test]
    async fn restarts_when_server_ignores_range() {
        let a = data(50_000, 6);
        let srv = server(&[("a.bin", a.clone())]);
        srv.set_fault("/org/model/resolve/abc/a.bin", Fault::IgnoreRange);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let dir = store.dir(&SPEC);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.bin.part"), &a[..10_000]).unwrap();
        let (events, cb) = recorder();
        store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(std::fs::read(dir.join("a.bin")).unwrap(), a);
        assert_eq!(
            events.lock().unwrap().last().unwrap().downloaded_bytes,
            50_000
        );
    }

    #[tokio::test]
    async fn complete_model_needs_no_network() {
        let a = data(1000, 7);
        let srv = server(&[("a.bin", a)]);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let (_, cb) = recorder();
        store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap();
        let hits = srv.hits();
        store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(srv.hits(), hits);
        // A truncated file makes the model incomplete again.
        std::fs::write(store.dir(&SPEC).join("a.bin"), b"short").unwrap();
        assert!(!store.is_complete(&SPEC));
    }

    #[tokio::test]
    async fn cancellation_keeps_partial_data() {
        let a = data(2_000_000, 8);
        let srv = server(&[("a.bin", a)]);
        srv.set_fault("/org/model/resolve/abc/a.bin", Fault::Slow);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        let cb = move |p: DownloadProgress| {
            if p.downloaded_bytes > 100_000 {
                c2.cancel();
            }
        };
        let err = store.ensure(&SPEC, &cb, &cancel).await.unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        let part = store.dir(&SPEC).join("a.bin.part");
        assert!(std::fs::metadata(part).unwrap().len() > 0);
    }

    #[tokio::test]
    async fn pinned_files_skip_listing_and_are_hashed() {
        // Sizes right, first hash wrong; `good` below has the real hashes.
        const BAD: &[PinnedFile] = &[
            PinnedFile {
                path: "gguf/a.gguf",
                size: 70_000,
                sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            },
            PinnedFile {
                path: "gguf/b.gguf",
                size: 1000,
                sha256: "",
            },
        ];
        let a = data(70_000, 9);
        let b = data(1000, 10);
        let sha = |d: &[u8]| -> String {
            use sha2::{Digest, Sha256};
            Sha256::digest(d)
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect()
        };
        let good: &'static [PinnedFile] = Box::leak(Box::new([
            PinnedFile {
                sha256: Box::leak(sha(&a).into_boxed_str()),
                ..BAD[0]
            },
            PinnedFile {
                sha256: Box::leak(sha(&b).into_boxed_str()),
                ..BAD[1]
            },
        ]));
        let spec = |pinned: &'static [PinnedFile]| ModelSpec {
            pinned,
            select: |_| true,
            recursive: false,
            ..SPEC
        };
        let srv = FileServer::start(vec![
            ("/org/model/resolve/abc/gguf/a.gguf".into(), a.clone()),
            ("/org/model/resolve/abc/gguf/b.gguf".into(), b.clone()),
        ]);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let (events, cb) = recorder();
        store
            .ensure(&spec(good), &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert!(store.is_complete(&spec(good)));
        assert_eq!(
            std::fs::read(store.dir(&SPEC).join("gguf/a.gguf")).unwrap(),
            a
        );
        assert_eq!(
            events.lock().unwrap().last().unwrap().downloaded_bytes,
            71_000
        );
        assert!(srv.ranges("/api/models/org/model/tree/abc").is_empty());
        assert_eq!(srv.hits(), 2, "no listing, one request per file");

        // A wrong hash: refused, nothing kept, the error says so.
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let (_, cb) = recorder();
        let err = store
            .ensure(&spec(BAD), &cb, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(
            matches!(&err, EngineError::Corrupt { file } if file == "gguf/a.gguf"),
            "{err:?}"
        );
        let dir = store.dir(&SPEC).join("gguf");
        assert!(!dir.join("a.gguf").exists() && !dir.join("a.gguf.part").exists());

        // Files already in place with the right sizes: accepted without a
        // request (sizes are what the store checks, as for OmniVoice).
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let dir = store.dir(&SPEC).join("gguf");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.gguf"), &a).unwrap();
        std::fs::write(dir.join("b.gguf"), &b).unwrap();
        let hits = srv.hits();
        store
            .ensure(&spec(good), &|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(srv.hits(), hits);
        assert!(store.is_complete(&spec(good)));
    }

    #[test]
    fn zonos_spec_is_consistent() {
        assert_eq!(ZONOS3_MINI.pinned.len(), 3);
        for f in ZONOS3_MINI.pinned {
            assert!((ZONOS3_MINI.select)(f.path) && safe_relative(f.path));
            assert_eq!(f.sha256.len(), 64);
        }
        assert_eq!(
            ZONOS3_MINI.pinned.iter().map(|f| f.size).sum::<u64>(),
            1_160_861_792
        );
    }

    #[tokio::test]
    async fn single_pinned_file_downloads_resumes_and_is_hashed() {
        use sha2::{Digest, Sha256};
        let a = data(300_000, 11);
        let sha: String = Sha256::digest(&a)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect();
        let file = PinnedFile {
            path: "ggml-x.bin",
            size: 300_000,
            sha256: Box::leak(sha.into_boxed_str()),
        };
        let srv = FileServer::start(vec![("/org/stt/resolve/rev/ggml-x.bin".into(), a.clone())]);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let dest = tmp.path().join("whisper/ggml-x.bin");
        // A part file from an interrupted attempt, and another model's file
        // next to it, which must be left alone.
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(part_path(&dest), &a[..100_000]).unwrap();
        std::fs::write(tmp.path().join("whisper/other.bin"), b"keep").unwrap();
        let (events, cb) = recorder();
        store
            .ensure_file(
                "org/stt",
                "rev",
                &file,
                &dest,
                &cb,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), a);
        assert!(!part_path(&dest).exists());
        assert_eq!(
            srv.ranges("/org/stt/resolve/rev/ggml-x.bin"),
            vec![Some("bytes=100000-".to_string())]
        );
        {
            let ev = events.lock().unwrap();
            assert_eq!(ev[0].downloaded_bytes, 100_000);
            assert_eq!(ev.last().unwrap().downloaded_bytes, 300_000);
            assert!(ev.iter().all(|e| e.total_bytes == 300_000));
        }
        assert_eq!(
            std::fs::read(tmp.path().join("whisper/other.bin")).unwrap(),
            b"keep"
        );
        assert!(
            !tmp.path().join("whisper").join(MANIFEST).exists(),
            "no manifest for single files"
        );
        // Present: no request, one event at 100 %.
        let hits = srv.hits();
        let (events, cb) = recorder();
        store
            .ensure_file(
                "org/stt",
                "rev",
                &file,
                &dest,
                &cb,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(srv.hits(), hits);
        assert_eq!(
            events.lock().unwrap().last().unwrap().downloaded_bytes,
            300_000
        );
        // A wrong hash is refused and nothing is kept.
        let bad = PinnedFile {
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            ..file
        };
        let dest2 = tmp.path().join("whisper/sub/ggml-x.bin");
        let err = store
            .ensure_file(
                "org/stt",
                "rev",
                &bad,
                &dest2,
                &|_| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Corrupt { .. }), "{err:?}");
        assert!(!dest2.exists() && !part_path(&dest2).exists());
        let unsafe_path = PinnedFile {
            path: "../x.bin",
            ..file
        };
        assert!(matches!(
            store
                .ensure_file(
                    "org/stt",
                    "rev",
                    &unsafe_path,
                    &dest2,
                    &|_| {},
                    &CancellationToken::new()
                )
                .await,
            Err(EngineError::Protocol(_))
        ));
    }

    #[tokio::test]
    async fn any_url_downloads_resumes_and_is_hashed() {
        use sha2::{Digest, Sha256};
        let a = data(200_000, 12);
        let sha: String = Sha256::digest(&a)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect();
        let srv = FileServer::start(vec![("/releases/x.tar.gz".into(), a.clone())]);
        srv.set_fault("/releases/x.tar.gz", Fault::DropAfter(50_000));
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::new(tmp.path());
        let dest = tmp.path().join("dl/x.tar.gz");
        let url = format!("{}/releases/x.tar.gz", srv.url());
        let (events, cb) = recorder();
        store
            .ensure_url(
                &url,
                "x.tar.gz",
                200_000,
                Some(&sha),
                &dest,
                &cb,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), a);
        assert_eq!(srv.ranges("/releases/x.tar.gz").len(), 2, "resumed");
        assert_eq!(
            events.lock().unwrap().last().unwrap().downloaded_bytes,
            200_000
        );
        // Present: no request.
        let hits = srv.hits();
        store
            .ensure_url(
                &url,
                "x.tar.gz",
                200_000,
                Some(&sha),
                &dest,
                &|_| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(srv.hits(), hits);
        // Wrong hash: refused, nothing kept.
        let dest2 = tmp.path().join("dl/y.tar.gz");
        let err = store
            .ensure_url(
                &url,
                "y.tar.gz",
                200_000,
                Some("00"),
                &dest2,
                &|_| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&err, EngineError::Corrupt { file } if file == "y.tar.gz"),
            "{err:?}"
        );
        assert!(!dest2.exists() && !part_path(&dest2).exists());
    }

    #[tokio::test]
    async fn http_errors_are_reported() {
        let srv = server(&[]);
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(tmp.path(), &srv.url());
        let (_, cb) = recorder();
        let err = store
            .ensure(&SPEC, &cb, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Download { .. }), "{err}");
    }

    /// Network: cancel a real Hugging Face download midway, resume it (Range
    /// through HF's CDN redirect), and check the bytes against the LFS hash.
    #[tokio::test]
    #[ignore]
    async fn resumes_real_hugging_face_download() {
        use sha2::{Digest, Sha256};
        let one = ModelSpec {
            select: |p| p == "tokenizer.json",
            recursive: false,
            ..*OMNIVOICE
        };
        let tmp = tempfile::tempdir().unwrap();
        let store = ModelStore::new(tmp.path());
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        let stop = move |p: DownloadProgress| {
            if p.downloaded_bytes > 3_000_000 {
                c2.cancel();
            }
        };
        let err = store.ensure(&one, &stop, &cancel).await.unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        let part = store.dir(&one).join("tokenizer.json.part");
        let partial = std::fs::metadata(&part).unwrap().len();
        assert!(partial > 0 && partial < 11_423_986, "{partial}");
        let (events, cb) = recorder();
        store
            .ensure(&one, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(events.lock().unwrap()[0].downloaded_bytes, partial);
        let data = std::fs::read(store.dir(&one).join("tokenizer.json")).unwrap();
        let hash: String = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hash,
            "408f669b7e2b045fdf54201d815bd364e6667dbd845115da81239c40bc6dcfd1"
        );
    }

    fn sha_of(b: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    }

    #[tokio::test]
    async fn a_gated_file_sends_the_token_to_the_hub_only_and_not_through_the_redirect() {
        let body = data(70_000, 7);
        let srv = FileServer::start(vec![("/cdn/blob".to_string(), body.clone())]);
        srv.redirect(
            "/org/gated/resolve/abc/m.bin",
            &format!("{}/cdn/blob", srv.url()),
        );
        srv.require_token("/org/gated/resolve/abc/m.bin", "hf_good");
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(dir.path(), &srv.url());
        let (_, cb) = recorder();
        let url = format!("{}/org/gated/resolve/abc/m.bin", srv.url());
        let dest = dir.path().join("m.bin");
        let cancel = CancellationToken::new();
        // No token: the Hub's 401 says so, nothing is written.
        let e = store
            .ensure_url_authorized(&url, "m.bin", 70_000, None, &dest, None, &cb, &cancel)
            .await
            .unwrap_err();
        assert!(matches!(
            e,
            EngineError::HfAccess {
                reason: crate::error::HfAccessReason::TokenMissing,
                ..
            }
        ));
        // Another account's token: 403, terms not accepted.
        let e = store
            .ensure_url_authorized(
                &url,
                "m.bin",
                70_000,
                None,
                &dest,
                Some("hf_other"),
                &cb,
                &cancel,
            )
            .await
            .unwrap_err();
        assert!(matches!(
            e,
            EngineError::HfAccess {
                reason: crate::error::HfAccessReason::TermsNotAccepted,
                ..
            }
        ));
        // The right one: the Hub gets it, the CDN never does.
        store
            .ensure_url_authorized(
                &url,
                "m.bin",
                70_000,
                Some(&sha_of(&body)),
                &dest,
                Some("hf_good"),
                &cb,
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(
            srv.auth("/org/gated/resolve/abc/m.bin")
                .last()
                .cloned()
                .flatten()
                .as_deref(),
            Some("Bearer hf_good")
        );
        assert!(srv.auth("/cdn/blob").iter().all(Option::is_none));
    }

    #[tokio::test]
    async fn a_token_never_goes_to_another_host() {
        let body = data(1000, 3);
        let other = FileServer::start(vec![("/x.bin".to_string(), body.clone())]);
        let hub = FileServer::start(vec![]);
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(dir.path(), &hub.url());
        assert!(store.may_carry_token(&format!("{}/org/r/resolve/a/x", hub.url())));
        assert!(!store.may_carry_token(&format!("{}/x.bin", other.url())));
        // The real Hub over https, never plain http nor a look-alike host.
        let real = ModelStore::new(dir.path());
        assert!(real.may_carry_token("https://huggingface.co/kyutai/pocket-tts/resolve/x/y"));
        assert!(!real.may_carry_token("https://huggingface.co.evil.example/x"));
        assert!(!real.may_carry_token("http://huggingface.co/x"));
        let (_, cb) = recorder();
        store
            .ensure_url_authorized(
                &format!("{}/x.bin", other.url()),
                "x.bin",
                1000,
                Some(&sha_of(&body)),
                &dir.path().join("x.bin"),
                Some("hf_secret"),
                &cb,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(other.auth("/x.bin"), vec![None]);
    }

    #[tokio::test]
    async fn a_gated_hash_is_resolved_from_the_pinned_revision_with_the_token() {
        let listing = format!(
            r#"[{{"type":"file","path":"languages/fr/model.safetensors","size":12,"lfs":{{"oid":"{}","size":12}}}}]"#,
            "ab".repeat(32)
        );
        let srv = FileServer::start(vec![(
            "/api/models/org/gated/tree/0123/languages/fr".to_string(),
            listing.into_bytes(),
        )]);
        srv.require_token("/api/models/org/gated/tree/0123/languages/fr", "hf_good");
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(dir.path(), &srv.url());
        let f = crate::tts_models::ModelFile {
            path: "fr/model.safetensors".into(),
            repo: Some("org/gated".into()),
            revision: Some("0123".into()),
            repo_path: Some("languages/fr/model.safetensors".into()),
            url: None,
            size: 12,
            sha256: String::new(),
            language: Some("fr".into()),
            variant: None,
            gated: true,
        };
        assert_eq!(
            store.resolve_sha256(&f, "hf_good").await.unwrap(),
            "ab".repeat(32)
        );
        assert!(matches!(
            store.resolve_sha256(&f, "hf_bad").await.unwrap_err(),
            EngineError::HfAccess { .. }
        ));
        let mut wrong = f.clone();
        wrong.size = 13;
        assert!(matches!(
            store.resolve_sha256(&wrong, "hf_good").await.unwrap_err(),
            EngineError::Download { .. }
        ));
    }

    #[tokio::test]
    async fn seed_dir_reuses_matching_files_unless_disabled() {
        let body = b"model weights payload".to_vec();
        let hash = {
            use sha2::{Digest, Sha256};
            format!("{:x}", Sha256::digest(&body))
        };
        let seed = tempfile::tempdir().unwrap();
        let seeded = seed.path().join("nemotron/model.gguf");
        std::fs::create_dir_all(seeded.parent().unwrap()).unwrap();
        std::fs::write(&seeded, &body).unwrap();

        let srv = FileServer::start(vec![("/model.gguf".into(), body.clone())]);
        let dst = tempfile::tempdir().unwrap();
        let store = ModelStore::with_endpoint(dst.path(), &srv.url())
            .with_seed_dir(Some(seed.path().to_path_buf()));
        let dest = dst.path().join("nemotron/model.gguf");
        let (ev, cb) = recorder();
        store
            .ensure_url(
                &format!("{}/model.gguf", srv.url()),
                "model.gguf",
                body.len() as u64,
                Some(&hash),
                &dest,
                &cb,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(srv.hits(), 0, "seed file should avoid any network request");
        assert_eq!(
            ev.lock().unwrap().last().unwrap().downloaded_bytes,
            body.len() as u64
        );

        // When the user explicitly disables reuse, it downloads over HTTP.
        std::fs::remove_file(&dest).unwrap();
        store.set_reuse_seed(false);
        store
            .ensure_url(
                &format!("{}/model.gguf", srv.url()),
                "model.gguf",
                body.len() as u64,
                Some(&hash),
                &dest,
                &cb,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
        assert_eq!(srv.hits(), 1);
    }
}
