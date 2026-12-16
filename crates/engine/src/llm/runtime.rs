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

//! llama.cpp's `llama-server` and the shared libraries it loads, kept in
//! `<root>/runtimes/llama/`, installed from the pinned official GitHub
//! release archive of llama.cpp ([`LLAMA_ASSETS`]).
//!
//! The archive is downloaded with the model machinery (resumable, byte
//! progress, cancel), its SHA-256 is checked before anything is read from
//! it, and only what the server needs is extracted: `llama-server`,
//! `LICENSE` and the shared libraries, directly under the archive's single
//! top folder. Extraction refuses anything that could write outside the
//! staging folder (absolute paths, `..`, nested folders, hard links, devices)
//! and turns the release's library symlinks (`libggml.1.dylib ->
//! libggml.1.0.0.dylib`) into plain copies, so nothing in the runtime folder
//! points anywhere else.
//!
//! The binary loads its libraries through `@rpath` = `@loader_path` (macOS),
//! so they only need to sit next to it; [`LlamaRuntime::library_env`] also
//! puts the folder first on the loader path, as for ZONOS3-Mini. On Windows
//! the loader looks in the executable's folder first, and ggml finds its
//! backend DLLs (`ggml-vulkan.dll`, `ggml-cpu-*.dll`) there too; the Windows
//! release is a `.zip` with no top folder and no links ([`extract_zip`]).
//!
//! Development shortcut: `CLONE_STUDIO_LLAMA_DIR` names a folder holding the
//! pinned archive (checked against its hash, then extracted) or an extracted
//! release (the allowed files are copied), so a developer who already has it
//! downloads nothing.

use crate::error::{EngineError, Result};
use crate::models::{DownloadProgress, ModelStore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Environment variable naming a folder with the release archive or an
/// extracted release.
pub const LLAMA_DIR_VAR: &str = "CLONE_STUDIO_LLAMA_DIR";
const MANIFEST: &str = ".runtime.json";
/// Longest symlink chain followed inside an archive.
const MAX_LINK_DEPTH: usize = 8;

/// One prebuilt release archive, pinned by size and SHA-256 (the GitHub
/// release digest).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LlamaAsset {
    /// `<os>-<arch>` as [`current_target`] spells it.
    pub target: &'static str,
    /// llama.cpp release tag.
    pub build: &'static str,
    pub url: &'static str,
    pub file_name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// The release used, per platform: add a row per platform once its archive
/// has been checked. The macOS and Linux assets are `.tar.gz` with one top
/// folder, the Windows ones `.zip` with the files at the root; both go
/// through the same rules ([`extract_tar`], [`extract_zip`]).
///
/// Windows x64: the **Vulkan** build. Checked on 2026-11-26 (GitHub API
/// digest, and the file downloaded and hashed again; `llama-server
/// --list-devices` ran from its folder and listed an AMD Radeon RX 5700 XT).
/// Why Vulkan: it runs on AMD, Intel and NVIDIA GPUs alike (the CUDA builds,
/// 226 to 358 MB plus a 391 MB `cudart` archive, are NVIDIA only; ROCm is
/// AMD only), and the release loads its backends as DLLs (`ggml-vulkan.dll`,
/// `ggml-cpu-*.dll`): on a machine without a Vulkan driver (`vulkan-1.dll`
/// missing) the Vulkan backend fails to load and the server runs on the
/// CPU backend the same archive carries, so `-ngl 999` costs nothing there.
/// The CPU build (25,002,721 B, sha256 e61b81d5…) would only save 14 MB.
pub const LLAMA_ASSETS: &[LlamaAsset] = &[
    LlamaAsset {
        target: "macos-aarch64",
        build: "b12588",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b12588/llama-b12588-bin-macos-arm64.tar.gz",
        file_name: "llama-b12588-bin-macos-arm64.tar.gz",
        size: 16_569_192,
        sha256: "bce95d28432c35e600215591c02cc9fdd741e1f6aca2162753d51af92fe52850",
    },
    LlamaAsset {
        target: "windows-x86_64",
        build: "b12588",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b12588/llama-b12588-bin-win-vulkan-x64.zip",
        file_name: "llama-b12588-bin-win-vulkan-x64.zip",
        size: 38_844_463,
        sha256: "77d3b4107c2a5c9747f167a3743092a36e96292e8e1bcca2d46139ddd70ee484",
    },
];

/// This machine, e.g. "macos-aarch64", "linux-x86_64", "windows-x86_64".
pub fn current_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The pinned archive for this machine, if there is one.
pub fn current_asset() -> Option<&'static LlamaAsset> {
    let t = current_target();
    LLAMA_ASSETS.iter().find(|a| a.target == t)
}

pub fn server_bin() -> String {
    format!("llama-server{}", std::env::consts::EXE_SUFFIX)
}

/// The development folder: `override_dir`, else `CLONE_STUDIO_LLAMA_DIR`
/// when set and not empty.
pub fn dev_llama_dir(override_dir: Option<&Path>) -> Option<PathBuf> {
    override_dir.map(Path::to_path_buf).or_else(|| {
        std::env::var_os(LLAMA_DIR_VAR)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    })
}

/// What the runtime folder keeps: `llama-server`, the licences and shared
/// libraries. Bare names only. The Windows release splits each tool into a
/// small `.exe` and its `<tool>-impl.dll`: only the server's is kept. Its
/// only licence file is `LICENSE-LLVM-OpenMP`, for the `libomp.dll` it
/// ships.
pub fn allowed_name(name: &str) -> bool {
    let other_tool = name.ends_with("-impl.dll") && name != "llama-server-impl.dll";
    bare_name(name)
        && !other_tool
        && (name == server_bin()
            || name == "llama-server"
            || name == "LICENSE"
            || name.starts_with("LICENSE-")
            || name.ends_with(".dylib")
            || name.ends_with(".dll")
            || name.ends_with(".so")
            || name.contains(".so."))
}

/// A plain file name: no separator, not `.` or `..`, not empty.
fn bare_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    build: String,
    /// Where it came from (diagnostics only).
    source: String,
    files: Vec<ManifestFile>,
}

#[derive(Debug, Clone)]
pub struct LlamaRuntime {
    dir: PathBuf,
}

impl LlamaRuntime {
    /// `dir` is `<root>/runtimes/llama`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn server_path(&self) -> PathBuf {
        self.dir.join(server_bin())
    }

    /// Cheap and offline: the manifest lists the server and every listed
    /// file has its size. Blocking.
    pub fn is_installed(&self) -> bool {
        let Some(m) = read_manifest(&self.dir) else {
            return false;
        };
        m.files.iter().any(|f| f.name == server_bin())
            && m.files.iter().all(|f| {
                std::fs::metadata(self.dir.join(&f.name))
                    .is_ok_and(|md| md.is_file() && md.len() == f.size)
            })
    }

    /// The release tag of the installed runtime.
    pub fn build(&self) -> Option<String> {
        read_manifest(&self.dir).map(|m| m.build)
    }

    pub fn installed_bytes(&self) -> Option<u64> {
        read_manifest(&self.dir).map(|m| m.files.iter().map(|f| f.size).sum())
    }

    /// Environment that makes the server load the libraries of this folder.
    pub fn library_env(&self) -> Vec<(OsString, OsString)> {
        crate::zonos::Runtime::new(self.dir.clone()).library_env()
    }

    /// Installs the runtime: from `dev_dir` when given (see the module doc),
    /// else by downloading this platform's pinned archive with `store`.
    /// `progress(done, total, file)` counts the download (or the copy).
    /// A failed or cancelled install leaves the previous runtime untouched.
    /// `LlmRuntimeUnsupported` without an archive for this platform.
    pub async fn install(
        &self,
        store: &ModelStore,
        dev_dir: Option<&Path>,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        if let Some(dev) = dev_dir {
            return self.install_from_dev_dir(dev, progress, cancel).await;
        }
        let asset = current_asset().ok_or(EngineError::LlmRuntimeUnsupported)?;
        let parent = self.parent()?;
        let archive = parent.join(".downloads").join(asset.file_name);
        let cb = |p: DownloadProgress| progress(p.downloaded_bytes, p.total_bytes, asset.file_name);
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
        self.install_archive(&archive, asset.build, asset.url, cancel)
            .await?;
        // The archive is only needed once.
        let _ = tokio::fs::remove_file(&archive).await;
        Ok(())
    }

    async fn install_from_dev_dir(
        &self,
        dev: &Path,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        if !dev.is_dir() {
            return Err(runtime_err(format!(
                "{LLAMA_DIR_VAR} is not a directory: {}",
                dev.display()
            )));
        }
        if let Some(asset) = current_asset() {
            let archive = dev.join(asset.file_name);
            if archive.is_file() {
                progress(0, asset.size, asset.file_name);
                let a = archive.clone();
                let actual = tokio::task::spawn_blocking(move || crate::models::sha256_file(&a))
                    .await
                    .map_err(|e| EngineError::Internal(e.to_string()))?
                    .map_err(|e| EngineError::io(&archive, e))?;
                if !actual.eq_ignore_ascii_case(asset.sha256) {
                    return Err(runtime_err(format!(
                        "{} does not match the pinned release (checksum mismatch)",
                        archive.display()
                    )));
                }
                self.install_archive(
                    &archive,
                    asset.build,
                    &archive.display().to_string(),
                    cancel,
                )
                .await?;
                progress(asset.size, asset.size, asset.file_name);
                return Ok(());
            }
        }
        let src = find_extracted(dev).ok_or_else(|| {
            runtime_err(format!(
                "{} holds neither the pinned llama.cpp archive nor an extracted release with {}",
                dev.display(),
                server_bin()
            ))
        })?;
        let build = src
            .file_name()
            .map(|n| n.to_string_lossy().trim_start_matches("llama-").to_string())
            .unwrap_or_default();
        let (staging, source) = (self.staging()?, src.display().to_string());
        let s2 = staging.clone();
        let result = async {
            reset_dir(&staging).await?;
            let files = tokio::task::spawn_blocking(move || copy_extracted(&src, &s2))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
            let total: u64 = files.iter().map(|f| f.size).sum();
            progress(total, total, "");
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            self.commit(&staging, build, source, files).await
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(&staging).await;
        }
        result
    }

    async fn install_archive(
        &self,
        archive: &Path,
        build: &str,
        source: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let staging = self.staging()?;
        let result = async {
            reset_dir(&staging).await?;
            let (a, s) = (archive.to_path_buf(), staging.clone());
            let files = tokio::task::spawn_blocking(move || extract_archive_file(&a, &s))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))??;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            self.commit(&staging, build.to_string(), source.to_string(), files)
                .await
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_dir_all(&staging).await;
        }
        result
    }

    /// Writes the manifest into `staging` and swaps it into place.
    async fn commit(
        &self,
        staging: &Path,
        build: String,
        source: String,
        files: Vec<ManifestFile>,
    ) -> Result<()> {
        if !files.iter().any(|f| f.name == server_bin()) {
            return Err(runtime_err(format!("the release has no {}", server_bin())));
        }
        let data = serde_json::to_vec_pretty(&Manifest {
            build,
            source,
            files,
        })
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
        match tokio::fs::remove_dir_all(&self.dir).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(EngineError::io(&self.dir, e)),
        }
        tokio::fs::rename(staging, &self.dir)
            .await
            .map_err(|e| EngineError::io(&self.dir, e))
    }

    fn parent(&self) -> Result<PathBuf> {
        self.dir
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))
    }

    fn staging(&self) -> Result<PathBuf> {
        let name = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(self.parent()?.join(format!(".{name}.staging")))
    }
}

fn runtime_err(reason: String) -> EngineError {
    EngineError::RuntimeInstall {
        model: "llama.cpp",
        reason,
    }
}

async fn reset_dir(dir: &Path) -> Result<()> {
    let _ = tokio::fs::remove_dir_all(dir).await;
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|e| EngineError::io(dir, e))
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()
}

/// `dir` itself or a folder at most two levels below it that holds
/// `llama-server` (the trial keeps it in `x/llama-b12588/`). Blocking.
fn find_extracted(dir: &Path) -> Option<PathBuf> {
    let has = |d: &Path| d.join(server_bin()).is_file();
    if has(dir) {
        return Some(dir.to_path_buf());
    }
    let subdirs = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    };
    for d1 in subdirs(dir) {
        if has(&d1) {
            return Some(d1);
        }
        for d2 in subdirs(&d1) {
            if has(&d2) {
                return Some(d2);
            }
        }
    }
    None
}

/// Copies the allowed files of an extracted release into `staging`,
/// following symlinks (the copy holds the target's bytes). Blocking.
fn copy_extracted(src: &Path, staging: &Path) -> Result<Vec<ManifestFile>> {
    let mut files = Vec::new();
    let rd = std::fs::read_dir(src).map_err(|e| EngineError::io(src, e))?;
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !allowed_name(&name) {
            continue;
        }
        let from = e.path();
        // `metadata` follows symlinks; a dangling one is skipped.
        let Ok(md) = std::fs::metadata(&from) else {
            continue;
        };
        if !md.is_file() {
            continue;
        }
        let to = staging.join(&name);
        std::fs::copy(&from, &to).map_err(|e| EngineError::io(&from, e))?;
        set_mode(&to, &name)?;
        files.push(ManifestFile {
            name,
            size: md.len(),
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

#[cfg(unix)]
fn set_mode(path: &Path, name: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if name == server_bin() { 0o755 } else { 0o644 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| EngineError::io(path, e))
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: &str) -> Result<()> {
    Ok(())
}

/// [`extract_zip`] on a `.zip` file, [`extract_tar`] on anything else (a
/// `.tar.gz`). Blocking.
pub fn extract_archive_file(archive: &Path, staging: &Path) -> Result<Vec<ManifestFile>> {
    let f = std::fs::File::open(archive).map_err(|e| EngineError::io(archive, e))?;
    let is_zip = archive
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if is_zip {
        extract_zip(std::io::BufReader::new(f), staging)
    } else {
        extract_tar(
            flate2::read::GzDecoder::new(std::io::BufReader::new(f)),
            staging,
        )
    }
}

/// [`extract_tar`] on a `.tar.gz` file. Blocking.
pub fn extract_tar_gz_file(archive: &Path, staging: &Path) -> Result<Vec<ManifestFile>> {
    let f = std::fs::File::open(archive).map_err(|e| EngineError::io(archive, e))?;
    extract_tar(
        flate2::read::GzDecoder::new(std::io::BufReader::new(f)),
        staging,
    )
}

/// Extracts the allowed files of a llama.cpp release zip into `staging` (an
/// existing, empty folder) and returns them. Blocking.
///
/// The same rules as [`extract_tar`], for the Windows layout: every file
/// sits in one folder, the archive's root (the Windows releases) or a
/// single top folder. Refused (the whole extraction fails): absolute paths
/// or drive letters, `..` or `.` components, backslashes, nested folders,
/// symlinks (a Unix mode in the entry; the release has none), encrypted
/// entries, duplicates. Entries with other names are skipped unread.
pub fn extract_zip(
    reader: impl std::io::Read + std::io::Seek,
    staging: &Path,
) -> Result<Vec<ManifestFile>> {
    let bad = |what: String| runtime_err(format!("unsafe archive: {what}"));
    let mut zip = zip::ZipArchive::new(reader)
        .map_err(|e| runtime_err(format!("unreadable archive: {e}")))?;
    // `None`: the files are at the root; `Some(d)`: all under `d/`.
    let mut top: Option<Option<String>> = None;
    let mut files: HashMap<String, u64> = HashMap::new();
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| runtime_err(format!("unreadable archive: {e}")))?;
        let raw = String::from_utf8_lossy(entry.name_raw()).into_owned();
        if raw.starts_with('/') || raw.contains(':') {
            return Err(bad(format!("absolute path {raw:?}")));
        }
        // Zip names use '/' only; a backslash would be a separator on
        // Windows that the checks below do not see.
        if raw.contains('\\') {
            return Err(bad(format!("path {raw:?}")));
        }
        let is_dir = raw.ends_with('/');
        let parts: Vec<&str> = raw.split('/').filter(|p| !p.is_empty()).collect();
        if parts.iter().any(|p| !bare_name(p)) {
            return Err(bad(format!("path {raw:?}")));
        }
        let (dir, name) = match parts.as_slice() {
            [d] if is_dir => (Some(d.to_string()), None),
            [n] => (None, Some(n.to_string())),
            [d, n] if !is_dir => (Some(d.to_string()), Some(n.to_string())),
            _ => return Err(bad(format!("unexpected path {raw:?}"))),
        };
        if entry.is_symlink() {
            return Err(bad(format!("link {raw:?}")));
        }
        if entry.encrypted() {
            return Err(bad(format!("encrypted entry {raw:?}")));
        }
        let Some(name) = name else {
            // A folder entry: only the top folder itself.
            match &top {
                None => top = Some(dir),
                Some(t) if *t == dir => {}
                Some(_) => return Err(bad(format!("more than one top folder ({raw:?})"))),
            }
            continue;
        };
        match &top {
            None => top = Some(dir),
            Some(t) if *t == dir => {}
            Some(_) => return Err(bad(format!("more than one folder ({raw:?})"))),
        }
        if files.contains_key(&name) {
            return Err(bad(format!("duplicate {raw:?}")));
        }
        if !allowed_name(&name) {
            files.insert(name, 0);
            continue;
        }
        let dest = staging.join(&name);
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dest)
            .map_err(|e| EngineError::io(&dest, e))?;
        let n = std::io::copy(&mut entry, &mut out).map_err(|e| EngineError::io(&dest, e))?;
        set_mode(&dest, &name)?;
        files.insert(name, n);
    }
    let mut files: Vec<ManifestFile> = files
        .into_iter()
        .filter(|(n, _)| allowed_name(n))
        .map(|(name, size)| ManifestFile { name, size })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// Extracts the allowed files of a llama.cpp release tar into `staging`
/// (an existing, empty folder) and returns them. Blocking.
///
/// Every entry must be the top folder itself or a direct child of it, all
/// under the same top folder. Refused (the whole extraction fails): absolute
/// paths, `..` or `.` components, nested folders, hard links, devices and
/// FIFOs, symlinks whose target is not a bare sibling name, duplicates.
/// Entries with other names are skipped. Symlinks with an allowed name are
/// written as copies of the regular file their chain ends at.
pub fn extract_tar(reader: impl std::io::Read, staging: &Path) -> Result<Vec<ManifestFile>> {
    use tar::EntryType;
    let bad = |what: String| runtime_err(format!("unsafe archive: {what}"));
    let mut archive = tar::Archive::new(reader);
    let mut top: Option<String> = None;
    let mut regular: HashMap<String, u64> = HashMap::new();
    let mut links: HashMap<String, String> = HashMap::new();
    let entries = archive
        .entries()
        .map_err(|e| runtime_err(format!("unreadable archive: {e}")))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| runtime_err(format!("unreadable archive: {e}")))?;
        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        if raw.starts_with('/') || raw.starts_with('\\') || raw.contains(':') {
            return Err(bad(format!("absolute path {raw:?}")));
        }
        let parts: Vec<&str> = raw.split('/').filter(|p| !p.is_empty()).collect();
        if parts.iter().any(|p| !bare_name(p)) {
            return Err(bad(format!("path {raw:?}")));
        }
        let kind = entry.header().entry_type();
        let (dir, name) = match parts.as_slice() {
            [d] if kind == EntryType::Directory => (d.to_string(), None),
            [d, n] => (d.to_string(), Some(n.to_string())),
            _ => return Err(bad(format!("unexpected path {raw:?}"))),
        };
        match &top {
            None => top = Some(dir),
            Some(t) if *t == dir => {}
            Some(_) => return Err(bad(format!("more than one top folder ({raw:?})"))),
        }
        let Some(name) = name else { continue };
        match kind {
            EntryType::Directory => return Err(bad(format!("nested folder {raw:?}"))),
            EntryType::Link => return Err(bad(format!("hard link {raw:?}"))),
            EntryType::Symlink => {
                let target = entry
                    .link_name_bytes()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                if !bare_name(&target) {
                    return Err(bad(format!("link {raw:?} -> {target:?}")));
                }
                if allowed_name(&name) && links.insert(name.clone(), target).is_some() {
                    return Err(bad(format!("duplicate {raw:?}")));
                }
            }
            EntryType::Regular | EntryType::Continuous => {
                // Every regular file is noted (a kept symlink may point at
                // it); only allowed names are written.
                if regular.contains_key(&name) || links.contains_key(&name) {
                    return Err(bad(format!("duplicate {raw:?}")));
                }
                if allowed_name(&name) {
                    let dest = staging.join(&name);
                    let mut out = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&dest)
                        .map_err(|e| EngineError::io(&dest, e))?;
                    let n = std::io::copy(&mut entry, &mut out)
                        .map_err(|e| EngineError::io(&dest, e))?;
                    set_mode(&dest, &name)?;
                    regular.insert(name, n);
                } else {
                    regular.insert(name, 0);
                }
            }
            EntryType::XGlobalHeader
            | EntryType::XHeader
            | EntryType::GNULongName
            | EntryType::GNULongLink => {}
            other => return Err(bad(format!("{other:?} entry {raw:?}"))),
        }
    }
    // Symlinks become copies of the file their chain ends at.
    for (name, first) in &links {
        let mut target = first.clone();
        let mut depth = 0;
        while let Some(next) = links.get(&target) {
            depth += 1;
            if depth > MAX_LINK_DEPTH {
                return Err(bad(format!("link loop at {name:?}")));
            }
            target = next.clone();
        }
        if !allowed_name(&target) || !regular.contains_key(&target) {
            return Err(bad(format!("link {name:?} points outside the release")));
        }
        let (from, to) = (staging.join(&target), staging.join(name));
        std::fs::copy(&from, &to).map_err(|e| EngineError::io(&from, e))?;
        set_mode(&to, name)?;
        regular.insert(name.clone(), regular[&target]);
    }
    let mut files: Vec<ManifestFile> = regular
        .into_iter()
        .filter(|(n, _)| allowed_name(n))
        .map(|(name, size)| ManifestFile { name, size })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tar::{EntryType, Header};

    /// A tar entry with a raw name (no validation), as an attacker would
    /// write it.
    fn header(name: &str, kind: EntryType, size: u64, link: Option<&str>) -> Header {
        let mut h = Header::new_gnu();
        {
            let gnu = h.as_gnu_mut().unwrap();
            gnu.name[..name.len()].copy_from_slice(name.as_bytes());
            if let Some(l) = link {
                gnu.linkname[..l.len()].copy_from_slice(l.as_bytes());
            }
        }
        h.set_entry_type(kind);
        h.set_size(size);
        h.set_mode(0o755);
        h.set_cksum();
        h
    }

    pub(crate) enum E<'a> {
        Dir(&'a str),
        File(&'a str, &'a [u8]),
        Link(&'a str, &'a str),
        Hard(&'a str, &'a str),
    }

    pub(crate) fn tar_bytes(entries: &[E]) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        for e in entries {
            match e {
                E::Dir(n) => b
                    .append(&header(n, EntryType::Directory, 0, None), &[][..])
                    .unwrap(),
                E::File(n, d) => b
                    .append(&header(n, EntryType::Regular, d.len() as u64, None), *d)
                    .unwrap(),
                E::Link(n, t) => b
                    .append(&header(n, EntryType::Symlink, 0, Some(t)), &[][..])
                    .unwrap(),
                E::Hard(n, t) => b
                    .append(&header(n, EntryType::Link, 0, Some(t)), &[][..])
                    .unwrap(),
            }
        }
        b.into_inner().unwrap()
    }

    pub(crate) fn release_entries() -> Vec<E<'static>> {
        vec![
            E::Dir("llama-b1/"),
            E::File("llama-b1/llama-server", b"#!server"),
            E::File("llama-b1/llama-cli", b"not kept"),
            E::File("llama-b1/LICENSE", b"MIT"),
            E::File("llama-b1/libggml.1.0.0.dylib", b"ggml-real"),
            E::Link("llama-b1/libggml.1.dylib", "libggml.1.0.0.dylib"),
            E::Link("llama-b1/libggml.dylib", "libggml.1.dylib"),
        ]
    }

    #[test]
    fn extracts_only_what_the_server_needs() {
        let tmp = tempfile::tempdir().unwrap();
        let files = extract_tar(&tar_bytes(&release_entries())[..], tmp.path()).unwrap();
        let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "LICENSE",
                "libggml.1.0.0.dylib",
                "libggml.1.dylib",
                "libggml.dylib",
                "llama-server"
            ]
        );
        assert!(!tmp.path().join("llama-cli").exists());
        // Links are plain files with the target's bytes.
        let link = tmp.path().join("libggml.dylib");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_file()
        );
        assert_eq!(std::fs::read(link).unwrap(), b"ggml-real");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(tmp.path().join("llama-server"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[test]
    fn refuses_malicious_archives() {
        let cases: Vec<(&str, Vec<E>)> = vec![
            (
                "traversal",
                vec![E::File("llama-b1/../../evil.dylib", b"x")],
            ),
            ("dotdot top", vec![E::File("../llama-server", b"x")]),
            ("absolute", vec![E::File("/tmp/llama-server", b"x")]),
            (
                "nested",
                vec![
                    E::Dir("llama-b1/"),
                    E::File("llama-b1/sub/libx.dylib", b"x"),
                ],
            ),
            (
                "two tops",
                vec![
                    E::File("a/llama-server", b"x"),
                    E::File("b/libx.dylib", b"x"),
                ],
            ),
            (
                "symlink escape",
                vec![E::Link("llama-b1/libx.dylib", "/etc/passwd")],
            ),
            (
                "symlink up",
                vec![E::Link("llama-b1/libx.dylib", "../outside.dylib")],
            ),
            (
                "hard link",
                vec![
                    E::File("llama-b1/llama-server", b"x"),
                    E::Hard("llama-b1/libx.dylib", "llama-b1/llama-server"),
                ],
            ),
            (
                "dangling allowed link",
                vec![E::Link("llama-b1/libx.dylib", "missing.dylib")],
            ),
            (
                "link to a skipped file",
                vec![
                    E::File("llama-b1/llama-cli", b"x"),
                    E::Link("llama-b1/libx.dylib", "llama-cli"),
                ],
            ),
            (
                "loop",
                vec![
                    E::Link("llama-b1/a.dylib", "b.dylib"),
                    E::Link("llama-b1/b.dylib", "a.dylib"),
                ],
            ),
            (
                "duplicate",
                vec![
                    E::File("llama-b1/llama-server", b"x"),
                    E::File("llama-b1/llama-server", b"y"),
                ],
            ),
        ];
        for (what, entries) in cases {
            let tmp = tempfile::tempdir().unwrap();
            let staging = tmp.path().join("staging");
            std::fs::create_dir_all(&staging).unwrap();
            let err = extract_tar(&tar_bytes(&entries)[..], &staging);
            assert!(
                matches!(err, Err(EngineError::RuntimeInstall { .. })),
                "{what}: {err:?}"
            );
            // Nothing landed outside the staging folder.
            let outside: Vec<_> = std::fs::read_dir(tmp.path())
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .collect();
            assert_eq!(outside, vec![std::ffi::OsString::from("staging")], "{what}");
        }
        assert!(allowed_name("libggml-metal.1.dylib"));
        assert!(allowed_name("libllama.so.1"));
        assert!(!allowed_name("../libx.dylib"));
        assert!(!allowed_name("llama-cli"));
    }

    fn gz(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(bytes).unwrap();
        e.finish().unwrap()
    }

    #[tokio::test]
    async fn installs_from_an_extracted_dev_folder() {
        let tmp = tempfile::tempdir().unwrap();
        // The trial's layout: <dev>/x/llama-bN/llama-server.
        let src = tmp.path().join("dev/x/llama-b9");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join(server_bin()), b"server").unwrap();
        std::fs::write(src.join("llama-cli"), b"no").unwrap();
        std::fs::write(src.join("libllama.1.0.0.dylib"), b"lib").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("libllama.1.0.0.dylib", src.join("libllama.1.dylib")).unwrap();
        // File symlinks need developer mode on Windows; a release there has
        // none anyway.
        #[cfg(not(unix))]
        std::fs::write(src.join("libllama.1.dylib"), b"lib").unwrap();
        let rt = LlamaRuntime::new(tmp.path().join("root/runtimes/llama"));
        assert!(!rt.is_installed());
        let store = ModelStore::new(tmp.path().join("root/models"));
        rt.install(
            &store,
            Some(&tmp.path().join("dev")),
            &|_, _, _| {},
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(rt.is_installed());
        assert_eq!(rt.build().as_deref(), Some("b9"));
        assert_eq!(std::fs::read(rt.server_path()).unwrap(), b"server");
        assert!(!rt.dir().join("llama-cli").exists());
        let lib = rt.dir().join("libllama.1.dylib");
        assert!(std::fs::symlink_metadata(&lib).unwrap().is_file());
        assert_eq!(rt.installed_bytes(), Some(6 + 3 + 3));
        let env = rt.library_env();
        assert_eq!(
            std::env::split_paths(&env[0].1).next().unwrap(),
            rt.dir().to_path_buf()
        );
        // A truncated file makes it incomplete.
        std::fs::write(rt.server_path(), b"x").unwrap();
        assert!(!rt.is_installed());

        // An empty dev folder is a clear error, and the runtime is kept.
        std::fs::create_dir_all(tmp.path().join("empty")).unwrap();
        let err = rt
            .install(
                &store,
                Some(&tmp.path().join("empty")),
                &|_, _, _| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("llama-server"), "{err}");
        assert!(rt.server_path().exists());
    }

    #[test]
    fn extracts_a_gzipped_release_file() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("r.tar.gz");
        std::fs::write(&archive, gz(&tar_bytes(&release_entries()))).unwrap();
        let staging = tmp.path().join("s");
        std::fs::create_dir_all(&staging).unwrap();
        let files = extract_tar_gz_file(&archive, &staging).unwrap();
        assert_eq!(files.len(), 5);
        assert_eq!(
            std::fs::read(staging.join("llama-server")).unwrap(),
            b"#!server"
        );
    }

    #[tokio::test]
    async fn archive_in_dev_folder_is_hash_checked() {
        // Only meaningful where an asset is pinned (macOS arm64): a file
        // with the pinned name but other bytes is refused before extraction.
        let Some(asset) = current_asset() else {
            return;
        };
        let tmp = tempfile::tempdir().unwrap();
        let dev = tmp.path().join("dev");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(
            dev.join(asset.file_name),
            gz(&tar_bytes(&release_entries())),
        )
        .unwrap();
        let rt = LlamaRuntime::new(tmp.path().join("runtimes/llama"));
        let err = rt
            .install(
                &ModelStore::new(tmp.path().join("models")),
                Some(&dev),
                &|_, _, _| {},
                &CancellationToken::new(),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("checksum"), "{err}");
        assert!(!rt.is_installed());
        assert!(!tmp.path().join("runtimes/.llama.staging").exists());
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn installs_from_a_downloaded_archive() {
        // install_archive is what `install` runs after the hashed download.
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("r.tar.gz");
        std::fs::write(&archive, gz(&tar_bytes(&release_entries()))).unwrap();
        let rt = LlamaRuntime::new(tmp.path().join("runtimes/llama"));
        rt.install_archive(&archive, "b1", "test", &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());
        assert_eq!(rt.build().as_deref(), Some("b1"));
        // A release without the server is refused and changes nothing.
        let bad = tmp.path().join("bad.tar.gz");
        std::fs::write(
            &bad,
            gz(&tar_bytes(&[E::File("llama-b2/libx.dylib", b"x")])),
        )
        .unwrap();
        assert!(
            rt.install_archive(&bad, "b2", "test", &CancellationToken::new())
                .await
                .is_err()
        );
        assert_eq!(rt.build().as_deref(), Some("b1"));
    }

    #[test]
    fn asset_table_is_consistent() {
        for a in LLAMA_ASSETS {
            assert_eq!(a.sha256.len(), 64);
            assert!(
                a.url
                    .starts_with("https://github.com/ggml-org/llama.cpp/releases/download/")
            );
            assert!(a.url.ends_with(a.file_name));
            assert!(a.url.contains(a.build));
            let zip = a.target.starts_with("windows-");
            assert!(
                a.file_name.ends_with(if zip { ".zip" } else { ".tar.gz" }),
                "{}",
                a.file_name
            );
        }
        assert!(LLAMA_ASSETS.iter().any(|a| a.target == "windows-x86_64"));
    }

    pub(crate) enum Z<'a> {
        Dir(&'a str),
        File(&'a str, &'a [u8]),
        /// A file entry with a Unix symlink mode.
        Link(&'a str, &'a str),
    }

    pub(crate) fn zip_bytes(entries: &[Z]) -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for e in entries {
                match e {
                    Z::Dir(n) => z.add_directory(*n, o).unwrap(),
                    Z::File(n, d) => {
                        z.start_file(*n, o).unwrap();
                        z.write_all(d).unwrap();
                    }
                    Z::Link(n, t) => z.add_symlink(*n, *t, o).unwrap(),
                }
            }
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    /// The Windows release's layout: flat, `.exe` plus `-impl.dll` per tool.
    pub(crate) fn windows_release() -> Vec<Z<'static>> {
        vec![
            Z::File("llama-server.exe", b"server"),
            Z::File("llama-server-impl.dll", b"impl"),
            Z::File("llama-cli.exe", b"no"),
            Z::File("llama-cli-impl.dll", b"no"),
            Z::File("ggml-vulkan.dll", b"vk"),
            Z::File("ggml-cpu-haswell.dll", b"cpu"),
            Z::File("LICENSE-LLVM-OpenMP", b"omp"),
            Z::File("rpc-server.exe", b"no"),
        ]
    }

    #[test]
    // `llama-server.exe` is the server only where `server_bin` says so.
    #[cfg_attr(not(windows), ignore = "the .exe is kept on Windows only")]
    fn extracts_a_flat_windows_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let bytes = zip_bytes(&windows_release());
        let files = extract_zip(std::io::Cursor::new(bytes), tmp.path()).unwrap();
        let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "LICENSE-LLVM-OpenMP",
                "ggml-cpu-haswell.dll",
                "ggml-vulkan.dll",
                "llama-server-impl.dll",
                "llama-server.exe"
            ]
        );
        assert_eq!(
            std::fs::read(tmp.path().join("llama-server-impl.dll")).unwrap(),
            b"impl"
        );
        assert!(!tmp.path().join("llama-cli-impl.dll").exists());
        // Also under one top folder, as the other platforms' archives.
        let tmp = tempfile::tempdir().unwrap();
        let bytes = zip_bytes(&[
            Z::Dir("llama-b1/"),
            Z::File("llama-b1/llama-server.exe", b"s"),
            Z::File("llama-b1/ggml.dll", b"g"),
        ]);
        let files = extract_zip(std::io::Cursor::new(bytes), tmp.path()).unwrap();
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn refuses_malicious_zips() {
        let cases: Vec<(&str, Vec<Z>)> = vec![
            ("traversal", vec![Z::File("../evil.dll", b"x")]),
            ("deep traversal", vec![Z::File("a/../../evil.dll", b"x")]),
            ("absolute", vec![Z::File("/tmp/llama-server.exe", b"x")]),
            ("drive", vec![Z::File("C:/Windows/evil.dll", b"x")]),
            ("backslash", vec![Z::File("..\\evil.dll", b"x")]),
            ("nested", vec![Z::File("a/b/ggml.dll", b"x")]),
            (
                "two folders",
                vec![Z::File("a/ggml.dll", b"x"), Z::File("b/llama.dll", b"x")],
            ),
            (
                "root and folder",
                vec![Z::File("ggml.dll", b"x"), Z::File("b/llama.dll", b"x")],
            ),
            ("symlink", vec![Z::Link("ggml.dll", "../../etc/passwd")]),
            (
                "duplicate",
                vec![
                    Z::File("llama-server.exe", b"x"),
                    Z::File("llama-server.exe", b"y"),
                ],
            ),
        ];
        for (what, entries) in cases {
            let tmp = tempfile::tempdir().unwrap();
            let staging = tmp.path().join("staging");
            std::fs::create_dir_all(&staging).unwrap();
            // The writer itself may refuse some names (a duplicate): that
            // is a refusal too, at the source.
            let Ok(bytes) = std::panic::catch_unwind(|| zip_bytes(&entries)) else {
                continue;
            };
            let err = extract_zip(std::io::Cursor::new(bytes), &staging);
            assert!(
                matches!(err, Err(EngineError::RuntimeInstall { .. })),
                "{what}: {err:?}"
            );
            let outside: Vec<_> = std::fs::read_dir(tmp.path())
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .collect();
            assert_eq!(outside, vec![std::ffi::OsString::from("staging")], "{what}");
        }
        assert!(allowed_name("llama-server-impl.dll"));
        assert!(!allowed_name("llama-bench-impl.dll"));
        assert!(allowed_name("LICENSE-LLVM-OpenMP"));
    }

    /// What `install` runs after the hashed download, on Windows.
    #[cfg(windows)]
    #[tokio::test]
    async fn installs_from_a_downloaded_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = tmp.path().join("r.zip");
        std::fs::write(&archive, zip_bytes(&windows_release())).unwrap();
        let rt = LlamaRuntime::new(tmp.path().join("runtimes/llama"));
        rt.install_archive(&archive, "b1", "test", &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());
        assert_eq!(rt.build().as_deref(), Some("b1"));
        assert_eq!(std::fs::read(rt.server_path()).unwrap(), b"server");
        let bad = tmp.path().join("bad.zip");
        std::fs::write(&bad, zip_bytes(&[Z::File("ggml.dll", b"x")])).unwrap();
        assert!(
            rt.install_archive(&bad, "b2", "test", &CancellationToken::new())
                .await
                .is_err()
        );
        assert_eq!(rt.build().as_deref(), Some("b1"));
    }

    /// Network (39 MB) and this machine's GPU stack: the pinned Windows
    /// release downloads with its hash, installs, and its server runs from
    /// the runtime folder with only the files kept.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore]
    async fn pinned_windows_release_installs_and_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let rt = LlamaRuntime::new(tmp.path().join("runtimes/llama"));
        let store = ModelStore::new(tmp.path().join("models"));
        rt.install(&store, None, &|_, _, _| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert!(rt.is_installed());
        let mut cmd = tokio::process::Command::new(rt.server_path());
        cmd.arg("--version").envs(rt.library_env());
        crate::children::no_window(&mut cmd);
        let out = cmd.output().await.unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "{text}");
        assert!(text.contains("build 12588"), "{text}");
    }
}
