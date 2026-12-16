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

//! [`PythonTts`]: one manifest model, run by `host.py` and its adapter in
//! the model's own Python environment, over the sidecar protocol
//! ([`Sidecar`]). It also installs the model (environment, then each file,
//! resumable and hashed) and removes it.

use super::{Manifest, ModelFile, ResidencyClass, Selection};
use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore};
use crate::pyenv::PythonEnv;
use crate::sidecar::{DevicePreference, LogSink, Sidecar, SidecarConfig};
use crate::tts::{
    CreateVoiceRequest, GenerateInfo, GenerateRequest, ProgressFn, TtsEngine, VoiceInfo,
};
use async_trait::async_trait;
use serde_json::json;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_util::sync::CancellationToken;

/// Written in the model folder once every file is in place and checked.
const COMPLETE_MARKER: &str = ".complete";

/// A sentence per language for previewing a preset voice.
pub const SAMPLE_TEXTS: &[(&str, &str)] = &[
    ("fr", "Bonjour, voici ma voix. J'espère qu'elle vous plaît."),
    ("en", "Hello, this is my voice. I hope you like it."),
    ("es", "Hola, esta es mi voz. Espero que te guste."),
    ("it", "Ciao, questa è la mia voce. Spero che ti piaccia."),
    ("pt", "Olá, esta é a minha voz. Espero que goste."),
    (
        "de",
        "Hallo, das ist meine Stimme. Ich hoffe, sie gefällt Ihnen.",
    ),
    (
        "nl",
        "Hallo, dit is mijn stem. Ik hoop dat je hem mooi vindt.",
    ),
    ("ja", "こんにちは、これが私の声です。"),
    ("zh", "你好，这是我的声音。希望你喜欢。"),
    ("hi", "नमस्ते, यह मेरी आवाज़ है।"),
];

/// The preview sentence for `language` (English when there is none).
pub fn sample_text(language: &str) -> &'static str {
    SAMPLE_TEXTS
        .iter()
        .find(|(l, _)| *l == language)
        .or_else(|| SAMPLE_TEXTS.iter().find(|(l, _)| *l == "en"))
        .map_or("Hello.", |(_, t)| t)
}

/// What every manifest engine shares, from the [`crate::Engine`].
#[derive(Clone)]
pub struct PythonTtsParts {
    /// The app data directory.
    pub root: PathBuf,
    pub uv_path: Option<PathBuf>,
    pub device: DevicePreference,
    pub log: LogSink,
    pub registry: Option<Arc<crate::children::ChildRegistry>>,
    /// Offline, cache-under-the-root variables (`sidecar_env`).
    pub env: Vec<(OsString, OsString)>,
}

pub struct PythonTts {
    manifest: &'static Manifest,
    env: Arc<PythonEnv>,
    sidecar: Sidecar,
    model_dir: PathBuf,
    /// The sidecar start whose offline status was checked last.
    checked_start: AtomicU32,
}

impl PythonTts {
    /// `None` when the manifest's sources are not shipped (never for a
    /// manifest from [`super::manifests`]).
    pub fn new(manifest: &'static Manifest, parts: &PythonTtsParts) -> Option<Self> {
        let project = super::python_project(manifest)?;
        let env = Arc::new(PythonEnv::for_project(
            parts.root.clone(),
            manifest.env_dir(&parts.root),
            project,
            parts.uv_path.clone(),
        ));
        let model_dir = manifest.model_dir(&parts.root.join("models"));
        let mut cfg = SidecarConfig::new(
            env.python_path(),
            vec![
                "-I".into(),
                "-B".into(),
                env.project_dir().join("host.py").into(),
                env.project_dir().join("adapter.py").into(),
            ],
            model_dir.clone(),
        );
        cfg.device = parts.device;
        cfg.log = parts.log.clone();
        cfg.registry = parts.registry.clone();
        cfg.kind = Box::leak(format!("tts:{}", manifest.id).into_boxed_str());
        cfg.label = manifest.name.as_str();
        // Loading a 3 GB model on a busy machine took up to 38 s in the trial.
        cfg.start_timeout = std::time::Duration::from_secs(120);
        let mut vars = parts.env.clone();
        vars.push(("CS_MODEL_ID".into(), manifest.id.clone().into()));
        vars.push(("CS_DEVICES".into(), manifest.devices.join(",").into()));
        vars.push((
            "CS_SAMPLE_RATE".into(),
            manifest.sample_rate.to_string().into(),
        ));
        vars.push(("CS_MODEL_DIR".into(), model_dir.clone().into()));
        for (k, v) in &manifest.env {
            vars.push((k.into(), v.into()));
        }
        cfg.env = vars;
        let (penv, mdir) = (env.clone(), model_dir.clone());
        cfg.prepare = Some(Arc::new(move || {
            let (penv, mdir) = (penv.clone(), mdir.clone());
            Box::pin(async move {
                let p2 = penv.clone();
                let (env_ok, files_ok) = tokio::task::spawn_blocking(move || {
                    (p2.is_ready(), files_complete(manifest, &mdir))
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
                if !(env_ok && files_ok) {
                    return Err(EngineError::ModelNotInstalled(crate::ModelId::from_static(
                        manifest.id.as_str(),
                    )));
                }
                penv.write_server_script().await.map(|_| ())
            })
        }));
        Some(Self {
            manifest,
            env,
            sidecar: Sidecar::new(cfg),
            model_dir,
            checked_start: AtomicU32::new(0),
        })
    }

    /// Tests: the engine for `manifest` run by `program args` (a fake
    /// adapter host) with `model_dir`, nothing installed.
    #[doc(hidden)]
    pub fn with_program(
        manifest: &'static Manifest,
        parts: &PythonTtsParts,
        program: PathBuf,
        args: Vec<OsString>,
    ) -> Option<Self> {
        let mut me = Self::new(manifest, parts)?;
        let mut cfg = SidecarConfig::new(program, args, me.model_dir.clone());
        cfg.log = parts.log.clone();
        cfg.registry = parts.registry.clone();
        cfg.kind = Box::leak(format!("tts:{}", manifest.id).into_boxed_str());
        cfg.label = manifest.name.as_str();
        cfg.start_timeout = std::time::Duration::from_secs(20);
        let mut vars = parts.env.clone();
        vars.push(("CS_MODEL_ID".into(), manifest.id.clone().into()));
        vars.push(("CS_DEVICES".into(), "cpu".into()));
        cfg.env = vars;
        me.sidecar = Sidecar::new(cfg);
        Some(me)
    }

    pub fn manifest(&self) -> &'static Manifest {
        self.manifest
    }

    pub fn model_dir(&self) -> &Path {
        &self.model_dir
    }

    pub fn env_dir(&self) -> PathBuf {
        self.env.project_dir()
    }

    pub fn python_env(&self) -> &Arc<PythonEnv> {
        &self.env
    }

    /// Environment ready and every file in place. Blocking (a few stats).
    pub fn is_installed(&self) -> bool {
        self.installed().is_some()
    }

    /// What is installed (languages, cloning parts), when the environment
    /// and every file of that selection are in place. Blocking.
    pub fn installed(&self) -> Option<Selection> {
        if !self.env.is_ready() {
            return None;
        }
        installed_selection(self.manifest, &self.model_dir)
    }

    pub fn heavy(&self) -> bool {
        self.manifest.residency == ResidencyClass::LikeOmnivoice
    }

    pub async fn pid(&self) -> Option<u32> {
        self.sidecar.pid().await
    }

    /// `(device, dtype)` reported by the Python host while running; `None`
    /// when not running.
    pub fn live_device_now(&self) -> Option<(Option<String>, Option<String>)> {
        self.sidecar.live_info_now()
    }

    /// Stops the process: the only way the memory of a torch model on MPS
    /// is given back.
    pub async fn shutdown(&self) {
        self.sidecar.shutdown().await;
    }

    /// Installs what is missing: the files (resumed, size and SHA-256 checked), then
    /// the environment (`uv sync --frozen` of the shipped lock).
    /// `source_dir`, a development shortcut, holds files to link or copy
    /// instead of downloading them (checked the same way).
    #[allow(clippy::too_many_arguments)]
    pub async fn install(
        &self,
        store: &ModelStore,
        source_dir: Option<&Path>,
        sel: &Selection,
        hf_token: Option<&str>,
        progress: &(dyn Fn(Option<u64>, Option<u64>, Option<String>) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let m = self.manifest;
        let files: Vec<&ModelFile> = m.files_for(sel).collect();
        let total: u64 = files.iter().map(|f| f.size).sum();
        let mut done = 0u64;
        let mut resolved: Vec<(String, String)> = Vec::new();
        for f in files {
            let dest = self.model_dir.join(&f.path);
            let sha = if f.sha256.is_empty() {
                // A gated file whose hash the Hub shows only to a token.
                let token = hf_token.ok_or(EngineError::HfAccess {
                    file: f.path.clone(),
                    reason: crate::error::HfAccessReason::TokenMissing,
                })?;
                let sha = store.resolve_sha256(f, token).await?;
                resolved.push((f.path.clone(), sha.clone()));
                sha
            } else {
                f.sha256.clone()
            };
            if let Some(src) = source_dir.and_then(|d| local_source(d, m, f)) {
                progress(Some(done), Some(total), Some(format!("copying {}", f.path)));
                // A local copy is checked whole before it is linked: its
                // bytes count as the file's progress, like a download's.
                let base = done;
                let size = f.size;
                let label = format!("copying {}", f.path);
                let checked = |read: u64| {
                    progress(
                        Some(base + read.min(size)),
                        Some(total),
                        Some(label.clone()),
                    )
                };
                place_local(&src, &dest, &sha, &checked, cancel).await?;
            } else if f.gated {
                let token = hf_token.ok_or(EngineError::HfAccess {
                    file: f.path.clone(),
                    reason: crate::error::HfAccessReason::TokenMissing,
                })?;
                let url = f.source_url(store.endpoint()).ok_or_else(|| {
                    EngineError::Internal(format!("{}: no source for {}", m.id, f.path))
                })?;
                let base = done;
                let cb = |p: DownloadProgress| {
                    progress(
                        Some(base + p.downloaded_bytes),
                        Some(total),
                        Some(f.path.clone()),
                    )
                };
                store
                    .ensure_url_authorized(
                        &url,
                        &f.path,
                        f.size,
                        Some(&sha),
                        &dest,
                        Some(token),
                        &cb,
                        cancel,
                    )
                    .await?;
            } else {
                let url = f.source_url(store.endpoint()).ok_or_else(|| {
                    EngineError::Internal(format!("{}: no source for {}", m.id, f.path))
                })?;
                let base = done;
                let cb = |p: DownloadProgress| {
                    progress(
                        Some(base + p.downloaded_bytes),
                        Some(total),
                        Some(f.path.clone()),
                    )
                };
                store
                    .ensure_url(&url, &f.path, f.size, Some(&sha), &dest, &cb, cancel)
                    .await?;
            }
            done += f.size;
            progress(Some(done), Some(total), None);
        }
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        if !self.env.is_ready() {
            progress(None, None, None);
            let log = |line: &str| progress(None, None, Some(line.to_string()));
            self.env.ensure(&log, cancel).await?;
        } else {
            self.env.write_server_script().await?;
        }
        progress(Some(total), Some(total), None);
        // Files of this model outside the selection (the presets-only
        // twin of a cloning file now installed): removed.
        let keep: Vec<&str> = m.files_for(sel).map(|f| f.path.as_str()).collect();
        for f in m.files.iter().filter(|f| !keep.contains(&f.path.as_str())) {
            let p = self.model_dir.join(&f.path);
            if tokio::fs::remove_file(&p).await.is_ok() {
                log::info!("{}: {} is no longer needed, removed", m.id, f.path);
            }
        }
        let marker = self.model_dir.join(COMPLETE_MARKER);
        let text = marker_text(m, sel, &resolved);
        crate::pyenv::write_atomic(&marker, text.as_bytes()).await?;
        Ok(())
    }

    /// Stops the process and deletes the model's files and environment;
    /// `keep_env` keeps an environment another installed entry shares (a
    /// user entry runs in its adapter's).
    pub async fn remove(&self, keep_env: bool) -> Result<()> {
        self.sidecar.shutdown().await;
        let mut dirs = vec![self.model_dir.clone()];
        if !keep_env {
            dirs.push(self.env.project_dir());
        }
        for dir in dirs {
            match tokio::fs::remove_dir_all(&dir).await {
                Ok(()) => log::info!("removed {}", dir.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&dir, e)),
            }
        }
        Ok(())
    }

    /// Bytes on disk of its files and of its environment. Blocking.
    pub fn disk_bytes(&self) -> (u64, u64) {
        (
            crate::artifacts::disk_usage(&self.model_dir).unwrap_or(0),
            crate::artifacts::disk_usage(&self.env.project_dir()).unwrap_or(0),
        )
    }

    /// Checks, once per process start, that the host runs offline.
    async fn checked(&self, progress: ProgressFn<'_>) -> Result<()> {
        let v = self
            .sidecar
            .call("status", json!({}), false, progress)
            .await?;
        let start = self.sidecar.starts().await;
        if self.checked_start.swap(start, Ordering::SeqCst) == start {
            return Ok(());
        }
        if v["offline"] != json!(true) {
            self.sidecar.shutdown().await;
            return Err(EngineError::Protocol(format!(
                "{} did not report running offline; stopped",
                self.manifest.name
            )));
        }
        Ok(())
    }
}

/// Every file of the installed selection at its size, and the marker of
/// that file list. Blocking.
pub(crate) fn files_complete(m: &Manifest, dir: &Path) -> bool {
    installed_selection(m, dir).is_some()
}

/// The `.complete` marker: the hash of the files installed; for a model
/// split by language or variant, a JSON object with that hash, the
/// selection and the SHA-256 resolved at install for gated files.
#[derive(serde::Serialize, serde::Deserialize)]
struct Marker {
    hash: String,
    #[serde(flatten)]
    selection: Selection,
    #[serde(default)]
    resolved: std::collections::BTreeMap<String, String>,
}

fn marker_text(m: &Manifest, sel: &Selection, resolved: &[(String, String)]) -> String {
    if !m.split() {
        return files_hash(m, sel);
    }
    let mut prior = std::collections::BTreeMap::new();
    prior.extend(resolved.iter().cloned());
    serde_json::to_string(&Marker {
        hash: files_hash(m, sel),
        selection: sel.clone(),
        resolved: prior,
    })
    .unwrap_or_default()
}

/// What is installed of `m` in `dir`, if the marker matches and every
/// file of its selection is there at its size. Blocking.
pub fn installed_selection(m: &Manifest, dir: &Path) -> Option<Selection> {
    let text = std::fs::read_to_string(dir.join(COMPLETE_MARKER)).ok()?;
    let text = text.trim();
    let sel = if m.split() {
        let marker: Marker = serde_json::from_str(text).ok()?;
        (marker.hash == files_hash(m, &marker.selection)).then_some(marker.selection)?
    } else {
        let sel = m.full_selection();
        (text == files_hash(m, &sel)).then_some(sel)?
    };
    let complete = m.files_for(&sel).all(|f| {
        std::fs::metadata(dir.join(&f.path)).is_ok_and(|md| md.is_file() && md.len() == f.size)
    });
    complete.then_some(sel)
}

pub(crate) fn files_hash(m: &Manifest, sel: &Selection) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for f in m.files_for(sel) {
        h.update(f.path.as_bytes());
        h.update([0]);
        h.update(f.size.to_le_bytes());
        h.update(f.sha256.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A file of `m` already on this machine under `dir`: `<dir>/<id>/<path>`,
/// `<dir>/<path>`, a Hugging Face cache layout
/// (`<dir>/models--<org>--<repo>/snapshots/<revision>/<repo path>`), or
/// `<dir>/<file name>` for a model that is not split, at its size.
pub(crate) fn local_source(dir: &Path, m: &Manifest, f: &ModelFile) -> Option<PathBuf> {
    let mut candidates = vec![dir.join(&m.id).join(&f.path), dir.join(&f.path)];
    if let (Some(repo), Some(rev)) = (&f.repo, &f.revision) {
        let repo_path = f.repo_path.as_deref().unwrap_or(&f.path);
        candidates.push(
            dir.join(format!("models--{}", repo.replace('/', "--")))
                .join("snapshots")
                .join(rev)
                .join(repo_path),
        );
    }
    // A bare file name is ambiguous when the model has one per language.
    if !m.split() {
        candidates.push(dir.join(Path::new(&f.path).file_name()?));
    }
    candidates
        .into_iter()
        .find(|p| std::fs::metadata(p).is_ok_and(|md| md.is_file() && md.len() == f.size))
}

/// Hard-links (or copies) `src` to `dest` and checks its hash.
///
/// The check reads the whole file, which takes long for gigabytes:
/// `checked` gets the bytes hashed so far about four times a second, and a
/// cancel stops it within a megabyte.
pub(crate) async fn place_local(
    src: &Path,
    dest: &Path,
    sha256: &str,
    checked: &(dyn Fn(u64) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<()> {
    let (src, dest, sha) = (src.to_path_buf(), dest.to_path_buf(), sha256.to_string());
    let read = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (seen, stop) = (read.clone(), cancel.clone());
    let mut work = tokio::task::spawn_blocking(move || -> Result<()> {
        // A Hugging Face cache snapshot holds symlinks to its blobs: link
        // the file itself, not the (relative) link.
        let src = std::fs::canonicalize(&src).map_err(|e| EngineError::io(&src, e))?;
        let actual = crate::models::sha256_file_watched(&src, &seen, &|| stop.is_cancelled())
            .map_err(|e| EngineError::io(&src, e))?
            .ok_or(EngineError::Cancelled)?;
        if !actual.eq_ignore_ascii_case(&sha) {
            return Err(EngineError::Corrupt {
                file: src.display().to_string(),
            });
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| EngineError::io(parent, e))?;
        }
        let _ = std::fs::remove_file(&dest);
        if std::fs::hard_link(&src, &dest).is_err() {
            std::fs::copy(&src, &dest).map_err(|e| EngineError::io(&dest, e))?;
        }
        Ok(())
    });
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(250));
    loop {
        tokio::select! {
            done = &mut work => {
                return done.map_err(|e| EngineError::Internal(e.to_string()))?;
            }
            _ = tick.tick() => checked(read.load(std::sync::atomic::Ordering::Relaxed)),
        }
    }
}

#[async_trait]
impl TtsEngine for PythonTts {
    async fn create_voice(
        &self,
        req: &CreateVoiceRequest,
        progress: ProgressFn<'_>,
    ) -> Result<VoiceInfo> {
        let model = crate::ModelId::from_static(self.manifest.id.as_str());
        if !self.manifest.capabilities.clones {
            return Err(EngineError::CloningUnsupported(model));
        }
        self.checked(progress).await?;
        let params = json!({
            "ref_audio": req.ref_wav,
            "ref_text": req.ref_text,
            "language": req.language,
            "output": req.profile_path,
        });
        let v = self
            .sidecar
            .call("create_voice", params, true, progress)
            .await?;
        serde_json::from_value(v)
            .map_err(|e| EngineError::Protocol(format!("create_voice result: {e}")))
    }

    async fn generate(
        &self,
        req: &GenerateRequest,
        progress: ProgressFn<'_>,
    ) -> Result<GenerateInfo> {
        self.checked(progress).await?;
        let params = json!({
            "text": req.text,
            "language": req.language,
            "voice": req.profile_path,
            "output": req.output_wav,
            "speed": req.options.speed,
            // The model's declared parameters (`model_params`), checked.
            "params": req.params,
        });
        let (dispatched, v) = self
            .sidecar
            .call_timed("generate", params, true, progress)
            .await?;
        let mut info: GenerateInfo = serde_json::from_value(v)
            .map_err(|e| EngineError::Protocol(format!("generate result: {e}")))?;
        info.dispatched_at = Some(dispatched);
        info.model = crate::ModelId::from_static(self.manifest.id.as_str());
        Ok(info)
    }

    async fn preload(&self, progress: ProgressFn<'_>) -> Result<()> {
        self.checked(progress).await?;
        self.sidecar.load(progress).await.map(|_| ())
    }

    /// Kills the process: torch on MPS keeps its memory until it exits.
    async fn unload(&self) -> Result<()> {
        self.sidecar.shutdown().await;
        Ok(())
    }
}

impl PythonTts {
    /// The device and timings of the current (or last) load.
    pub fn load_info(&self) -> Option<crate::LoadInfo> {
        self.sidecar.load_info()
    }
}
