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

//! The sidecar's Python environment, installed by `uv` under the app root.
//!
//! The Python project (pyproject, lock, server script) is embedded in the
//! binary and written to `<root>/sidecar/`. Setup picks an interpreter in
//! [`PYTHON_RANGE`]: one already installed on the machine if uv can find one,
//! otherwise a uv-managed CPython [`MANAGED_PYTHON`] downloaded into
//! `<root>/python/`. `uv sync --frozen` then installs the locked dependencies
//! into `<root>/sidecar/.venv/`. uv's download cache is kept in
//! `<root>/cache/uv/` so nothing is written outside the root (and so installs
//! can clone or hard-link from the cache, which needs the same volume).

use crate::error::{EngineError, Result};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncRead;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const PYPROJECT: &str = include_str!("../sidecar/pyproject.toml");
const UV_LOCK: &str = include_str!("../sidecar/uv.lock");

/// Interpreters the locked dependencies support. Must equal
/// `requires-python` in `sidecar/pyproject.toml` (checked by a test): the
/// floor is omnivoice's, the ceiling is torch 2.8.0's last wheels (cp313).
pub const PYTHON_RANGE: &str = ">=3.10, <3.14";
/// Version downloaded when no compatible interpreter is installed (the one
/// the end-to-end measurements were made with).
pub const MANAGED_PYTHON: &str = "3.12";
pub(crate) const SERVER_PY: &str = include_str!("../sidecar/server.py");

/// Version downloaded when no usable uv is installed.
pub const UV_DOWNLOAD_VERSION: &str = "0.11.28";
/// Oldest uv known to read our lock file format (`revision = 3`).
const UV_MIN_VERSION: (u32, u32, u32) = (0, 8, 0);
const READY_MARKER: &str = ".installed";

/// Log callback for setup: one line of uv output or a status message.
pub type LogFn<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// A Python project the engine installs with uv: the OmniVoice sidecar's
/// ([`PythonEnv::new`]) or a TTS model's from its manifest
/// (`tts_models`). Everything in it is compiled into the binary.
#[derive(Debug, Clone)]
pub struct PythonProject {
    /// Shown in log lines ("Python environment for Kokoro ready").
    pub label: String,
    pub pyproject: &'static str,
    pub lock: &'static str,
    /// Scripts written next to the project before each start, by file name.
    /// The first one is the one the interpreter runs.
    pub scripts: Vec<(&'static str, &'static str)>,
    /// `requires-python` of the project.
    pub python_range: String,
    /// Downloaded by uv when no installed interpreter is in range.
    pub managed_python: String,
}

impl PythonProject {
    /// The OmniVoice sidecar.
    pub fn omnivoice() -> Self {
        Self {
            label: "OmniVoice".into(),
            pyproject: PYPROJECT,
            lock: UV_LOCK,
            scripts: vec![("server.py", SERVER_PY)],
            python_range: PYTHON_RANGE.into(),
            managed_python: MANAGED_PYTHON.into(),
        }
    }

    /// Hash of everything that decides the installed packages. The scripts
    /// are excluded: they are rewritten on every start and need no sync.
    pub fn deps_hash(&self) -> String {
        let mut h = Sha256::new();
        for part in [
            self.pyproject,
            self.lock,
            self.python_range.as_str(),
            std::env::consts::OS,
            std::env::consts::ARCH,
        ] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        hex(&h.finalize())
    }
}

pub struct PythonEnv {
    root: PathBuf,
    /// Where the project, its scripts and its `.venv` live.
    dir: PathBuf,
    project: PythonProject,
    uv_override: Option<PathBuf>,
    uv_download_base: String,
    /// Replaces the PATH uv searches for interpreters (tests).
    search_path: Option<OsString>,
}

/// The interpreter a venv was built on, as recorded in the ready marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Interpreter {
    pub path: PathBuf,
    pub version: String,
    pub origin: Origin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Already installed on the machine (Homebrew, python.org, pyenv, distro).
    System,
    /// uv-managed, downloaded into `<root>/python` by an earlier setup.
    ManagedExisting,
    /// uv-managed, downloaded into `<root>/python` by this setup.
    Downloaded,
}

impl Origin {
    fn as_str(self) -> &'static str {
        match self {
            Origin::System => "system",
            Origin::ManagedExisting => "managed",
            Origin::Downloaded => "downloaded",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "system" => Origin::System,
            "managed" => Origin::ManagedExisting,
            "downloaded" => Origin::Downloaded,
            _ => return None,
        })
    }

    fn describe(self) -> &'static str {
        match self {
            Origin::System => "found on this system",
            Origin::ManagedExisting => "downloaded earlier by Clone Studio",
            Origin::Downloaded => "downloaded by Clone Studio",
        }
    }
}

impl PythonEnv {
    /// `root` is the app data directory. `uv_path` forces a specific uv.
    pub fn new(root: impl Into<PathBuf>, uv_path: Option<PathBuf>) -> Self {
        let root = root.into();
        Self::for_project(
            root.clone(),
            root.join("sidecar"),
            PythonProject::omnivoice(),
            uv_path,
        )
    }

    /// The environment of `project`, in `dir` (`<root>/python-envs/<id>`
    /// for a TTS model). uv's cache and downloaded interpreters stay shared
    /// under `root`; the venv is the project's alone.
    pub fn for_project(
        root: impl Into<PathBuf>,
        dir: PathBuf,
        project: PythonProject,
        uv_path: Option<PathBuf>,
    ) -> Self {
        Self {
            root: root.into(),
            dir,
            project,
            uv_override: uv_path,
            uv_download_base: "https://github.com/astral-sh/uv/releases/download".into(),
            search_path: None,
        }
    }

    pub fn project_dir(&self) -> PathBuf {
        self.dir.clone()
    }

    pub fn project(&self) -> &PythonProject {
        &self.project
    }

    pub fn venv_dir(&self) -> PathBuf {
        self.project_dir().join(".venv")
    }

    pub fn python_path(&self) -> PathBuf {
        if cfg!(windows) {
            self.venv_dir().join("Scripts").join("python.exe")
        } else {
            self.venv_dir().join("bin").join("python")
        }
    }

    /// The script the interpreter runs (the project's first).
    pub fn server_script(&self) -> PathBuf {
        self.project_dir()
            .join(self.project.scripts.first().map_or("server.py", |s| s.0))
    }

    fn marker_path(&self) -> PathBuf {
        self.project_dir().join(READY_MARKER)
    }

    /// Hash of everything that decides the installed packages. The server
    /// script is excluded: it is rewritten on every start and needs no sync.
    /// The OmniVoice project's [`PythonProject::deps_hash`].
    pub fn deps_hash() -> String {
        PythonProject::omnivoice().deps_hash()
    }

    /// Cheap (a few stats and two small reads): the marker written after the
    /// last successful sync names the embedded project's hash, and the venv
    /// still has a working base interpreter. A venv only links to the Python
    /// it was built on, so uninstalling that Python breaks it; this notices
    /// and setup rebuilds the venv on another interpreter.
    pub fn is_ready(&self) -> bool {
        let Ok(marker) = std::fs::read_to_string(self.marker_path()) else {
            return false;
        };
        marker.lines().next().map(str::trim) == Some(self.project.deps_hash().as_str())
            // Follows the venv's symlink to the base interpreter on Unix.
            && self.python_path().is_file()
            && venv_home(&self.venv_dir()).is_some_and(|home| home.is_dir())
    }

    /// The interpreter recorded by the last successful setup.
    pub(crate) fn interpreter(&self) -> Option<Interpreter> {
        let marker = std::fs::read_to_string(self.marker_path()).ok()?;
        let mut lines = marker.lines().skip(1);
        Some(Interpreter {
            path: PathBuf::from(lines.next()?),
            version: lines.next()?.to_string(),
            origin: Origin::parse(lines.next()?)?,
        })
    }

    /// Writes `server.py` if it differs from the embedded copy. Called before
    /// each sidecar start so an app update ships its new script.
    pub async fn write_server_script(&self) -> Result<PathBuf> {
        for (name, text) in &self.project.scripts {
            let path = self.project_dir().join(name);
            if tokio::fs::read_to_string(&path).await.ok().as_deref() != Some(*text) {
                write_atomic(&path, text.as_bytes()).await?;
            }
        }
        Ok(self.server_script())
    }

    /// Installs or updates the environment. No-op when already ready.
    pub async fn ensure(&self, log: LogFn<'_>, cancel: &CancellationToken) -> Result<()> {
        if self.is_ready() {
            if let Some(i) = self.interpreter() {
                log(&format!(
                    "Python environment ready (Python {} at {}, {})",
                    i.version,
                    i.path.display(),
                    i.origin.describe()
                ));
            }
            self.write_server_script().await?;
            return Ok(());
        }
        let dir = self.project_dir();
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| EngineError::io(&dir, e))?;
        let marker = self.marker_path();
        if marker.exists() {
            tokio::fs::remove_file(&marker)
                .await
                .map_err(|e| EngineError::io(&marker, e))?;
        }
        write_atomic(
            &dir.join("pyproject.toml"),
            self.project.pyproject.as_bytes(),
        )
        .await?;
        write_atomic(&dir.join("uv.lock"), self.project.lock.as_bytes()).await?;
        // Left by older versions, which pinned 3.12; uv would obey it.
        let stale = dir.join(".python-version");
        if stale.exists() {
            tokio::fs::remove_file(&stale)
                .await
                .map_err(|e| EngineError::io(&stale, e))?;
        }
        self.write_server_script().await?;

        let uv = self.find_or_install_uv(log, cancel).await?;
        log(&format!("Using uv at {}", uv.display()));
        let python = self.choose_python(&uv, log, cancel).await?;
        log(&format!(
            "Using Python {} at {} ({})",
            python.version,
            python.path.display(),
            python.origin.describe()
        ));

        let mut cmd = Command::new(&uv);
        cmd.args([
            "sync",
            "--frozen",
            "--compile-bytecode",
            "--no-progress",
            "--color",
            "never",
            "--python",
        ])
        .arg(&python.path)
        .current_dir(&dir);
        self.apply_uv_env(&mut cmd);
        // The interpreter is chosen; uv must not fetch another one.
        cmd.env("UV_PYTHON_DOWNLOADS", "never");
        let status = run_streaming(cmd, log, cancel).await?;
        if !status.success() {
            return Err(EngineError::PythonEnv(format!(
                "uv sync exited with {status}; see the log above"
            )));
        }
        if !self.python_path().is_file() {
            return Err(EngineError::PythonEnv(format!(
                "uv finished but {} is missing",
                self.python_path().display()
            )));
        }
        let record = format!(
            "{}\n{}\n{}\n{}\n",
            self.project.deps_hash(),
            python.path.display(),
            python.version,
            python.origin.as_str()
        );
        write_atomic(&marker, record.as_bytes()).await?;
        log(&format!(
            "Python environment for {} ready",
            self.project.label
        ));
        Ok(())
    }

    /// An installed interpreter in range if uv sees one, else one this app
    /// downloaded before, else a fresh uv-managed download.
    async fn choose_python(
        &self,
        uv: &Path,
        log: LogFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<Interpreter> {
        let (range, managed) = (
            self.project.python_range.as_str(),
            self.project.managed_python.as_str(),
        );
        if let Some(path) = self.find_python(uv, "only-system", range).await {
            return self.describe_python(path, Origin::System).await;
        }
        log(&format!(
            "No installed Python {range} found{}",
            if cfg!(windows) {
                ""
            } else {
                " on the search path"
            }
        ));
        if let Some(path) = self.find_python(uv, "only-managed", range).await {
            return self.describe_python(path, Origin::ManagedExisting).await;
        }
        log(&format!("Downloading Python {managed}"));
        let mut cmd = Command::new(uv);
        cmd.args([
            "python",
            "install",
            "--no-bin",
            "--no-registry",
            "--color",
            "never",
        ])
        .arg(managed)
        .current_dir(&self.root);
        self.apply_uv_env(&mut cmd);
        let status = run_streaming(cmd, log, cancel).await?;
        if !status.success() {
            return Err(EngineError::PythonEnv(format!(
                "downloading Python {managed} failed ({status}); see the log above"
            )));
        }
        match self.find_python(uv, "only-managed", managed).await {
            Some(path) => self.describe_python(path, Origin::Downloaded).await,
            None => Err(EngineError::PythonEnv(format!(
                "Python {managed} was downloaded but uv cannot find it"
            ))),
        }
    }

    /// `uv python find` restricted to non-venv interpreters. Runs from the
    /// root so a `.venv` in the working directory is never picked.
    async fn find_python(&self, uv: &Path, preference: &str, request: &str) -> Option<PathBuf> {
        let mut cmd = Command::new(uv);
        cmd.args([
            "python",
            "find",
            "--system",
            "--no-project",
            "--python-preference",
            preference,
            request,
        ])
        .current_dir(&self.root)
        .stdin(Stdio::null())
        .kill_on_drop(true);
        self.apply_uv_env(&mut cmd);
        cmd.env("UV_PYTHON_DOWNLOADS", "never");
        if let Some(path) = self.python_search_path() {
            cmd.env("PATH", path);
        }
        crate::children::no_window(&mut cmd);
        let out = cmd.output().await.ok()?;
        if !out.status.success() {
            return None;
        }
        let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
        path.is_file().then_some(path)
    }

    async fn describe_python(&self, path: PathBuf, origin: Origin) -> Result<Interpreter> {
        let mut cmd = Command::new(&path);
        cmd.args([
            "-I",
            "-c",
            "import sys; print('%d.%d.%d' % sys.version_info[:3])",
        ])
        .stdin(Stdio::null())
        .kill_on_drop(true);
        crate::children::no_window(&mut cmd);
        let out = cmd.output().await.map_err(|e| {
            EngineError::PythonEnv(format!("could not run {}: {e}", path.display()))
        })?;
        if !out.status.success() {
            return Err(EngineError::PythonEnv(format!(
                "{} does not run",
                path.display()
            )));
        }
        Ok(Interpreter {
            version: String::from_utf8_lossy(&out.stdout).trim().to_string(),
            path,
            origin,
        })
    }

    /// PATH for interpreter discovery: the app's PATH plus the usual install
    /// locations (a macOS GUI app gets only /usr/bin:/bin:/usr/sbin:/sbin).
    fn python_search_path(&self) -> Option<OsString> {
        if let Some(p) = &self.search_path {
            return Some(p.clone());
        }
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        let home = home_dir();
        if cfg!(unix) {
            dirs.push("/opt/homebrew/bin".into());
            dirs.push("/usr/local/bin".into());
            if let Some(h) = &home {
                dirs.push(h.join(".local").join("bin"));
                // pyenv: the versions themselves, not the shims.
                if let Ok(rd) = std::fs::read_dir(h.join(".pyenv").join("versions")) {
                    dirs.extend(rd.flatten().map(|e| e.path().join("bin")));
                }
            }
        }
        if cfg!(target_os = "macos") {
            // python.org installers.
            if let Ok(rd) = std::fs::read_dir("/Library/Frameworks/Python.framework/Versions") {
                dirs.extend(rd.flatten().map(|e| e.path().join("bin")));
            }
            // /usr/bin/python3 is Apple's 3.9 (too old) and, without the
            // Command Line Tools, a stub that pops an install dialog.
            dirs.retain(|d| d != Path::new("/usr/bin"));
        }
        dirs.retain(|d| d.is_dir());
        dirs.dedup();
        std::env::join_paths(dirs).ok()
    }

    /// Keeps uv's Python, cache and venv under the root, and isolates the run
    /// from the user's uv configuration and any active environment.
    fn apply_uv_env(&self, cmd: &mut Command) {
        let vars: [(&str, OsString); 6] = [
            ("UV_PYTHON_INSTALL_DIR", self.managed_python_dir().into()),
            ("UV_CACHE_DIR", self.root.join("cache").join("uv").into()),
            ("UV_PROJECT_ENVIRONMENT", self.venv_dir().into()),
            ("UV_PYTHON_DOWNLOADS", "automatic".into()),
            ("UV_NO_CONFIG", "1".into()),
            ("UV_LINK_MODE", default_link_mode().into()),
        ];
        cmd.envs(vars);
        for k in [
            "PYTHONDONTWRITEBYTECODE",
            "VIRTUAL_ENV",
            "CONDA_PREFIX",
            "PYTHONHOME",
            "PYTHONPATH",
            "UV_PYTHON",
            "UV_SYSTEM_PYTHON",
            "UV_NO_MANAGED_PYTHON",
            "UV_OFFLINE",
            "UV_FROZEN",
            "UV_LOCKED",
        ] {
            cmd.env_remove(k);
        }
    }

    /// Explicit path, then PATH, then common install locations, then a uv
    /// previously downloaded into `<root>/bin`, then a fresh download.
    pub async fn find_or_install_uv(
        &self,
        log: LogFn<'_>,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        if let Some(p) = &self.uv_override {
            return match uv_version(p).await {
                Some(v) if v >= UV_MIN_VERSION => Ok(p.clone()),
                Some(_) => Err(EngineError::UvUnavailable(format!(
                    "{} is too old (need {}.{}.{} or newer)",
                    p.display(),
                    UV_MIN_VERSION.0,
                    UV_MIN_VERSION.1,
                    UV_MIN_VERSION.2
                ))),
                None => Err(EngineError::UvUnavailable(format!(
                    "{} does not run",
                    p.display()
                ))),
            };
        }
        for candidate in self.uv_candidates() {
            match uv_version(&candidate).await {
                Some(v) if v >= UV_MIN_VERSION => return Ok(candidate),
                Some(v) => log(&format!(
                    "Ignoring {} (version {}.{}.{} is too old)",
                    candidate.display(),
                    v.0,
                    v.1,
                    v.2
                )),
                None => {}
            }
        }
        log(&format!(
            "uv not found, downloading uv {UV_DOWNLOAD_VERSION}"
        ));
        self.download_uv(cancel).await
    }

    /// Where setup puts uv when it has to download it (`<root>/bin`).
    pub fn bundled_uv_path(&self) -> PathBuf {
        self.root.join("bin").join(exe("uv"))
    }

    /// Where uv installs a Python it downloads (`UV_PYTHON_INSTALL_DIR`).
    pub fn managed_python_dir(&self) -> PathBuf {
        self.root.join("python")
    }

    fn uv_candidates(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Some(path) = std::env::var_os("PATH") {
            out.extend(std::env::split_paths(&path).map(|d| d.join(exe("uv"))));
        }
        // GUI apps on macOS get a minimal PATH, so look where installers put uv.
        if let Some(home) = home_dir() {
            out.push(home.join(".local").join("bin").join(exe("uv")));
            out.push(home.join(".cargo").join("bin").join(exe("uv")));
        }
        if cfg!(unix) {
            out.push("/opt/homebrew/bin/uv".into());
            out.push("/usr/local/bin/uv".into());
            out.push("/usr/bin/uv".into());
        }
        if cfg!(windows)
            && let Some(local) = std::env::var_os("LOCALAPPDATA")
        {
            out.push(PathBuf::from(local).join("uv").join("uv.exe"));
        }
        out.push(self.bundled_uv_path());
        out.retain(|p| p.is_file());
        out.dedup();
        out
    }

    async fn download_uv(&self, cancel: &CancellationToken) -> Result<PathBuf> {
        let target = uv_target().ok_or_else(|| {
            EngineError::UvUnavailable(
                "no uv build exists for this platform; install uv manually".into(),
            )
        })?;
        let archive = if cfg!(windows) {
            format!("uv-{target}.zip")
        } else {
            format!("uv-{target}.tar.gz")
        };
        let base = format!("{}/{UV_DOWNLOAD_VERSION}/{archive}", self.uv_download_base);
        let client = reqwest::Client::new();
        let fetch = |url: String| {
            let client = client.clone();
            async move {
                let ctx = "downloading uv";
                let resp = client
                    .get(&url)
                    .send()
                    .await
                    .and_then(|r| r.error_for_status())
                    .map_err(|e| EngineError::network(ctx, e))?;
                resp.bytes().await.map_err(|e| EngineError::network(ctx, e))
            }
        };
        let (bytes, sum) = tokio::select! {
            _ = cancel.cancelled() => return Err(EngineError::Cancelled),
            r = async { tokio::try_join!(fetch(base.clone()), fetch(format!("{base}.sha256"))) } => r?,
        };
        let expected = String::from_utf8_lossy(&sum)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let actual = hex(&Sha256::digest(&bytes));
        if expected != actual {
            return Err(EngineError::UvUnavailable(format!(
                "checksum mismatch for {archive} (expected {expected}, got {actual})"
            )));
        }
        let bin_dir = self.root.join("bin");
        let dest = self.bundled_uv_path();
        let staging = self.root.join("cache").join("uv-download");
        let dest2 = dest.clone();
        let bin2 = bin_dir.clone();
        tokio::task::spawn_blocking(move || install_uv_archive(&bytes, &staging, &bin2, &dest2))
            .await
            .map_err(|e| EngineError::Internal(format!("uv install task: {e}")))??;
        if uv_version(&dest).await.is_none() {
            return Err(EngineError::UvUnavailable(format!(
                "the downloaded uv at {} does not run",
                dest.display()
            )));
        }
        Ok(dest)
    }
}

/// Extracts the uv binary from a release archive into `bin_dir`.
fn install_uv_archive(bytes: &[u8], staging: &Path, bin_dir: &Path, dest: &Path) -> Result<()> {
    if staging.exists() {
        std::fs::remove_dir_all(staging).map_err(|e| EngineError::io(staging, e))?;
    }
    std::fs::create_dir_all(staging).map_err(|e| EngineError::io(staging, e))?;
    extract(bytes, staging)?;
    let found = find_file(staging, &exe("uv"))
        .ok_or_else(|| EngineError::UvUnavailable("the uv archive has no uv binary".into()))?;
    std::fs::create_dir_all(bin_dir).map_err(|e| EngineError::io(bin_dir, e))?;
    std::fs::rename(&found, dest).map_err(|e| EngineError::io(dest, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| EngineError::io(dest, e))?;
    }
    let _ = std::fs::remove_dir_all(staging);
    Ok(())
}

#[cfg(not(windows))]
fn extract(bytes: &[u8], into: &Path) -> Result<()> {
    let gz = flate2::read::GzDecoder::new(bytes);
    tar::Archive::new(gz)
        .unpack(into)
        .map_err(|e| EngineError::UvUnavailable(format!("could not unpack uv: {e}")))
}

/// The Windows release is a `.zip`; only `uv.exe` is taken from it, written
/// flat into `into` whatever folder the archive puts it in. Read in process
/// rather than by Windows' `tar.exe`: no console window, and no entry name
/// of the archive is ever used as a path.
#[cfg(windows)]
fn extract(bytes: &[u8], into: &Path) -> Result<()> {
    extract_uv_zip(bytes, into)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn extract_uv_zip(bytes: &[u8], into: &Path) -> Result<()> {
    let bad = |e: String| EngineError::UvUnavailable(format!("could not unpack uv: {e}"));
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    let want = exe("uv");
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| bad(e.to_string()))?;
        let is_uv = entry.is_file()
            && entry
                .enclosed_name()
                .and_then(|p| p.file_name().map(|n| n == want.as_str()))
                .unwrap_or(false);
        if !is_uv {
            continue;
        }
        let dest = into.join(&want);
        let mut out = std::fs::File::create(&dest).map_err(|e| EngineError::io(&dest, e))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| EngineError::io(&dest, e))?;
        return Ok(());
    }
    Err(EngineError::UvUnavailable(
        "the uv archive has no uv binary".into(),
    ))
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, name) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == name) {
            return Some(p);
        }
    }
    None
}

/// Runs `uv --version` and parses "uv X.Y.Z (...)".
async fn uv_version(path: &Path) -> Option<(u32, u32, u32)> {
    let mut cmd = Command::new(path);
    cmd.arg("--version").stdin(Stdio::null()).kill_on_drop(true);
    crate::children::no_window(&mut cmd);
    let out = cmd.output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    parse_uv_version(&String::from_utf8_lossy(&out.stdout))
}

pub(crate) fn parse_uv_version(s: &str) -> Option<(u32, u32, u32)> {
    let v = s.split_whitespace().nth(1)?;
    let mut it = v.split(['.', '-', '+']).map(|p| p.parse::<u32>());
    Some((
        it.next()?.ok()?,
        it.next()?.ok()?,
        it.next().and_then(|r| r.ok()).unwrap_or(0),
    ))
}

/// Runs a command, forwarding each stdout and stderr line to `log`. Kills it
/// on cancellation (on Windows with what it started: uv runs Python and
/// build tools as its children).
pub(crate) async fn run_streaming(
    mut cmd: Command,
    log: LogFn<'_>,
    cancel: &CancellationToken,
) -> Result<std::process::ExitStatus> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::children::no_window(&mut cmd);
    let program = cmd.as_std().get_program().to_string_lossy().into_owned();
    let mut child = cmd
        .spawn()
        .map_err(|e| EngineError::PythonEnv(format!("could not run {program}: {e}")))?;
    let tree = crate::children::Tree::of(&child);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    if let Some(out) = child.stdout.take() {
        tokio::spawn(forward_lines(out, tx.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(forward_lines(err, tx.clone()));
    }
    drop(tx);
    let mut lines_open = true;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                tree.kill();
                let _ = child.kill().await;
                return Err(EngineError::Cancelled);
            }
            line = rx.recv(), if lines_open => match line {
                Some(l) => log(&l),
                None => lines_open = false,
            },
            status = child.wait(), if !lines_open => {
                return status.map_err(|e| EngineError::PythonEnv(format!("waiting for {program}: {e}")));
            }
        }
    }
}

async fn forward_lines(r: impl AsyncRead + Unpin, tx: tokio::sync::mpsc::UnboundedSender<String>) {
    let mut lines = crate::children::lossy_lines(r);
    while let Ok(Some(l)) = lines.next_line().await {
        let l = l.trim_end().to_string();
        if !l.is_empty() && tx.send(l).is_err() {
            break;
        }
    }
}

pub(crate) async fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| EngineError::io(parent, e))?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    tokio::fs::write(&tmp, data)
        .await
        .map_err(|e| EngineError::io(&tmp, e))?;
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|e| EngineError::io(path, e))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

/// The `home` key of a venv's `pyvenv.cfg`: the base interpreter's directory.
fn venv_home(venv: &Path) -> Option<PathBuf> {
    let cfg = std::fs::read_to_string(venv.join("pyvenv.cfg")).ok()?;
    cfg.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "home").then(|| PathBuf::from(v.trim()))
    })
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Copy-on-write clones on APFS, hard links elsewhere: the cache and the venv
/// share a volume, so neither costs a second copy of torch.
fn default_link_mode() -> &'static str {
    if cfg!(target_os = "macos") {
        "clone"
    } else {
        "hardlink"
    }
}

fn uv_target() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("linux", "aarch64") => "aarch64-unknown-linux-gnu",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        ("windows", "aarch64") => "aarch64-pc-windows-msvc",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uv_versions() {
        assert_eq!(
            parse_uv_version("uv 0.11.28 (Homebrew 2026-07-07 aarch64-apple-darwin)"),
            Some((0, 11, 28))
        );
        assert_eq!(parse_uv_version("uv 0.9.0"), Some((0, 9, 0)));
        assert_eq!(parse_uv_version("uv 1.2"), Some((1, 2, 0)));
        assert_eq!(parse_uv_version("garbage"), None);
    }

    #[test]
    fn embedded_project_is_consistent() {
        assert!(PYPROJECT.contains("omnivoice==0.2.1"));
        assert!(PYPROJECT.contains("torch==2.8.0"));
        assert!(UV_LOCK.contains("name = \"omnivoice\""));
        assert!(
            PYPROJECT.contains(&format!("requires-python = \"{PYTHON_RANGE}\"")),
            "PYTHON_RANGE must match pyproject.toml"
        );
        assert!(UV_LOCK.contains(&format!("requires-python = \"{PYTHON_RANGE}\"")));
        assert!(SERVER_PY.contains("PROTOCOL_VERSION = 1"));
    }

    /// A fake venv whose `bin/python` links to `base` (Unix layout).
    #[cfg(unix)]
    fn fake_venv(env: &PythonEnv, base: &Path) {
        let py = env.python_path();
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(&py);
        std::os::unix::fs::symlink(base, &py).unwrap();
        std::fs::write(
            env.venv_dir().join("pyvenv.cfg"),
            format!(
                "home = {}\nversion_info = 3.12.13\n",
                base.parent().unwrap().display()
            ),
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn readiness_marker_tracks_project_and_interpreter() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("pybase").join("bin");
        std::fs::create_dir_all(&base_dir).unwrap();
        let base = base_dir.join("python3.12");
        std::fs::write(&base, b"").unwrap();
        let env = PythonEnv::new(tmp.path().join("root"), None);
        assert!(!env.is_ready());
        fake_venv(&env, &base);
        assert!(!env.is_ready(), "no marker yet");
        std::fs::write(env.marker_path(), "stale-hash\n").unwrap();
        assert!(!env.is_ready(), "marker for another project");
        let record = format!(
            "{}\n{}\n3.12.13\nsystem\n",
            PythonEnv::deps_hash(),
            base.display()
        );
        std::fs::write(env.marker_path(), &record).unwrap();
        assert!(env.is_ready());
        assert_eq!(
            env.interpreter(),
            Some(Interpreter {
                path: base.clone(),
                version: "3.12.13".into(),
                origin: Origin::System
            })
        );
        // The base Python is uninstalled: the venv link dangles.
        std::fs::remove_file(&base).unwrap();
        assert!(!env.is_ready(), "dangling interpreter link");
        // Link fine but the recorded home is gone (Windows-style venvs copy
        // the launcher, so only `home` tells).
        let other = tmp.path().join("elsewhere");
        std::fs::write(&other, b"").unwrap();
        fake_venv(&env, &other);
        std::fs::write(
            env.venv_dir().join("pyvenv.cfg"),
            "home = /nonexistent/python/bin\n",
        )
        .unwrap();
        assert!(!env.is_ready(), "missing home");
        std::fs::remove_file(env.venv_dir().join("pyvenv.cfg")).unwrap();
        assert!(!env.is_ready(), "no pyvenv.cfg");
    }

    /// Windows layout: `Scripts\python.exe` is a copied launcher, so only
    /// the `home` of `pyvenv.cfg` tells whether the base Python is there.
    #[cfg(windows)]
    #[tokio::test]
    async fn readiness_marker_tracks_project_and_interpreter_windows() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("pybase");
        std::fs::create_dir_all(&base_dir).unwrap();
        let base = base_dir.join("python.exe");
        std::fs::write(&base, b"").unwrap();
        let env = PythonEnv::new(tmp.path().join("root"), None);
        assert!(!env.is_ready());
        let py = env.python_path();
        assert!(py.ends_with(r"Scripts\python.exe"), "{}", py.display());
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::write(&py, b"launcher").unwrap();
        std::fs::write(
            env.venv_dir().join("pyvenv.cfg"),
            format!("home = {}\nversion_info = 3.12.13\n", base_dir.display()),
        )
        .unwrap();
        assert!(!env.is_ready(), "no marker yet");
        std::fs::write(env.marker_path(), "stale-hash\n").unwrap();
        assert!(!env.is_ready(), "marker for another project");
        let record = format!(
            "{}\n{}\n3.12.13\nsystem\n",
            PythonEnv::deps_hash(),
            base.display()
        );
        std::fs::write(env.marker_path(), &record).unwrap();
        assert!(env.is_ready());
        assert_eq!(env.interpreter().unwrap().path, base);
        // The base Python is uninstalled.
        std::fs::remove_dir_all(&base_dir).unwrap();
        assert!(!env.is_ready(), "missing home");
        std::fs::create_dir_all(&base_dir).unwrap();
        assert!(env.is_ready());
        std::fs::remove_file(env.venv_dir().join("pyvenv.cfg")).unwrap();
        assert!(!env.is_ready(), "no pyvenv.cfg");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn explicit_uv_path_is_checked_windows() {
        let tmp = tempfile::tempdir().unwrap();
        // A batch file stands in for uv (Rust runs it through cmd.exe).
        let fake = tmp.path().join("uv.cmd");
        std::fs::write(&fake, "@echo uv 0.5.0\r\n").unwrap();
        let env = PythonEnv::new(tmp.path(), Some(fake.clone()));
        let err = env
            .find_or_install_uv(&|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("too old"), "{err}");
        std::fs::write(&fake, "@echo uv 0.11.2\r\n").unwrap();
        let found = env
            .find_or_install_uv(&|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(found, fake);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn streams_output_and_cancels_windows() {
        let lines = std::sync::Mutex::new(Vec::new());
        let log = |l: &str| lines.lock().unwrap().push(l.to_string());
        let mut cmd = Command::new("cmd.exe");
        cmd.raw_arg("/d /c \"echo out& echo err 1>&2& exit /b 3\"");
        let status = run_streaming(cmd, &log, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(status.code(), Some(3));
        let mut got = lines.lock().unwrap().clone();
        got.sort();
        assert_eq!(got, vec!["err", "out"]);

        // A cancel ends the command and the grandchild it started. Timed
        // from the cancel, not from the call: std serialises every spawn of
        // the process behind one lock, and with the suite's other tests
        // starting Python at once (0.2 to 1 s per CreateProcess of
        // python.exe on the Windows machine, cmd.exe 2 ms), the spawn alone
        // took 3.5 to 5.8 s there (2026-11-27). The current-thread runtime
        // fires the cancel once the spawn returns.
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        let fired = std::sync::Arc::new(std::sync::Mutex::new(None));
        let f2 = fired.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            *f2.lock().unwrap() = Some(std::time::Instant::now());
            c2.cancel();
        });
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c", "ping", "-n", "30", "127.0.0.1"]);
        let err = run_streaming(cmd, &|_| {}, &cancel).await.unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        let after = fired.lock().unwrap().unwrap().elapsed();
        assert!(after.as_secs() < 5, "{after:?} after the cancel");
    }

    /// Only `uv.exe` (by file name, wherever it sits) leaves the archive.
    #[test]
    fn takes_only_uv_from_the_zip() {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            let nested = format!("uv-x86_64/{}", exe("uv"));
            for (name, data) in [
                ("../evil.exe", &b"no"[..]),
                ("uvx.exe", b"no"),
                (nested.as_str(), b"real"),
            ] {
                z.start_file(name, o).unwrap();
                z.write_all(data).unwrap();
            }
            z.finish().unwrap();
        }
        let tmp = tempfile::tempdir().unwrap();
        extract_uv_zip(buf.get_ref(), tmp.path()).unwrap();
        let names: Vec<_> = std::fs::read_dir(tmp.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![exe("uv")]);
        assert_eq!(std::fs::read(tmp.path().join(exe("uv"))).unwrap(), b"real");
        assert!(!tmp.path().parent().unwrap().join("evil.exe").exists());
        let err = extract_uv_zip(b"not a zip", tmp.path()).unwrap_err();
        assert!(matches!(err, EngineError::UvUnavailable(_)));
    }

    #[test]
    fn reads_venv_home() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("pyvenv.cfg"),
            "home = /opt/homebrew/opt/python@3.12/bin\nimplementation = CPython\nuv = 0.11.28\n",
        )
        .unwrap();
        assert_eq!(
            venv_home(tmp.path()),
            Some(PathBuf::from("/opt/homebrew/opt/python@3.12/bin"))
        );
    }

    #[tokio::test]
    async fn server_script_is_rewritten_when_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let env = PythonEnv::new(tmp.path(), None);
        let p = env.write_server_script().await.unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), SERVER_PY);
        std::fs::write(&p, "old").unwrap();
        env.write_server_script().await.unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), SERVER_PY);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn explicit_uv_path_is_checked() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let fake = tmp.path().join("uv");
        std::fs::write(&fake, "#!/bin/sh\necho 'uv 0.5.0'\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let env = PythonEnv::new(tmp.path(), Some(fake.clone()));
        let err = env
            .find_or_install_uv(&|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("too old"), "{err}");
        std::fs::write(&fake, "#!/bin/sh\necho 'uv 0.11.2'\n").unwrap();
        let found = env
            .find_or_install_uv(&|_| {}, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(found, fake);
    }

    /// Network: fetches the pinned uv release and checks it runs.
    #[tokio::test]
    #[ignore]
    async fn downloads_uv_release() {
        let tmp = tempfile::tempdir().unwrap();
        let env = PythonEnv::new(tmp.path(), None);
        let uv = env.download_uv(&CancellationToken::new()).await.unwrap();
        assert_eq!(uv, env.bundled_uv_path());
        let v = uv_version(&uv).await.unwrap();
        assert_eq!(format!("{}.{}.{}", v.0, v.1, v.2), UV_DOWNLOAD_VERSION);
    }

    /// Full install into an empty root, then checks that the venv works and
    /// was built on the interpreter the marker names.
    async fn install_and_check(env: &PythonEnv, root: &Path) -> Interpreter {
        let lines = std::sync::Mutex::new(Vec::<String>::new());
        let log = |l: &str| {
            eprintln!("{l}");
            lines.lock().unwrap().push(l.to_string());
        };
        let t = std::time::Instant::now();
        env.ensure(&log, &CancellationToken::new()).await.unwrap();
        eprintln!("installed in {:.1}s", t.elapsed().as_secs_f32());
        assert!(env.is_ready());
        let interp = env.interpreter().unwrap();
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .any(|l| l.starts_with(&format!("Using Python {} at ", interp.version))),
            "setup log names the interpreter"
        );
        let out = std::process::Command::new(env.python_path())
            .args([
                "-I",
                "-c",
                "import sys, torch, omnivoice; print(sys.prefix); print(sys.base_prefix)",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let root = root.canonicalize().unwrap();
        assert!(
            stdout
                .lines()
                .next()
                .unwrap()
                .starts_with(root.to_str().unwrap()),
            "{stdout}"
        );
        interp
    }

    /// Network: a compatible installed Python (Homebrew 3.12 here) is used
    /// and nothing is downloaded into `<root>/python`.
    #[tokio::test]
    #[ignore]
    async fn installs_env_on_system_python() {
        let tmp = tempfile::tempdir().unwrap();
        let env = PythonEnv::new(tmp.path(), None);
        let interp = install_and_check(&env, tmp.path()).await;
        eprintln!("{interp:?}");
        assert_eq!(interp.origin, Origin::System);
        assert!(
            !tmp.path().join("python").exists(),
            "no managed Python downloaded"
        );
    }

    /// Network: with no compatible Python on the search path, a managed one
    /// is downloaded into `<root>/python`. Removing it then invalidates the
    /// env, and the next setup finds a fallback again.
    #[tokio::test]
    #[ignore]
    async fn installs_env_on_downloaded_python() {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = PythonEnv::new(tmp.path(), None);
        env.search_path = Some("/nonexistent".into());
        let interp = install_and_check(&env, tmp.path()).await;
        eprintln!("{interp:?}");
        assert_eq!(interp.origin, Origin::Downloaded);
        assert!(interp.path.starts_with(tmp.path().join("python")));
        assert!(interp.version.starts_with("3.12."));

        // Uninstall the interpreter the venv was built on.
        std::fs::remove_dir_all(tmp.path().join("python")).unwrap();
        assert!(!env.is_ready(), "broken venv detected");
        env.search_path = None;
        let again = install_and_check(&env, tmp.path()).await;
        eprintln!("{again:?}");
        assert_eq!(again.origin, Origin::System);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn streams_output_and_cancels() {
        let lines = std::sync::Mutex::new(Vec::new());
        let log = |l: &str| lines.lock().unwrap().push(l.to_string());
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo out; echo err >&2; exit 3"]);
        let status = run_streaming(cmd, &log, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(status.code(), Some(3));
        let mut got = lines.lock().unwrap().clone();
        got.sort();
        assert_eq!(got, vec!["err", "out"]);

        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            c2.cancel();
        });
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30"]);
        let t = std::time::Instant::now();
        let err = run_streaming(cmd, &|_| {}, &cancel).await.unwrap_err();
        assert!(matches!(err, EngineError::Cancelled));
        assert!(t.elapsed().as_secs() < 5);
    }
}
