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

//! Voice separators: music and effects out, the voices kept, before the
//! voices of a video are told apart (`isolate`). A separator is not a TTS
//! model, but it runs the same way: a manifest shipped with the app
//! (`crates/engine/separators/<id>/`: `manifest.toml`, its own
//! `pyproject.toml` + `uv.lock` installed with `uv sync --frozen` into
//! `<root>/python-envs/<id>/`, an `adapter.py`), files fetched by the Rust
//! downloader (resumable, size and SHA-256 checked) into
//! `<root>/models/separators/<id>/`, and the shared offline `host.py`
//! (`tts-models/host.py`, its `separate` op) over the sidecar protocol.
//!
//! **Residency**: a separator is heavy (3.7 GB for Mel-Band RoFormer on the
//! CPU). The engine applies the memory-fit rule before it starts, keeps it
//! away from the local language model and the heavy voice models for the
//! whole separation (`Engine::separate_vocals`), and **kills the process
//! after every use** (torch keeps its memory until exit).
//!
//! The registered one: Mel-Band RoFormer (vocals), chosen by the voice
//! isolation trial (`~/Dev/voice-isolation-trial`, 2026-11-25).

use crate::error::{EngineError, Result};
use crate::facts::MemoryNeed;
use crate::models::{DownloadProgress, ModelStore};
use crate::pyenv::PythonEnv;
use crate::sidecar::{Sidecar, SidecarConfig};
use crate::tts_models::{EnvironmentSpec, License, MemorySpec, ModelFile, PythonSpec};
use serde::Deserialize;
use serde_json::json;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use tokio_util::sync::CancellationToken;

/// Written in the model folder once every file is in place and checked.
const COMPLETE_MARKER: &str = ".complete";

/// One separator's shipped sources, embedded in the binary.
#[derive(Debug, Clone, Copy)]
pub struct Shipped {
    pub dir: &'static str,
    pub manifest: &'static str,
    pub pyproject: &'static str,
    pub lock: &'static str,
    pub adapter: &'static str,
}

macro_rules! shipped {
    ($dir:literal) => {
        Shipped {
            dir: $dir,
            manifest: include_str!(concat!("../../separators/", $dir, "/manifest.toml")),
            pyproject: include_str!(concat!("../../separators/", $dir, "/pyproject.toml")),
            lock: include_str!(concat!("../../separators/", $dir, "/uv.lock")),
            adapter: include_str!(concat!("../../separators/", $dir, "/adapter.py")),
        }
    };
}

/// Every separator shipped, in order of preference.
pub const SHIPPED: &[Shipped] = &[shipped!("melband-roformer-vocals")];

/// `manifest.toml` of a separator.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeparatorManifest {
    pub id: String,
    pub name: String,
    pub description: String,
    pub upstream: Vec<String>,
    /// The stem it keeps ("vocals").
    pub stem: String,
    /// What it takes and gives back.
    pub sample_rate: u32,
    pub channels: u16,
    /// Devices to try, in order (`cpu` only for now).
    pub devices: Vec<String>,
    pub python: PythonSpec,
    /// Seconds of work per second of audio, measured: the estimate shown
    /// before a long separation.
    pub secs_per_audio_sec: f64,
    #[serde(default)]
    pub notes: Vec<String>,
    pub license: License,
    pub files: Vec<ModelFile>,
    pub memory: MemorySpec,
    pub environment: EnvironmentSpec,
}

impl SeparatorManifest {
    pub fn parse(text: &str) -> std::result::Result<Self, String> {
        let m: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        m.validate()?;
        Ok(m)
    }

    /// The rules a shipped separator follows: licences with URLs, every
    /// file pinned (size, SHA-256, a 40-character revision or an https
    /// URL), a memory figure with its source.
    pub fn validate(&self) -> std::result::Result<(), String> {
        let fail = |w: &str| Err(format!("{}: {w}", self.id));
        let id_ok = !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !id_ok {
            return fail("bad id");
        }
        let l = &self.license;
        if [&l.code, &l.code_url, &l.weights, &l.weights_url]
            .iter()
            .any(|s| s.trim().is_empty())
            || !l.code_url.starts_with("https://")
            || !l.weights_url.starts_with("https://")
        {
            return fail(
                "the licences of the code and of the weights, with https URLs, are required",
            );
        }
        if self.files.is_empty() {
            return fail("no file to download");
        }
        for f in &self.files {
            if !crate::models::safe_relative(&f.path)
                || f.size == 0
                || f.sha256.len() != 64
                || !f.sha256.chars().all(|c| c.is_ascii_hexdigit())
            {
                return fail("every file needs a safe path, a size and a SHA-256");
            }
            match (&f.url, &f.repo, &f.revision) {
                (Some(u), None, None) if u.starts_with("https://") => {}
                (None, Some(_), Some(rev)) if rev.len() == 40 => {}
                _ => return fail("every file needs an https url or a pinned revision"),
            }
        }
        if self.memory.source != "measured"
            || self.memory.max_bytes.is_none_or(|b| b == 0)
            || self.memory.note.as_deref().is_none_or(|n| n.len() < 20)
        {
            return fail("a separator's memory must be measured, with its note");
        }
        if self.devices.is_empty() || self.devices.iter().any(|d| d != "cpu") {
            return fail("separators run on the CPU");
        }
        if self.channels != 2 || self.sample_rate == 0 || self.secs_per_audio_sec <= 0.0 {
            return fail("stereo, a rate and a speed are required");
        }
        Ok(())
    }

    pub fn download_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    pub fn install_bytes(&self) -> u64 {
        self.download_bytes() + self.environment.estimate_bytes
    }

    pub fn memory_need(&'static self) -> MemoryNeed {
        MemoryNeed::Measured {
            min_bytes: self.memory.min_bytes.unwrap_or(0),
            max_bytes: self.memory.max_bytes.unwrap_or(0),
            note: self.memory.note.as_deref().unwrap_or(""),
        }
    }

    /// Bytes planned before it loads.
    pub fn planning_bytes(&self) -> u64 {
        self.memory.max_bytes.unwrap_or(0)
    }

    /// A revision string for the record (`voice.json`): the first file's
    /// pinned revision, or its hash.
    pub fn revision(&self) -> String {
        self.files
            .first()
            .map(|f| {
                f.revision
                    .clone()
                    .unwrap_or_else(|| f.sha256.chars().take(12).collect())
            })
            .unwrap_or_default()
    }

    pub fn model_dir(&self, root: &Path) -> PathBuf {
        root.join("models").join("separators").join(&self.id)
    }

    pub fn env_dir(&self, root: &Path) -> PathBuf {
        root.join("python-envs").join(&self.id)
    }

    fn shipped(&self) -> Option<&'static Shipped> {
        SHIPPED
            .iter()
            .zip(MANIFESTS.iter())
            .find_map(|(s, m)| m.as_ref().filter(|m| m.id == self.id).map(|_| s))
    }
}

static MANIFESTS: LazyLock<Vec<Option<&'static SeparatorManifest>>> = LazyLock::new(|| {
    SHIPPED
        .iter()
        .map(|s| match SeparatorManifest::parse(s.manifest) {
            Ok(m) => Some(&*Box::leak(Box::new(m))),
            Err(e) => {
                log::error!("separator manifest {} skipped: {e}", s.dir);
                None
            }
        })
        .collect()
});

pub fn manifests() -> impl Iterator<Item = &'static SeparatorManifest> {
    MANIFESTS.iter().filter_map(|m| *m)
}

pub fn manifest(id: &str) -> Option<&'static SeparatorManifest> {
    manifests().find(|m| m.id == id)
}

/// Stereo float audio, channels apart.
#[derive(Debug, Clone, PartialEq)]
pub struct Stereo {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub rate: u32,
}

impl Stereo {
    pub fn frames(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    pub fn secs(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate.max(1))
    }

    /// The mean of the two channels.
    pub fn mono(&self) -> Vec<f32> {
        self.left
            .iter()
            .zip(&self.right)
            .map(|(l, r)| 0.5 * (l + r))
            .collect()
    }

    pub fn interleaved(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.frames() * 2);
        for (l, r) in self.left.iter().zip(&self.right) {
            out.push(*l);
            out.push(*r);
        }
        out
    }

    pub fn from_interleaved(x: &[f32], rate: u32) -> Self {
        let (mut left, mut right) = (
            Vec::with_capacity(x.len() / 2),
            Vec::with_capacity(x.len() / 2),
        );
        for f in x.as_chunks::<2>().0 {
            left.push(f[0]);
            right.push(f[1]);
        }
        Self { left, right, rate }
    }

    /// Both channels resampled to `rate` (float, no clipping).
    pub fn resampled(&self, rate: u32) -> Result<Self> {
        if rate == self.rate {
            return Ok(self.clone());
        }
        let r = |x: &Vec<f32>| {
            crate::zonos::audio::resample(
                &crate::zonos::audio::Mono {
                    samples: x.clone(),
                    rate: self.rate,
                },
                rate,
            )
            .map(|m| m.samples)
        };
        Ok(Self {
            left: r(&self.left)?,
            right: r(&self.right)?,
            rate,
        })
    }
}

fn write_f32(path: &Path, x: &[f32]) -> Result<()> {
    let mut bytes = Vec::with_capacity(x.len() * 4);
    for v in x {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, bytes).map_err(|e| EngineError::io(path, e))
}

fn read_f32(path: &Path) -> Result<Vec<f32>> {
    let b = std::fs::read(path).map_err(|e| EngineError::io(path, e))?;
    Ok(b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}

/// A development shortcut (like the other `CLONE_STUDIO_*` ones): an
/// interpreter that already has the separator's packages (the trials' torch
/// environment) instead of the managed one, and extra import folders for
/// it. Never set in a build users get.
#[derive(Debug, Clone, Default)]
pub struct DevPython {
    pub python: Option<PathBuf>,
    pub extra_path: Option<OsString>,
}

impl DevPython {
    pub fn from_env() -> Self {
        Self {
            python: std::env::var_os("CLONE_STUDIO_SEPARATOR_PYTHON").map(PathBuf::from),
            extra_path: std::env::var_os("CLONE_STUDIO_SEPARATOR_PYTHONPATH"),
        }
    }
}

/// What a separation reports.
#[derive(Debug, Clone, PartialEq)]
pub struct SeparationInfo {
    pub elapsed_secs: f64,
    pub peak_rss_mb: Option<f64>,
}

/// One separator: its environment, its process, its files.
pub struct Separator {
    manifest: &'static SeparatorManifest,
    env: Arc<PythonEnv>,
    sidecar: Sidecar,
    model_dir: PathBuf,
    dev: bool,
}

impl Separator {
    /// `parts` as for the manifest TTS models; `dev` replaces the managed
    /// interpreter when it names one.
    pub fn new(
        manifest: &'static SeparatorManifest,
        parts: &crate::tts_models::PythonTtsParts,
        dev: &DevPython,
    ) -> Option<Self> {
        let s = manifest.shipped()?;
        let project = crate::pyenv::PythonProject {
            label: manifest.name.clone(),
            pyproject: s.pyproject,
            lock: s.lock,
            scripts: vec![
                ("host.py", crate::tts_models::HOST_PY),
                ("adapter.py", s.adapter),
            ],
            python_range: manifest.python.range.clone(),
            managed_python: manifest.python.managed.clone(),
        };
        let env = Arc::new(PythonEnv::for_project(
            parts.root.clone(),
            manifest.env_dir(&parts.root),
            project,
            parts.uv_path.clone(),
        ));
        let model_dir = manifest.model_dir(&parts.root);
        let program = dev.python.clone().unwrap_or_else(|| env.python_path());
        let mut cfg = SidecarConfig::new(
            program,
            vec![
                "-I".into(),
                "-B".into(),
                env.project_dir().join("host.py").into(),
                env.project_dir().join("adapter.py").into(),
            ],
            model_dir.clone(),
        );
        cfg.device = crate::sidecar::DevicePreference::Cpu;
        cfg.log = parts.log.clone();
        cfg.registry = parts.registry.clone();
        cfg.kind = Box::leak(format!("separator:{}", manifest.id).into_boxed_str());
        cfg.label = manifest.name.as_str();
        cfg.start_timeout = std::time::Duration::from_secs(120);
        cfg.shutdown_timeout = std::time::Duration::from_secs(2);
        let mut vars = parts.env.clone();
        vars.push(("CS_MODEL_ID".into(), manifest.id.clone().into()));
        vars.push(("CS_DEVICES".into(), manifest.devices.join(",").into()));
        vars.push(("CS_MODEL_DIR".into(), model_dir.clone().into()));
        if let Some(p) = &dev.extra_path {
            vars.push(("CS_EXTRA_SYS_PATH".into(), p.clone()));
        }
        cfg.env = vars;
        let (penv, mdir, dev_python) = (env.clone(), model_dir.clone(), dev.python.is_some());
        cfg.prepare = Some(Arc::new(move || {
            let (penv, mdir) = (penv.clone(), mdir.clone());
            Box::pin(async move {
                let p2 = penv.clone();
                let (env_ok, files_ok) = tokio::task::spawn_blocking(move || {
                    (dev_python || p2.is_ready(), files_complete(manifest, &mdir))
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
                if !(env_ok && files_ok) {
                    return Err(EngineError::SeparatorNotInstalled(manifest.name.clone()));
                }
                penv.write_server_script().await.map(|_| ())
            })
        }));
        Some(Self {
            manifest,
            env,
            sidecar: Sidecar::new(cfg),
            model_dir,
            dev: dev.python.is_some(),
        })
    }

    /// Tests: run through `program args` (the real `host.py` with a fake
    /// adapter), nothing installed.
    #[doc(hidden)]
    pub fn with_program(
        manifest: &'static SeparatorManifest,
        parts: &crate::tts_models::PythonTtsParts,
        program: PathBuf,
        args: Vec<OsString>,
    ) -> Option<Self> {
        let mut me = Self::new(manifest, parts, &DevPython::default())?;
        let mut cfg = SidecarConfig::new(program, args, me.model_dir.clone());
        cfg.log = parts.log.clone();
        cfg.registry = parts.registry.clone();
        cfg.kind = "separator:test";
        cfg.label = manifest.name.as_str();
        cfg.start_timeout = std::time::Duration::from_secs(20);
        cfg.shutdown_timeout = std::time::Duration::from_secs(2);
        let mut vars = parts.env.clone();
        vars.push(("CS_DEVICES".into(), "cpu".into()));
        cfg.env = vars;
        me.sidecar = Sidecar::new(cfg);
        me.dev = true;
        Some(me)
    }

    pub fn manifest(&self) -> &'static SeparatorManifest {
        self.manifest
    }

    pub fn model_dir(&self) -> &Path {
        &self.model_dir
    }

    pub fn env_dir(&self) -> PathBuf {
        self.env.project_dir()
    }

    /// Environment ready (or the development interpreter) and every file in
    /// place. Blocking (a few stats).
    pub fn is_installed(&self) -> bool {
        (self.dev || self.env.is_ready()) && files_complete(self.manifest, &self.model_dir)
    }

    pub async fn pid(&self) -> Option<u32> {
        self.sidecar.pid().await
    }

    /// `(device, dtype)` while the separator sidecar is running; `None`
    /// otherwise.
    pub fn live_device_now(&self) -> Option<(Option<String>, Option<String>)> {
        self.sidecar.live_info_now()
    }

    /// Kills the process (the only way torch gives its memory back).
    pub async fn shutdown(&self) {
        self.sidecar.shutdown().await;
    }

    /// Installs what is missing: the files (resumed, size and SHA-256
    /// checked; or linked from `source_dir`, a development shortcut), then
    /// the environment (`uv sync --frozen`).
    pub async fn install(
        &self,
        store: &ModelStore,
        source_dir: Option<&Path>,
        progress: &(dyn Fn(Option<u64>, Option<u64>, Option<String>) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let m = self.manifest;
        let total = m.download_bytes();
        let mut done = 0u64;
        for f in &m.files {
            let dest = self.model_dir.join(&f.path);
            let local = source_dir.and_then(|d| {
                let name = Path::new(&f.path).file_name()?;
                [d.join(&m.id).join(&f.path), d.join(&f.path), d.join(name)]
                    .into_iter()
                    .find(|p| std::fs::metadata(p).is_ok_and(|md| md.len() == f.size))
            });
            if let Some(src) = local {
                let (base, size) = (done, f.size);
                let label = format!("linking {}", f.path);
                progress(Some(done), Some(total), Some(label.clone()));
                let checked = |read: u64| {
                    progress(
                        Some(base + read.min(size)),
                        Some(total),
                        Some(label.clone()),
                    )
                };
                crate::tts_models::place_local_file(&src, &dest, &f.sha256, &checked, cancel)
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
                    .ensure_url(&url, &f.path, f.size, Some(&f.sha256), &dest, &cb, cancel)
                    .await?;
            }
            done += f.size;
            progress(Some(done), Some(total), None);
        }
        if cancel.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        if !self.dev && !self.env.is_ready() {
            progress(None, None, None);
            let log = |line: &str| progress(None, None, Some(line.to_string()));
            self.env.ensure(&log, cancel).await?;
        } else {
            self.env.write_server_script().await?;
        }
        crate::pyenv::write_atomic(
            &self.model_dir.join(COMPLETE_MARKER),
            files_hash(m).as_bytes(),
        )
        .await?;
        progress(Some(total), Some(total), None);
        Ok(())
    }

    /// Stops the process and deletes the files and the environment.
    pub async fn remove(&self) -> Result<()> {
        self.sidecar.shutdown().await;
        for dir in [self.model_dir.clone(), self.env.project_dir()] {
            match tokio::fs::remove_dir_all(&dir).await {
                Ok(()) => log::info!("removed {}", dir.display()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&dir, e)),
            }
        }
        Ok(())
    }

    /// Bytes on disk of its files and environment. Blocking.
    pub fn disk_bytes(&self) -> u64 {
        crate::artifacts::disk_usage(&self.model_dir).unwrap_or(0)
            + crate::artifacts::disk_usage(&self.env.project_dir()).unwrap_or(0)
    }

    /// The stem of `audio` (resampled to the separator's rate and back),
    /// same length. Temporary files go in `work` (deleted after).
    /// `progress(fraction)` as chunks finish. The process is **killed
    /// after**, success or not; a cancel kills it at once. The caller holds
    /// the residency (see `Engine::separate_vocals`).
    pub async fn separate(
        &self,
        audio: &Stereo,
        work: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<(Stereo, SeparationInfo)> {
        let out = self.separate_inner(audio, work, progress, cancel).await;
        self.sidecar.shutdown().await;
        for f in [
            "separator-in.f32",
            "separator-out.f32",
            "separator-out.f32.tmp",
        ] {
            let _ = tokio::fs::remove_file(work.join(f)).await;
        }
        out
    }

    async fn separate_inner(
        &self,
        audio: &Stereo,
        work: &Path,
        progress: &(dyn Fn(f32) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<(Stereo, SeparationInfo)> {
        let rate = self.manifest.sample_rate;
        let (src, dst) = (
            work.join("separator-in.f32"),
            work.join("separator-out.f32"),
        );
        let (input, w, s2) = (audio.clone(), work.to_path_buf(), src.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
            std::fs::create_dir_all(&w).map_err(|e| EngineError::io(&w, e))?;
            write_f32(&s2, &input.resampled(rate)?.interleaved())
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))??;
        let params = json!({
            "input": src,
            "output": dst,
            "channels": 2,
            "sample_rate": rate,
        });
        let on = |p: crate::progress::VoiceProgress| {
            if let Some(f) = p.message.as_deref().and_then(|m| m.parse::<f32>().ok()) {
                progress(f.clamp(0.0, 1.0));
            }
        };
        let v = tokio::select! {
            _ = cancel.cancelled() => return Err(EngineError::Cancelled),
            r = self.sidecar.call("separate", params, true, &on) => r?,
        };
        let info = SeparationInfo {
            elapsed_secs: v["elapsed_secs"].as_f64().unwrap_or(0.0),
            peak_rss_mb: v["peak_rss_mb"].as_f64(),
        };
        let (orig_rate, frames) = (audio.rate, audio.frames());
        let stem = tokio::task::spawn_blocking(move || -> Result<Stereo> {
            let x = read_f32(&dst)?;
            let s = Stereo::from_interleaved(&x, rate).resampled(orig_rate)?;
            let mut s = s;
            s.left.resize(frames, 0.0);
            s.right.resize(frames, 0.0);
            Ok(s)
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))??;
        log::info!(
            "{} separated {:.1} s of audio in {:.1} s (peak {:?} MB)",
            self.manifest.name,
            audio.secs(),
            info.elapsed_secs,
            info.peak_rss_mb
        );
        Ok((stem, info))
    }
}

fn files_hash(m: &SeparatorManifest) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for f in &m.files {
        h.update(f.path.as_bytes());
        h.update([0]);
        h.update(f.size.to_le_bytes());
        h.update(f.sha256.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Every file at its size and the marker of this file list. Blocking.
fn files_complete(m: &SeparatorManifest, dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(COMPLETE_MARKER)).is_ok_and(|h| h.trim() == files_hash(m))
        && m.files.iter().all(|f| {
            std::fs::metadata(dir.join(&f.path)).is_ok_and(|md| md.is_file() && md.len() == f.size)
        })
}

/// What the Models screen and the tools show of a separator.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeparatorInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub licence: String,
    pub licence_url: String,
    pub attribution: Option<String>,
    pub download_bytes: u64,
    pub install_bytes: u64,
    pub installed: bool,
    pub disk_bytes: u64,
    pub memory_note: Option<String>,
}

#[cfg(test)]
mod tests;
