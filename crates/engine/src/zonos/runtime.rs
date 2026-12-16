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

//! ZONOS3-Mini's native runtime: `zonos3-server`, `spk-encoder-cli` and the
//! ggml shared libraries they load, kept in `<root>/runtimes/zonos3-mini/`.
//!
//! The binaries name their libraries `@rpath/libggml*.0.dylib` (macOS) with
//! absolute rpaths into the build tree. Rather than rewrite load commands
//! (which also invalidates the ad-hoc signature), the libraries are copied
//! next to the binaries and every spawn puts that folder first on the
//! loader's search path ([`Runtime::library_env`]). `DYLD_LIBRARY_PATH` is
//! searched before rpaths, so the build tree is never used, even when it
//! still exists.
//!
//! A runtime is complete when `.runtime.json` lists files that all exist
//! with their recorded size, like the model manifests.
//!
//! Where it comes from, in this order ([`find_source`]):
//!
//! 1. **The runtime bundled with the app** (compiled per OS and shipped in
//!    the installer). The host passes its read-only folder (Tauri's resource
//!    directory); it holds the files and a `manifest.json` written by
//!    `scripts/build-zonos-runtime.ps1` (names, sizes, SHA-256, upstream
//!    commit, backend, flags). It is *copied* into `runtimes/zonos3-mini/`
//!    rather than run in place, so the rest of the engine (artifacts, the
//!    setup status, the library path, macOS's copy of a signed binary) is
//!    the same whatever the source; every copied file is hashed against the
//!    manifest. When the app is updated and its bundle differs from what
//!    was copied, [`Runtime::refresh_from_bundle`] copies it again before
//!    the next server start.
//! 2. **A local development build** (`CLONE_STUDIO_ZONOS3_BUILD`, see
//!    [`dev_build_dir`]): `tauri dev` has no bundle. A folder produced by
//!    the build script (it has a `manifest.json`) is treated as a bundle,
//!    hashes checked; a raw CMake build tree is copied by size only.
//! 3. Otherwise the clear error of [`dev_build_dir`].
//!
//! A runtime published as release archives ([`RuntimeSpec::release`]) is
//! found in another order: the development build when one is named (it is
//! what a developer is working on), the bundle, then the archive pinned for
//! this platform, downloaded by the resumable downloader, checked against
//! its size and SHA-256 and unpacked ([`Runtime::install_release`]); the
//! archive is a bundle (the files and their `manifest.json`), so every file
//! is hashed again as it is copied. A copy that is not the pinned commit is
//! replaced by the next install ([`Runtime::release_differs`]).

use crate::error::{EngineError, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

pub const SERVER_BIN: &str = "zonos3-server";
pub const ENCODER_BIN: &str = "spk-encoder-cli";
/// Size of the runtime, for display before anything is installed: the
/// macOS arm64 build (two binaries and five ggml libraries) is 23.5 MB, the
/// Windows x64 build the app ships (2026-11-26: two binaries, the Vulkan
/// backend, one CPU backend per x86-64 level, the app-local C++ runtime,
/// licences and manifest) 69.3 MB, 40 MB of it `ggml-vulkan.dll`.
pub const RUNTIME_BYTES_ESTIMATE: u64 = if cfg!(windows) {
    69_300_000
} else {
    23_500_000
};
/// Environment variable naming a local `servers/ggml/build` directory.
pub const BUILD_DIR_VAR: &str = "CLONE_STUDIO_ZONOS3_BUILD";
/// The manifest of a bundled runtime (written by the build script).
pub const BUNDLE_MANIFEST: &str = "manifest.json";
const MANIFEST: &str = ".runtime.json";

/// What tells one native runtime from another: this module installs any
/// set of binaries built by us with the ggml libraries they load, so a
/// second server kind reuses it with its own names.
#[derive(Debug, PartialEq, Eq)]
pub struct RuntimeSpec {
    /// The model's product name, for error messages.
    pub model: &'static str,
    /// The folder under `<root>/runtimes/`.
    pub dir: &'static str,
    /// The binaries a complete runtime holds, the server first.
    pub bins: &'static [&'static str],
    /// Environment variable naming a local build directory (development).
    pub build_var: &'static str,
    /// How to build it, said when there is neither bundle nor build.
    pub build_hint: &'static str,
    /// Data files the server reads from beside itself: copied from a
    /// development build when it has them, required of a release archive.
    pub extras: &'static [&'static str],
    /// The release archives this runtime is published as, if it is.
    pub release: Option<&'static Release>,
}

/// One published release of a runtime: an archive per platform, each the
/// output of the runtime's packaging script (the files and `manifest.json`).
#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    /// The release's tag.
    pub version: &'static str,
    /// The commit every archive was built from, as their manifests record
    /// it: what tells the pinned runtime from an older copy.
    pub commit: &'static str,
    pub assets: &'static [ReleaseAsset],
}

/// One release archive, pinned by size and SHA-256.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// `<os>-<arch>`, as `llm::runtime::current_target` spells it.
    pub target: &'static str,
    /// The ggml backend compiled in besides the CPU, as its manifest says.
    pub backend: &'static str,
    pub url: &'static str,
    pub file_name: &'static str,
    /// Bytes of the archive.
    pub size: u64,
    pub sha256: &'static str,
    /// Bytes of the files once installed (the manifest's files).
    pub installed_bytes: u64,
}

impl Release {
    /// The archive for `target`, if one is published.
    pub fn asset_for(&self, target: &str) -> Option<&'static ReleaseAsset> {
        self.assets.iter().find(|a| a.target == target)
    }

    /// The archive for this machine.
    pub fn current_asset(&self) -> Option<&'static ReleaseAsset> {
        self.asset_for(&crate::llm::runtime::current_target())
    }

    /// Whether an installed copy recorded as built from `installed_commit`
    /// must be replaced by this release: there is an archive for the
    /// platform, nothing else was chosen as the source (a development build
    /// named, a bundle shipped), and the copy is another build.
    pub fn replaces(
        &self,
        asset: Option<&ReleaseAsset>,
        other_source: bool,
        installed_commit: Option<&str>,
    ) -> bool {
        asset.is_some() && !other_source && installed_commit != Some(self.commit)
    }
}

/// ZONOS3-Mini's runtime.
pub const ZONOS: RuntimeSpec = RuntimeSpec {
    model: "ZONOS3-Mini",
    dir: "zonos3-mini",
    bins: &[SERVER_BIN, ENCODER_BIN],
    build_var: BUILD_DIR_VAR,
    build_hint: "scripts/build-zonos-runtime.ps1 on Windows, or servers/ggml of the ZONOS3-Mini repository",
    extras: &[],
    release: None,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    /// Where the files were copied from (diagnostics only).
    source: String,
    /// The upstream commit, for a runtime copied from a bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    /// `cpu`, `vulkan`, `metal`..., for a runtime copied from a bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backend: Option<String>,
    files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ManifestFile {
    name: String,
    size: u64,
    /// Checked at copy time; absent for a raw development build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

/// `manifest.json` of a bundled runtime. Only what the engine needs is
/// read; the script records more (build flags, toolchain) for people.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BundleManifest {
    pub upstream: BundleUpstream,
    /// The ggml backend compiled in besides the CPU: `cpu` (none),
    /// `vulkan`, `metal`.
    pub backend: String,
    pub files: Vec<BundleFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BundleUpstream {
    pub repo: String,
    pub commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BundleFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

impl BundleManifest {
    /// Reads and checks `<dir>/manifest.json`: both binaries listed, plain
    /// file names only (a manifest must not make the copy write outside the
    /// runtime folder), lower-case 64-digit hashes. Blocking.
    pub fn read(dir: &Path) -> Result<Self> {
        Self::read_for(&ZONOS, dir)
    }

    /// [`read`](Self::read) for the runtime `spec` describes.
    pub fn read_for(spec: &'static RuntimeSpec, dir: &Path) -> Result<Self> {
        let path = dir.join(BUNDLE_MANIFEST);
        let bad = |reason: String| EngineError::RuntimeInstall {
            model: spec.model,
            reason: format!("the bundled runtime's {}: {reason}", path.display()),
        };
        let data = std::fs::read(&path).map_err(|e| EngineError::io(&path, e))?;
        let m: Self = serde_json::from_slice(&data).map_err(|e| bad(e.to_string()))?;
        for b in spec.bins {
            if !m.files.iter().any(|f| f.name == exe(b)) {
                return Err(bad(format!("{} is not listed", exe(b))));
            }
        }
        for f in &m.files {
            if !plain_name(&f.name) || f.name == MANIFEST {
                return Err(bad(format!("{:?} is not a plain file name", f.name)));
            }
            if f.sha256.len() != 64
                || !f
                    .sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            {
                return Err(bad(format!("{} has no valid SHA-256", f.name)));
            }
        }
        Ok(m)
    }

    fn same_files(&self, installed: &Manifest) -> bool {
        self.files.len() == installed.files.len()
            && self.files.iter().all(|b| {
                installed.files.iter().any(|i| {
                    i.name == b.name && i.size == b.size && i.sha256.as_deref() == Some(&b.sha256)
                })
            })
    }
}

/// Where [`Runtime::install`] copies from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeSource {
    /// A folder with a `manifest.json`: the app's bundle, or the build
    /// script's output named by `CLONE_STUDIO_ZONOS3_BUILD`.
    Bundle(PathBuf),
    /// A raw CMake build tree (development).
    DevBuild(PathBuf),
    /// The release archive pinned for this platform, to download.
    Release(&'static ReleaseAsset),
}

/// The source to install from: the bundle when the host has one, else the
/// development build directory (an override, else `CLONE_STUDIO_ZONOS3_BUILD`),
/// else the error of [`dev_build_dir`]. Blocking.
/// Where the runtime is installed under the app data directory.
pub fn install_dir(root: &Path) -> PathBuf {
    install_dir_for(&ZONOS, root)
}

/// Where the runtime `spec` describes is installed.
pub fn install_dir_for(spec: &RuntimeSpec, root: &Path) -> PathBuf {
    root.join("runtimes").join(spec.dir)
}

pub fn find_source(bundle: Option<&Path>, build_override: Option<&Path>) -> Result<RuntimeSource> {
    find_source_for(&ZONOS, bundle, build_override)
}

/// [`find_source`] for the runtime `spec` describes.
pub fn find_source_for(
    spec: &'static RuntimeSpec,
    bundle: Option<&Path>,
    build_override: Option<&Path>,
) -> Result<RuntimeSource> {
    let bundle = bundle.filter(|b| b.join(BUNDLE_MANIFEST).is_file());
    let dev = |dir: PathBuf| {
        if dir.join(BUNDLE_MANIFEST).is_file() {
            RuntimeSource::Bundle(dir)
        } else {
            RuntimeSource::DevBuild(dir)
        }
    };
    let Some(release) = spec.release else {
        if let Some(b) = bundle {
            return Ok(RuntimeSource::Bundle(b.to_path_buf()));
        }
        return dev_build_dir_for(spec, build_override).map(dev);
    };
    // A published runtime: the build a developer names comes first, since
    // the bundle and the archive are what everyone else gets.
    if dev_build_named(spec, build_override) {
        return dev_build_dir_for(spec, build_override).map(dev);
    }
    if let Some(b) = bundle {
        return Ok(RuntimeSource::Bundle(b.to_path_buf()));
    }
    release
        .current_asset()
        .map(RuntimeSource::Release)
        .ok_or_else(|| EngineError::RuntimeNotInBuild {
            model: spec.model,
            detail: format!(
                "No release archive is published for this platform ({}): build it ({}) and \
                 set {} to its output or build directory",
                crate::llm::runtime::current_target(),
                spec.build_hint,
                spec.build_var
            ),
        })
}

/// A development build is named for `spec`: `build_override`, else its
/// environment variable when set and not empty.
pub fn dev_build_named(spec: &RuntimeSpec, build_override: Option<&Path>) -> bool {
    build_override.is_some() || std::env::var_os(spec.build_var).is_some_and(|v| !v.is_empty())
}

/// One file to install: its source and its name in the runtime folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeFile {
    pub source: PathBuf,
    pub name: String,
    pub size: u64,
    /// Expected hash of the copy (bundles); `None` copies by size only.
    pub sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Runtime {
    spec: &'static RuntimeSpec,
    dir: PathBuf,
    /// The host's bundled runtime folder, if it has one.
    bundle: Option<PathBuf>,
}

impl Runtime {
    /// `dir` is `<root>/runtimes/zonos3-mini`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            spec: &ZONOS,
            dir: dir.into(),
            bundle: None,
        }
    }

    /// The same, installed from the app's bundled runtime folder `bundle`
    /// when it holds one (see the module doc).
    pub fn with_bundle(dir: impl Into<PathBuf>, bundle: Option<PathBuf>) -> Self {
        Self {
            spec: &ZONOS,
            dir: dir.into(),
            bundle,
        }
    }

    /// The runtime `spec` describes, under `root`, installed from the
    /// app's bundled folder `bundle` when it holds one.
    pub fn for_spec(spec: &'static RuntimeSpec, root: &Path, bundle: Option<PathBuf>) -> Self {
        Self {
            spec,
            dir: install_dir_for(spec, root),
            bundle,
        }
    }

    pub fn spec(&self) -> &'static RuntimeSpec {
        self.spec
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn bundle(&self) -> Option<&Path> {
        self.bundle.as_deref()
    }

    /// The backend the installed runtime was built with (`cpu`, `vulkan`,
    /// `metal`), when it came from a bundle. Blocking.
    pub fn backend(&self) -> Option<String> {
        read_manifest(&self.dir).and_then(|m| m.backend)
    }

    /// True when a bundle is configured and readable and the installed
    /// copy is missing or is not exactly its files (an app update brought
    /// another runtime, or the copy came from a development build). Cheap:
    /// two small JSON files and the sizes. Blocking.
    pub fn bundle_differs(&self) -> bool {
        let Some(b) = self.bundle.as_deref() else {
            return false;
        };
        if !b.join(BUNDLE_MANIFEST).is_file() {
            return false;
        }
        let Ok(bm) = BundleManifest::read_for(self.spec, b) else {
            return false;
        };
        !(self.is_installed() && read_manifest(&self.dir).is_some_and(|m| bm.same_files(&m)))
    }

    /// Copies the bundle again when [`bundle_differs`](Self::bundle_differs).
    /// Returns whether it copied. Run before a server start: a server
    /// still running from the old copy would hold its files open (Windows).
    pub async fn refresh_from_bundle(&self, cancel: &CancellationToken) -> Result<bool> {
        let me = self.clone();
        let differs = tokio::task::spawn_blocking(move || me.bundle_differs())
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))?;
        let Some(b) = self.bundle.clone().filter(|_| differs) else {
            return Ok(false);
        };
        self.install_from_bundle(&b, &|_, _, _| {}, cancel).await?;
        Ok(true)
    }

    /// Installs from `source` (see [`find_source`]); a release archive is
    /// downloaded with `store`.
    pub async fn install(
        &self,
        source: &RuntimeSource,
        store: &crate::models::ModelStore,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        match source {
            RuntimeSource::Bundle(b) => self.install_from_bundle(b, progress, cancel).await,
            RuntimeSource::DevBuild(b) => self.install_from_build(b, progress, cancel).await,
            RuntimeSource::Release(a) => self.install_release(a, store, progress, cancel).await,
        }
    }

    /// True when the runtime is published as releases and the installed
    /// copy must be replaced by the pinned one ([`Release::replaces`]):
    /// an older build, or a copy from a development build that is no
    /// longer named. Blocking.
    pub fn release_differs(&self, build_override: Option<&Path>) -> bool {
        let Some(release) = self.spec.release else {
            return false;
        };
        let Some(installed) = read_manifest(&self.dir) else {
            return false;
        };
        let other_source = dev_build_named(self.spec, build_override)
            || self
                .bundle
                .as_deref()
                .is_some_and(|b| b.join(BUNDLE_MANIFEST).is_file());
        release.replaces(
            release.current_asset(),
            other_source,
            installed.commit.as_deref(),
        )
    }

    /// Downloads the pinned archive `asset` with `store` (resumable, size
    /// and SHA-256 checked), unpacks it beside the runtime folder and
    /// installs it as a bundle, every file hashed against the archive's
    /// manifest. `progress` counts the archive's bytes. A failed or
    /// cancelled install leaves the previous runtime untouched.
    pub async fn install_release(
        &self,
        asset: &'static ReleaseAsset,
        store: &crate::models::ModelStore,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let spec = self.spec;
        let commit = spec.release.map(|r| r.commit).ok_or_else(|| {
            EngineError::Internal(format!("{} has no published release", spec.model))
        })?;
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))?
            .to_path_buf();
        let archive = parent.join(".downloads").join(asset.file_name);
        let cb = |p: crate::models::DownloadProgress| {
            progress(p.downloaded_bytes, p.total_bytes, asset.file_name)
        };
        store
            .ensure_url(
                asset.url,
                asset.file_name,
                asset.size,
                Some(asset.sha256),
                &archive,
                &cb,
                cancel,
            )
            .await?;
        let unpacked = parent.join(format!(".{}.release", spec.dir));
        let (a, u) = (archive.clone(), unpacked.clone());
        let result = async {
            tokio::task::spawn_blocking(move || -> Result<()> {
                match std::fs::remove_dir_all(&u) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(EngineError::io(&u, e)),
                }
                std::fs::create_dir_all(&u).map_err(|e| EngineError::io(&u, e))?;
                let f = std::fs::File::open(&a).map_err(|e| EngineError::io(&a, e))?;
                // The archive is flat: plain names only, so nothing is
                // written outside the folder.
                extract_zip(
                    f,
                    &u,
                    spec.model,
                    &|name| plain_name(name).then(|| PathBuf::from(name)),
                    &|rel| spec.bins.iter().any(|b| rel.as_os_str() == exe(b).as_str()),
                )?;
                let m = BundleManifest::read_for(spec, &u)?;
                let bad = |reason: String| EngineError::RuntimeInstall {
                    model: spec.model,
                    reason,
                };
                if m.upstream.commit != commit {
                    return Err(bad(format!(
                        "{} was built from {}, not from the pinned {commit}",
                        asset.file_name, m.upstream.commit
                    )));
                }
                if let Some(x) = spec
                    .extras
                    .iter()
                    .find(|x| !m.files.iter().any(|f| f.name == **x))
                {
                    return Err(bad(format!("{} holds no {x}", asset.file_name)));
                }
                Ok(())
            })
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            let (u, spec) = (unpacked.clone(), self.spec);
            let (manifest, files) = tokio::task::spawn_blocking(move || plan_bundle_for(spec, &u))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
            self.install_files(
                files,
                asset.url.to_string(),
                Some(manifest.upstream.commit),
                Some(manifest.backend),
                &|_, _, _| {},
                cancel,
            )
            .await
        }
        .await;
        let _ = tokio::fs::remove_dir_all(&unpacked).await;
        // The archive is only needed once.
        let _ = tokio::fs::remove_file(&archive).await;
        result
    }

    /// Copies a bundled runtime, every file hashed against its manifest.
    pub async fn install_from_bundle(
        &self,
        bundle: &Path,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let (b, spec) = (bundle.to_path_buf(), self.spec);
        let (manifest, files) = tokio::task::spawn_blocking(move || plan_bundle_for(spec, &b))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
        self.install_files(
            files,
            bundle.display().to_string(),
            Some(manifest.upstream.commit),
            Some(manifest.backend),
            progress,
            cancel,
        )
        .await
    }

    pub fn server_path(&self) -> PathBuf {
        self.dir.join(exe(self.spec.bins[0]))
    }

    /// ZONOS3-Mini's speaker encoder.
    pub fn encoder_path(&self) -> PathBuf {
        self.dir.join(exe(ENCODER_BIN))
    }

    /// Cheap and offline: the manifest lists the binaries and every listed
    /// file has its size. Blocking.
    pub fn is_installed(&self) -> bool {
        let Some(m) = read_manifest(&self.dir) else {
            return false;
        };
        self.spec
            .bins
            .iter()
            .all(|b| m.files.iter().any(|f| f.name == exe(b)))
            && m.files.iter().all(|f| {
                std::fs::metadata(self.dir.join(&f.name))
                    .is_ok_and(|md| md.is_file() && md.len() == f.size)
            })
    }

    /// Bytes on disk according to the manifest, if installed.
    pub fn installed_bytes(&self) -> Option<u64> {
        read_manifest(&self.dir).map(|m| m.files.iter().map(|f| f.size).sum())
    }

    /// Environment that makes the binaries load the libraries of this
    /// folder: the platform's library search path, this folder first.
    pub fn library_env(&self) -> Vec<(OsString, OsString)> {
        let var = if cfg!(target_os = "macos") {
            "DYLD_LIBRARY_PATH"
        } else if cfg!(windows) {
            // Windows looks next to the executable first anyway.
            "PATH"
        } else {
            "LD_LIBRARY_PATH"
        };
        let mut paths = vec![self.dir.clone()];
        if let Some(old) = std::env::var_os(var) {
            paths.extend(std::env::split_paths(&old));
        }
        match std::env::join_paths(paths) {
            Ok(v) => vec![(var.into(), v)],
            Err(_) => vec![(var.into(), self.dir.clone().into())],
        }
    }

    /// Copies the runtime from a local build (see [`dev_build_dir`]) into a
    /// staging folder, then swaps it into place. `progress(done, total,
    /// file)` counts bytes. A cancelled or failed copy leaves the previous
    /// runtime, if any, untouched.
    pub async fn install_from_build(
        &self,
        build: &Path,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let (b, spec) = (build.to_path_buf(), self.spec);
        let files = tokio::task::spawn_blocking(move || plan_copy_for(spec, &b))
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
        self.install_files(
            files,
            build.display().to_string(),
            None,
            None,
            progress,
            cancel,
        )
        .await
    }

    /// Copies `files` into a staging folder, checks the hashes it has,
    /// writes `.runtime.json`, then swaps the folder into place.
    async fn install_files(
        &self,
        files: Vec<RuntimeFile>,
        source: String,
        commit: Option<String>,
        backend: Option<String>,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let total: u64 = files.iter().map(|f| f.size).sum();
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))?
            .to_path_buf();
        let name = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let staging = parent.join(format!(".{name}.staging"));
        let _ = tokio::fs::remove_dir_all(&staging).await;
        tokio::fs::create_dir_all(&staging)
            .await
            .map_err(|e| EngineError::io(&staging, e))?;

        let model = self.spec.model;
        let mut done = 0u64;
        progress(done, total, "");
        let result: Result<()> = async {
            for f in &files {
                if cancel.is_cancelled() {
                    return Err(EngineError::Cancelled);
                }
                let (src, dest) = (f.source.clone(), staging.join(&f.name));
                let (name, size, want) = (f.name.clone(), f.size, f.sha256.clone());
                // fs::copy follows symlinks (libggml.0.dylib -> .0.27.0) and
                // keeps the mode and, on macOS, the code signature. The copy
                // is hashed, not the source: that also catches a bad copy.
                tokio::task::spawn_blocking(move || {
                    std::fs::copy(&src, &dest).map_err(|e| EngineError::io(&src, e))?;
                    let len = std::fs::metadata(&dest)
                        .map_err(|e| EngineError::io(&dest, e))?
                        .len();
                    let hash_ok = match &want {
                        None => true,
                        Some(w) => {
                            crate::models::sha256_file(&dest)
                                .map_err(|e| EngineError::io(&dest, e))?
                                == *w
                        }
                    };
                    if len != size || !hash_ok {
                        return Err(EngineError::RuntimeInstall {
                            model,
                            reason: format!(
                                "{name} does not match its expected size or SHA-256 \
                                 after the copy: the bundled runtime or the disk is damaged \
                                 (reinstalling the app restores the bundle)"
                            ),
                        });
                    }
                    Ok(())
                })
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
                done += f.size;
                progress(done, total, &f.name);
            }
            let manifest = Manifest {
                source,
                commit,
                backend,
                files: files
                    .iter()
                    .map(|f| ManifestFile {
                        name: f.name.clone(),
                        size: f.size,
                        sha256: f.sha256.clone(),
                    })
                    .collect(),
            };
            let data = serde_json::to_vec_pretty(&manifest)
                .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            match tokio::fs::remove_dir_all(&self.dir).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&self.dir, e)),
            }
            tokio::fs::rename(&staging, &self.dir)
                .await
                .map_err(|e| EngineError::io(&self.dir, e))
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(&staging).await;
        }
        result
    }
}

/// The development path, used when the host has no bundled runtime (`tauri
/// dev`, examples, tests): a local `servers/ggml/build` directory of a
/// ZONOS3-Mini checkout, or the output folder of
/// `scripts/build-zonos-runtime.ps1`, given by `override_dir` or else by the
/// `CLONE_STUDIO_ZONOS3_BUILD` environment variable.
pub fn dev_build_dir(override_dir: Option<&Path>) -> Result<PathBuf> {
    dev_build_dir_for(&ZONOS, override_dir)
}

/// [`dev_build_dir`] for the runtime `spec` describes.
pub fn dev_build_dir_for(
    spec: &'static RuntimeSpec,
    override_dir: Option<&Path>,
) -> Result<PathBuf> {
    let var = spec.build_var;
    let dir = match override_dir {
        Some(d) => d.to_path_buf(),
        None => std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| EngineError::RuntimeNotInBuild {
                model: spec.model,
                detail: format!(
                    "For development, build it ({}) and set {var} to its output or build \
                     directory",
                    spec.build_hint
                ),
            })?,
    };
    if dir.is_dir() {
        Ok(dir)
    } else {
        Err(EngineError::RuntimeInstall {
            model: spec.model,
            reason: format!("{var} is not a directory: {}", dir.display()),
        })
    }
}

/// Where a build directory keeps its binaries: its root (Makefile and Ninja
/// builds, as on macOS), else the folders CMake's multi-config generators
/// (Visual Studio) and ggml's `bin` output use on Windows. The first folder
/// holding the server wins.
fn binary_dir(spec: &RuntimeSpec, build: &Path) -> PathBuf {
    let candidates = [
        build.to_path_buf(),
        build.join("Release"),
        build.join("bin"),
        build.join("bin").join("Release"),
        build.join("RelWithDebInfo"),
        build.join("bin").join("RelWithDebInfo"),
    ];
    candidates
        .iter()
        .find(|d| d.join(exe(spec.bins[0])).is_file())
        .cloned()
        .unwrap_or_else(|| build.to_path_buf())
}

/// What to copy from a build directory: both binaries from its root (see
/// [`binary_dir`]), and the ggml libraries under `ggml/src` or next to the
/// binaries by the names the binaries load them by (`libggml*.0.dylib` on
/// macOS, `libggml*.so.0` on Linux, `ggml*.dll` on Windows, where Windows
/// finds them next to the executable). Blocking.
pub fn plan_copy(build: &Path) -> Result<Vec<RuntimeFile>> {
    plan_copy_for(&ZONOS, build)
}

/// [`plan_copy`] for the runtime `spec` describes.
pub fn plan_copy_for(spec: &'static RuntimeSpec, build: &Path) -> Result<Vec<RuntimeFile>> {
    let bin_dir = binary_dir(spec, build);
    let mut files = Vec::new();
    for b in spec.bins {
        let src = bin_dir.join(exe(b));
        let md = std::fs::metadata(&src).map_err(|_| EngineError::RuntimeInstall {
            model: spec.model,
            reason: format!("{} is missing from {}", exe(b), build.display()),
        })?;
        files.push(RuntimeFile {
            source: src,
            name: exe(b),
            size: md.len(),
            sha256: None,
        });
    }
    let mut libs = Vec::new();
    collect_libs(&build.join("ggml/src"), 2, &mut libs);
    collect_libs(build, 0, &mut libs);
    // ggml's own output folder for shared libraries (`bin/<config>/` with
    // a multi-config generator), when the binaries are built elsewhere.
    collect_libs(&build.join("bin"), 1, &mut libs);
    if bin_dir != build {
        collect_libs(&bin_dir, 0, &mut libs);
    }
    libs.sort_by(|a, b| a.name.cmp(&b.name));
    libs.dedup_by(|a, b| a.name == b.name);
    files.extend(libs);
    // Data the server reads from beside itself, when the build has it.
    for name in spec.extras {
        let found = [bin_dir.as_path(), build]
            .iter()
            .map(|d| d.join(name))
            .find_map(|p| {
                std::fs::metadata(&p)
                    .ok()
                    .filter(|m| m.is_file())
                    .map(|m| (p, m))
            });
        if let Some((source, md)) = found {
            files.push(RuntimeFile {
                source,
                name: name.to_string(),
                size: md.len(),
                sha256: None,
            });
        }
    }
    Ok(files)
}

fn collect_libs(dir: &Path, depth: usize, out: &mut Vec<RuntimeFile>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        // `metadata` follows symlinks: the size of what gets copied.
        let Ok(md) = std::fs::metadata(&path) else {
            continue;
        };
        if md.is_dir() {
            if depth > 0 {
                collect_libs(&path, depth - 1, out);
            }
        } else if is_runtime_lib(&name) {
            out.push(RuntimeFile {
                source: path,
                name,
                size: md.len(),
                sha256: None,
            });
        }
    }
}

/// What to copy from a bundle: exactly the files its manifest lists, each
/// present with its size (the hash is checked on the copy). Blocking.
pub fn plan_bundle(bundle: &Path) -> Result<(BundleManifest, Vec<RuntimeFile>)> {
    plan_bundle_for(&ZONOS, bundle)
}

/// [`plan_bundle`] for the runtime `spec` describes.
pub fn plan_bundle_for(
    spec: &'static RuntimeSpec,
    bundle: &Path,
) -> Result<(BundleManifest, Vec<RuntimeFile>)> {
    let m = BundleManifest::read_for(spec, bundle)?;
    let files = m
        .files
        .iter()
        .map(|f| {
            let src = bundle.join(&f.name);
            match std::fs::metadata(&src) {
                Ok(md) if md.is_file() && md.len() == f.size => Ok(RuntimeFile {
                    source: src,
                    name: f.name.clone(),
                    size: f.size,
                    sha256: Some(f.sha256.clone()),
                }),
                _ => Err(EngineError::RuntimeInstall {
                    model: spec.model,
                    reason: format!(
                        "{} is missing from the bundled runtime {} or has the wrong size \
                         (reinstalling the app restores it)",
                        f.name,
                        bundle.display()
                    ),
                }),
            }
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((m, files))
}

/// The soname the binaries load (`libggml-cpu.0.dylib`), not the versioned
/// file it links to (`libggml-cpu.0.27.0.dylib`) nor the dev link
/// (`libggml-cpu.dylib`).
fn is_runtime_lib(name: &str) -> bool {
    let stem = if cfg!(target_os = "macos") {
        name.strip_prefix("lib")
            .and_then(|n| n.strip_suffix(".0.dylib"))
    } else if cfg!(windows) {
        name.strip_suffix(".dll")
    } else {
        name.strip_prefix("lib")
            .and_then(|n| n.strip_suffix(".so.0"))
    };
    stem.is_some_and(|s| s.starts_with("ggml") && !s.contains('.'))
}

/// A file name with no folder, drive or parent in it.
pub(crate) fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.contains('\0')
}

/// Extracts the entries of a zip archive that `kept` gives a place to into
/// `staging` and returns their total size; `executable` says which of them
/// get the execute bit (Unix). Refused (the whole extraction fails): an
/// encrypted entry, a symlink, a kept place met twice. `kept` matches whole
/// names, so no entry can be written outside `staging`. Blocking.
pub(crate) fn extract_zip(
    reader: impl std::io::Read + std::io::Seek,
    staging: &Path,
    model: &'static str,
    kept: &dyn Fn(&str) -> Option<PathBuf>,
    executable: &dyn Fn(&Path) -> bool,
) -> Result<u64> {
    let bad = |reason: String| EngineError::RuntimeInstall { model, reason };
    let unreadable = |e: zip::result::ZipError| bad(format!("unreadable archive: {e}"));
    let mut zip = zip::ZipArchive::new(reader).map_err(unreadable)?;
    let mut seen = std::collections::HashSet::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(unreadable)?;
        if entry.is_dir() {
            continue;
        }
        let name = String::from_utf8_lossy(entry.name_raw()).into_owned();
        let Some(rel) = kept(&name) else {
            continue;
        };
        if entry.is_symlink() || entry.encrypted() {
            return Err(bad(format!("unsafe archive: {name:?}")));
        }
        if !seen.insert(rel.clone()) {
            return Err(bad(format!("unsafe archive: {name:?} twice")));
        }
        let dest = staging.join(&rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| EngineError::io(p, e))?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| EngineError::io(&dest, e))?;
        total += std::io::copy(&mut entry, &mut out).map_err(|e| EngineError::io(&dest, e))?;
        #[cfg(unix)]
        if executable(&rel) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| EngineError::io(&dest, e))?;
        }
        #[cfg(not(unix))]
        let _ = executable;
    }
    Ok(total)
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A fake build tree laid out like servers/ggml/build on macOS.
    pub(crate) fn fake_build(root: &Path) -> PathBuf {
        let b = root.join("build");
        std::fs::create_dir_all(b.join("ggml/src/ggml-metal")).unwrap();
        std::fs::write(b.join(exe(SERVER_BIN)), vec![1u8; 1000]).unwrap();
        std::fs::write(b.join(exe(ENCODER_BIN)), vec![2u8; 300]).unwrap();
        std::fs::write(b.join("zonos3-cli"), b"not copied").unwrap();
        std::fs::write(b.join("libzonos3.a"), b"not copied").unwrap();
        let lib = |n: &str| {
            if cfg!(target_os = "macos") {
                format!("lib{n}.0.dylib")
            } else if cfg!(windows) {
                format!("{n}.dll")
            } else {
                format!("lib{n}.so.0")
            }
        };
        std::fs::write(b.join("ggml/src/libggml-base.0.27.0.real"), vec![3u8; 50]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            "libggml-base.0.27.0.real",
            b.join("ggml/src").join(lib("ggml-base")),
        )
        .unwrap();
        #[cfg(not(unix))]
        std::fs::write(b.join("ggml/src").join(lib("ggml-base")), vec![3u8; 50]).unwrap();
        std::fs::write(
            b.join("ggml/src/ggml-metal").join(lib("ggml-metal")),
            vec![4u8; 70],
        )
        .unwrap();
        // Versioned files and dev links are not what the binaries load.
        for skipped in [
            "libggml-cpu.0.27.0.dylib",
            "libggml-cpu.dylib",
            "libggml-cpu.so.0.27.0",
            "libggml-cpu.so",
        ] {
            std::fs::write(b.join("ggml/src").join(skipped), b"x").unwrap();
        }
        b
    }

    #[test]
    fn plans_binaries_and_libraries() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_build(tmp.path());
        let plan = plan_copy(&b).unwrap();
        let names: Vec<_> = plan.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names.len(), 4, "{names:?}");
        assert_eq!(&names[..2], &[exe(SERVER_BIN), exe(ENCODER_BIN)]);
        // Symlinks count with the size of their target.
        assert_eq!(plan.iter().map(|f| f.size).sum::<u64>(), 1420);

        std::fs::remove_file(b.join(exe(ENCODER_BIN))).unwrap();
        let err = plan_copy(&b).unwrap_err();
        assert!(err.to_string().contains(ENCODER_BIN), "{err}");
    }

    /// A Visual Studio build: binaries and DLLs in `bin/Release`.
    #[cfg(windows)]
    #[test]
    fn plans_a_multi_config_windows_build() {
        let tmp = tempfile::tempdir().unwrap();
        let b = tmp.path().join("build");
        let out = b.join("bin").join("Release");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("zonos3-server.exe"), vec![1u8; 10]).unwrap();
        std::fs::write(out.join("spk-encoder-cli.exe"), vec![2u8; 20]).unwrap();
        std::fs::write(out.join("ggml.dll"), vec![3u8; 30]).unwrap();
        std::fs::write(out.join("ggml-vulkan.dll"), vec![4u8; 40]).unwrap();
        std::fs::write(out.join("zonos3.dll"), b"not ggml").unwrap();
        let plan = plan_copy(&b).unwrap();
        let names: Vec<_> = plan.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "zonos3-server.exe",
                "spk-encoder-cli.exe",
                "ggml-vulkan.dll",
                "ggml.dll"
            ]
        );
        assert_eq!(plan.iter().map(|f| f.size).sum::<u64>(), 100);
    }

    /// A bundle as the build script writes it: files and `manifest.json`.
    pub(crate) fn fake_bundle(root: &Path, server: &[u8]) -> PathBuf {
        let b = root.join("bundle");
        std::fs::create_dir_all(&b).unwrap();
        let lib = if cfg!(windows) {
            "ggml.dll"
        } else if cfg!(target_os = "macos") {
            "libggml.0.dylib"
        } else {
            "libggml.so.0"
        };
        let files: Vec<(String, Vec<u8>)> = vec![
            (exe(SERVER_BIN), server.to_vec()),
            (exe(ENCODER_BIN), vec![2u8; 300]),
            (lib.to_string(), vec![3u8; 50]),
        ];
        let mut listed = Vec::new();
        for (name, data) in &files {
            std::fs::write(b.join(name), data).unwrap();
            listed.push(serde_json::json!({
                "name": name,
                "size": data.len(),
                "sha256": crate::models::sha256_file(&b.join(name)).unwrap(),
            }));
        }
        let manifest = serde_json::json!({
            "name": "zonos3-mini-runtime",
            "upstream": {"repo": "https://github.com/Zyphra/ZONOS3-Mini", "commit": "a50e141"},
            "target": "test",
            "backend": "cpu",
            "build_flags": ["-DGGML_NATIVE=OFF"],
            "files": listed,
        });
        std::fs::write(
            b.join(BUNDLE_MANIFEST),
            serde_json::to_vec_pretty(&manifest).unwrap(),
        )
        .unwrap();
        b
    }

    #[test]
    fn the_bundle_comes_first_then_the_dev_build() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = fake_bundle(tmp.path(), &[1u8; 100]);
        let build = fake_build(tmp.path());
        assert_eq!(
            find_source(Some(&bundle), Some(&build)).unwrap(),
            RuntimeSource::Bundle(bundle.clone())
        );
        // A bundle folder without a manifest (a `tauri dev` resource path
        // that was never filled) is not a bundle.
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(
            find_source(Some(&empty), Some(&build)).unwrap(),
            RuntimeSource::DevBuild(build.clone())
        );
        // The build script's output named as the dev build is a bundle.
        assert_eq!(
            find_source(None, Some(&bundle)).unwrap(),
            RuntimeSource::Bundle(bundle)
        );
        let err = find_source(Some(&empty), Some(&tmp.path().join("nope"))).unwrap_err();
        assert!(matches!(err, EngineError::RuntimeInstall { .. }), "{err}");
    }

    #[test]
    fn bundle_manifests_are_checked() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_bundle(tmp.path(), &[1u8; 100]);
        let (m, plan) = plan_bundle(&b).unwrap();
        assert_eq!(m.backend, "cpu");
        assert_eq!(plan.len(), 3);
        assert!(plan.iter().all(|f| f.sha256.is_some()));

        let path = b.join(BUNDLE_MANIFEST);
        let good: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let with = |f: &dyn Fn(&mut serde_json::Value)| {
            let mut v = good.clone();
            f(&mut v);
            std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
            plan_bundle(&b)
        };
        for name in ["../evil.dll", "sub/x.dll", "C:x.dll", "..", ".runtime.json"] {
            let err = with(&|v| v["files"][2]["name"] = name.into()).unwrap_err();
            assert!(err.to_string().contains("plain file name"), "{name}: {err}");
        }
        let err = with(&|v| v["files"][0]["sha256"] = "ABC".into()).unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");
        let err = with(&|v| {
            v["files"].as_array_mut().unwrap().remove(1);
        })
        .unwrap_err();
        assert!(err.to_string().contains(ENCODER_BIN), "{err}");
        let err = with(&|v| v["files"][2]["size"] = 51.into()).unwrap_err();
        assert!(err.to_string().contains("wrong size"), "{err}");
    }

    #[tokio::test]
    async fn installs_from_a_bundle_with_hashes_and_refreshes_on_update() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = fake_bundle(tmp.path(), &[1u8; 100]);
        let dir = tmp.path().join("runtimes/zonos3-mini");
        let rt = Runtime::with_bundle(&dir, Some(bundle.clone()));
        assert!(rt.bundle_differs());
        let c = CancellationToken::new();
        assert!(rt.refresh_from_bundle(&c).await.unwrap());
        assert!(rt.is_installed());
        assert!(!rt.bundle_differs());
        assert_eq!(rt.backend().as_deref(), Some("cpu"));
        assert_eq!(rt.installed_bytes(), Some(450));
        assert!(!rt.refresh_from_bundle(&c).await.unwrap());

        // An app update ships another server: copied again.
        let other = tempfile::tempdir().unwrap();
        let newer = fake_bundle(other.path(), &[9u8; 120]);
        let rt2 = Runtime::with_bundle(&dir, Some(newer));
        assert!(rt2.bundle_differs());
        assert!(rt2.refresh_from_bundle(&c).await.unwrap());
        assert_eq!(std::fs::read(rt2.server_path()).unwrap(), vec![9u8; 120]);

        // A copy from a dev build differs from any bundle.
        let build = fake_build(tmp.path());
        let rt3 = Runtime::with_bundle(&dir, Some(bundle.clone()));
        rt3.install_from_build(&build, &|_, _, _| {}, &c)
            .await
            .unwrap();
        assert!(rt3.bundle_differs());

        // A bundle file changed after its manifest was written (same size):
        // the hash refuses it and the installed runtime stays.
        rt3.install_from_bundle(&bundle, &|_, _, _| {}, &c)
            .await
            .unwrap();
        std::fs::write(bundle.join(exe(SERVER_BIN)), [7u8; 100]).unwrap();
        let err = rt3
            .install_from_bundle(&bundle, &|_, _, _| {}, &c)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");
        assert!(rt3.is_installed());
        assert_eq!(std::fs::read(rt3.server_path()).unwrap(), vec![1u8; 100]);

        // Without a bundle nothing is refreshed.
        let plain = Runtime::new(&dir);
        assert!(!plain.bundle_differs());
        assert!(!plain.refresh_from_bundle(&c).await.unwrap());
    }

    #[test]
    fn build_dir_must_be_given_and_exist() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(dev_build_dir(Some(tmp.path())).unwrap(), tmp.path());
        let err = dev_build_dir(Some(&tmp.path().join("nope"))).unwrap_err();
        assert!(matches!(err, EngineError::RuntimeInstall { .. }));
        if std::env::var_os(BUILD_DIR_VAR).is_none() {
            let err = dev_build_dir(None).unwrap_err().to_string();
            assert!(err.contains(BUILD_DIR_VAR), "{err}");
        }
    }

    #[tokio::test]
    async fn installs_checks_and_replaces() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_build(tmp.path());
        let rt = Runtime::new(tmp.path().join("runtimes/zonos3-mini"));
        assert!(!rt.is_installed());
        let events = Mutex::new(Vec::new());
        let cb = |d: u64, t: u64, f: &str| events.lock().unwrap().push((d, t, f.to_string()));
        rt.install_from_build(&b, &cb, &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());
        assert_eq!(rt.installed_bytes(), Some(1420));
        assert_eq!(std::fs::read(rt.server_path()).unwrap(), vec![1u8; 1000]);
        let ev = events.lock().unwrap().clone();
        assert_eq!(ev.first().unwrap().0, 0);
        assert_eq!(ev.last().unwrap().0, 1420);
        assert!(ev.iter().all(|e| e.1 == 1420));
        // Libraries are real files next to the binaries.
        let lib = std::fs::read_dir(rt.dir())
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().contains("ggml-base"))
            .unwrap();
        assert!(lib.file_type().unwrap().is_file());
        let env = rt.library_env();
        assert_eq!(
            std::env::split_paths(&env[0].1).next().unwrap(),
            rt.dir().to_path_buf()
        );

        // A truncated file makes it incomplete; a new install repairs it.
        std::fs::write(rt.encoder_path(), b"x").unwrap();
        assert!(!rt.is_installed());
        rt.install_from_build(&b, &|_, _, _| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());

        // Cancelled: the installed runtime stays, no staging left behind.
        let c = CancellationToken::new();
        c.cancel();
        let err = rt
            .install_from_build(&b, &|_, _, _| {}, &c)
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        assert!(rt.is_installed());
        let left: Vec<_> = std::fs::read_dir(tmp.path().join("runtimes"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("zonos3-mini")]);
    }
    const DICT: &str = "words.dict";

    /// A runtime published as releases, with ZONOS's binaries: one archive
    /// for `target`, of `size` bytes, built from `commit`.
    fn published(target: &str, size: u64, commit: &'static str) -> &'static RuntimeSpec {
        let asset = ReleaseAsset {
            target: Box::leak(target.to_string().into_boxed_str()),
            backend: "cpu",
            url: "https://example.org/releases/runtime-test.zip",
            file_name: "runtime-test.zip",
            size,
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            installed_bytes: 0,
        };
        Box::leak(Box::new(RuntimeSpec {
            model: "Test runtime",
            dir: "published",
            bins: &[SERVER_BIN, ENCODER_BIN],
            // Never set: the tests name a build through the override only.
            build_var: "CLONE_STUDIO_TEST_RUNTIME_BUILD_UNSET",
            build_hint: "its build script",
            extras: &[DICT],
            release: Some(Box::leak(Box::new(Release {
                version: "v1",
                commit,
                assets: Box::leak(Box::new([asset])),
            }))),
        }))
    }

    /// A release archive: the files of [`fake_bundle`] (built from commit
    /// `a50e141`), with the dictionary when `dict`, and their manifest.
    fn release_archive(root: &Path, dict: bool) -> Vec<u8> {
        use std::io::Write;
        let b = fake_bundle(root, &[5u8; 200]);
        if dict {
            std::fs::write(b.join(DICT), [8u8; 40]).unwrap();
            let path = b.join(BUNDLE_MANIFEST);
            let mut m: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            m["files"].as_array_mut().unwrap().push(serde_json::json!({
                "name": DICT,
                "size": 40,
                "sha256": crate::models::sha256_file(&b.join(DICT)).unwrap(),
            }));
            std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            for e in std::fs::read_dir(&b).unwrap().flatten() {
                w.start_file(e.file_name().to_string_lossy(), o).unwrap();
                w.write_all(&std::fs::read(e.path()).unwrap()).unwrap();
            }
            // Not a plain name: never written anywhere.
            w.start_file("../outside.txt", o).unwrap();
            w.write_all(b"no").unwrap();
            w.finish().unwrap();
        }
        std::fs::remove_dir_all(&b).unwrap();
        buf.into_inner()
    }

    #[test]
    fn a_published_runtime_comes_from_the_named_build_the_bundle_then_the_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = fake_bundle(tmp.path(), &[1u8; 100]);
        let build = fake_build(tmp.path());
        let here = crate::llm::runtime::current_target();
        let spec = published(&here, 10, "a50e141");
        assert_eq!(
            find_source_for(spec, Some(&bundle), Some(&build)).unwrap(),
            RuntimeSource::DevBuild(build.clone())
        );
        assert_eq!(
            find_source_for(spec, Some(&bundle), None).unwrap(),
            RuntimeSource::Bundle(bundle.clone())
        );
        let asset = spec.release.unwrap().current_asset().unwrap();
        assert_eq!(
            find_source_for(spec, None, None).unwrap(),
            RuntimeSource::Release(asset)
        );
        // A build that is named and missing is said, not replaced silently.
        let err = find_source_for(spec, None, Some(&tmp.path().join("nope"))).unwrap_err();
        assert!(matches!(err, EngineError::RuntimeInstall { .. }), "{err}");
        // A platform without an archive: the clear error, with the variable.
        let elsewhere = published("plan9-mips", 10, "a50e141");
        assert_eq!(elsewhere.release.unwrap().current_asset(), None);
        let err = find_source_for(elsewhere, None, None).unwrap_err();
        assert!(
            matches!(err, EngineError::RuntimeNotInBuild { .. }),
            "{err}"
        );
        assert!(err.to_string().contains(elsewhere.build_var), "{err}");
        // ZONOS, not published: the bundle first, as before.
        assert_eq!(
            find_source(Some(&bundle), Some(&build)).unwrap(),
            RuntimeSource::Bundle(bundle)
        );
    }

    #[test]
    fn a_release_replaces_only_another_build_it_has_an_archive_for() {
        let spec = published("windows-x86_64", 10, "new");
        let r = spec.release.unwrap();
        let asset = r.asset_for("windows-x86_64");
        assert!(asset.is_some() && r.asset_for("linux-x86_64").is_none());
        // An older release, or a copy from a build tree (no commit).
        assert!(r.replaces(asset, false, Some("old")));
        assert!(r.replaces(asset, false, None));
        assert!(!r.replaces(asset, false, Some("new")));
        // A named build or a bundle is the source chosen: left alone.
        assert!(!r.replaces(asset, true, Some("old")));
        // No archive for the platform: nothing to replace it with.
        assert!(!r.replaces(None, false, Some("old")));
    }

    #[tokio::test]
    async fn the_pinned_archive_is_installed_and_replaces_an_older_runtime() {
        let tmp = tempfile::tempdir().unwrap();
        let here = crate::llm::runtime::current_target();
        let zip = release_archive(tmp.path(), true);
        let spec = published(&here, zip.len() as u64, "a50e141");
        let asset = spec.release.unwrap().current_asset().unwrap();
        let root = tmp.path().join("root");
        let rt = Runtime::for_spec(spec, &root, None);
        let store = crate::models::ModelStore::new(root.join("models"));
        let c = CancellationToken::new();

        // An older runtime, copied from a build tree that had no dictionary.
        let build = fake_build(tmp.path());
        rt.install_from_build(&build, &|_, _, _| {}, &c)
            .await
            .unwrap();
        assert!(rt.is_installed() && !rt.dir().join(DICT).exists());
        assert!(rt.release_differs(None));
        // While that build is named, it is the source: nothing to replace.
        assert!(!rt.release_differs(Some(&build)));

        // The archive already downloaded (its size is the pinned one), so
        // nothing is fetched.
        let archive = root.join("runtimes/.downloads").join(asset.file_name);
        std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
        std::fs::write(&archive, &zip).unwrap();
        let source = find_source_for(spec, None, None).unwrap();
        rt.install(&source, &store, &|_, _, _| {}, &c)
            .await
            .unwrap();
        assert!(rt.is_installed() && !rt.release_differs(None));
        assert_eq!(std::fs::read(rt.server_path()).unwrap(), vec![5u8; 200]);
        assert_eq!(std::fs::read(rt.dir().join(DICT)).unwrap(), vec![8u8; 40]);
        assert_eq!(rt.backend().as_deref(), Some("cpu"));
        let m = read_manifest(rt.dir()).unwrap();
        assert_eq!(m.commit.as_deref(), Some("a50e141"));
        assert_eq!(m.source, asset.url);
        assert!(m.files.iter().all(|f| f.sha256.is_some()));
        // Nothing left beside it, nothing written outside.
        assert!(!archive.exists() && !tmp.path().join("outside.txt").exists());
        let mut left: Vec<_> = std::fs::read_dir(root.join("runtimes"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, [".downloads", "published"]);

        // An archive built from another commit than the pinned one, or
        // without the dictionary, is refused and the runtime stays.
        let other = published(&here, zip.len() as u64, "ffffff0");
        let rt2 = Runtime::for_spec(other, &root, None);
        assert!(rt2.release_differs(None));
        std::fs::write(&archive, &zip).unwrap();
        let err = rt2
            .install_release(
                other.release.unwrap().current_asset().unwrap(),
                &store,
                &|_, _, _| {},
                &c,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("ffffff0"), "{err}");
        let bare = release_archive(tmp.path(), false);
        let spec3 = published(&here, bare.len() as u64, "a50e141");
        std::fs::write(&archive, &bare).unwrap();
        let err = Runtime::for_spec(spec3, &root, None)
            .install_release(
                spec3.release.unwrap().current_asset().unwrap(),
                &store,
                &|_, _, _| {},
                &c,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains(DICT), "{err}");
        assert!(rt.is_installed() && !rt.release_differs(None));
    }

    /// A build tree that has the data file beside the server brings it.
    #[test]
    fn a_dev_build_brings_its_data_files_when_it_has_them() {
        let tmp = tempfile::tempdir().unwrap();
        let b = fake_build(tmp.path());
        let spec = published("any", 1, "x");
        let names = |b: &Path| -> Vec<String> {
            plan_copy_for(spec, b)
                .unwrap()
                .into_iter()
                .map(|f| f.name)
                .collect()
        };
        assert!(!names(&b).contains(&DICT.to_string()));
        std::fs::write(b.join(DICT), b"dict").unwrap();
        assert_eq!(names(&b).last().map(String::as_str), Some(DICT));
    }
}
