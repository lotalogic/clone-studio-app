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

//! Models run by `audiocpp_server`, the HTTP server of audio.cpp
//! (github.com/0xShug0/audio.cpp, Apache-2.0), on 127.0.0.1: one GGUF file
//! per model, which holds the weights, the tokenizer, the codec and the
//! ready-made voices.
//!
//! - the runtime is upstream's own release build for this machine (CUDA,
//!   Vulkan or Metal, chosen from the platform and the NVIDIA driver:
//!   [`VARIANTS`], [`choose`]), its archives pinned by size and SHA-256,
//!   downloaded and extracted under `<root>/runtimes/audiocpp/`
//!   ([`AudiocppRuntime`]);
//! - [`server`]: the [`TtsEngine`](crate::tts::TtsEngine) implementation.
//!
//! The entry gives the kind its configuration (`engine_options`): the
//! server's model `family` and `task`, and the family's session options as
//! keys `session.<family>.<option>` (passed as `--session-option`; e.g. how
//! many prepared voices the family keeps in memory).

pub mod server;

pub use server::{AudiocppConfig, AudiocppServer};

use crate::error::{EngineError, Result};
use crate::hardware::{CudaFloor, NvidiaGpu};
use crate::models::{DownloadProgress, ModelStore};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

/// Environment variable naming a folder that holds a build of audio.cpp
/// laid out as its release archives are (`audiocpp_server`, the libraries
/// and `model_specs/` side by side): the runtime is copied from it instead
/// of downloaded. The way on a platform without a pinned archive.
pub const BUILD_DIR_VAR: &str = "CLONE_STUDIO_AUDIOCPP_BUILD";
/// The backend of that build, given to `--backend` (default: `metal` on
/// macOS, `vulkan` elsewhere).
pub const BUILD_BACKEND_VAR: &str = "CLONE_STUDIO_AUDIOCPP_BACKEND";
/// The version recorded for a runtime copied from a local build.
const LOCAL: &str = "local";
const MANIFEST: &str = ".runtime.json";
/// Beside the runtime folder (it survives a reinstall): the builds whose
/// graphics backend found no device on this machine.
const REFUSED: &str = ".audiocpp-refused.json";
/// The folder of per-family model descriptions the server reads beside it.
const SPECS_DIR: &str = "model_specs";
/// The upstream release every variant comes from.
pub const VERSION: &str = "v0.9.7";
/// The `--backend` that every build carries: where a start falls back.
pub const CPU: &str = "cpu";

/// One release archive, pinned by size and SHA-256 (the GitHub release
/// digest, and the file downloaded and hashed again on 2026-12-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Archive {
    pub url: &'static str,
    pub file_name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// One build of the release for a platform: its archives (the program, and
/// for CUDA the separate runtime libraries upstream ships beside it),
/// extracted into the same folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variant {
    /// Recorded in `.runtime.json`; upstream's name for the build.
    pub id: &'static str,
    /// `<os>-<arch>`, as `llm::runtime::current_target` spells it.
    pub target: &'static str,
    /// Given to `--backend`.
    pub backend: &'static str,
    /// What the machine must have for this build; `None`: any machine of
    /// the target.
    pub needs: Option<CudaFloor>,
    /// Someone ran `audiocpp_server` from this build on such a machine
    /// (the decision entry says where). `false`: pinned, not run.
    pub ran: bool,
    pub archives: &'static [Archive],
}

impl Variant {
    pub fn bytes(&self) -> u64 {
        self.archives.iter().map(|a| a.size).sum()
    }

    /// Whether this machine (its NVIDIA adapters) meets [`Variant::needs`].
    pub fn suits(&self, nvidia: &[NvidiaGpu]) -> bool {
        self.needs
            .is_none_or(|floor| nvidia.iter().any(|g| g.meets(&floor)))
    }
}

const fn archive(
    file_name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
) -> Archive {
    Archive {
        url,
        file_name,
        size,
        sha256,
    }
}

/// The builds of release v0.9.7, per platform, in order of preference: the
/// first whose needs the machine meets and that did not fail here is
/// installed ([`choose`]); the last of a platform needs nothing.
///
/// - CUDA where an NVIDIA adapter can run it: upstream compiles kernels for
///   compute capability 7.5 (Turing) and newer, and CUDA 13 needs a driver
///   of the R580 branch or later, CUDA 12.x one of R525 or later (NVIDIA's
///   minor-version compatibility table); 12.8 is held to R570, its own
///   toolkit driver, because its kernels for adapters newer than 9.0 come
///   from PTX the driver compiles. An older driver, an older adapter, no
///   `nvidia-smi`: the Vulkan build.
/// - Vulkan elsewhere, the *portable* builds: every CPU level as its own
///   library, where the plain builds are compiled for the build machine's
///   processor (`ENGINE_ENABLE_NATIVE_CPU` on, upstream's release workflow).
/// - ROCm builds are left out (upstream marks them "test"), and so are the
///   CPU builds: every build here carries the CPU backend.
/// - The Intel Mac archive is named `metal` but is built with Metal off
///   (`GGML_METAL=OFF`, upstream's release workflow: its runners have no
///   usable GPU): it runs on the processor.
///
/// Run: only the Windows Vulkan portable build (2026-12-04, Radeon RX 5700
/// XT). The others were hashed and their file lists read, never run.
pub const VARIANTS: &[Variant] = &[
    Variant {
        id: "windows-x64-cuda13.3",
        target: "windows-x86_64",
        backend: "cuda",
        needs: Some(CudaFloor {
            driver_major: 580,
            compute: (7, 5),
        }),
        ran: false,
        archives: &[
            archive(
                "audio-v0.9.7-bin-windows-x64-cuda13.3.zip",
                "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-windows-x64-cuda13.3.zip",
                284_446_511,
                "151c940ec23a0cfa1b6daba554f086bc4e232762095350c6f519c104b30125c7",
            ),
            archive(
                "audio-v0.9.7-cudart-windows-x64-cuda13.3.zip",
                "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-cudart-windows-x64-cuda13.3.zip",
                575_457_454,
                "09da3ba1498629ffd21a085ae14d66cc191f3c80faec30307a04301419da74b0",
            ),
        ],
    },
    Variant {
        id: "windows-x64-vulkan-portable",
        target: "windows-x86_64",
        backend: "vulkan",
        needs: None,
        ran: true,
        archives: &[archive(
            "audio-v0.9.7-bin-windows-x64-vulkan-portable.zip",
            "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-windows-x64-vulkan-portable.zip",
            55_515_226,
            "8adbafdc9156f6ed5b5e2d15c9e4ece773f5b21a532ff3e28f106b5e5222ae36",
        )],
    },
    Variant {
        // Upstream's only Linux CUDA program (built for Colab's T4, server
        // only); its CUDA libraries come from the CUDA 12.8 runtime archive
        // and are found through `LD_LIBRARY_PATH` (no `$ORIGIN` run path).
        id: "ubuntu-x64-cuda12.8",
        target: "linux-x86_64",
        backend: "cuda",
        needs: Some(CudaFloor {
            driver_major: 570,
            compute: (7, 5),
        }),
        ran: false,
        archives: &[
            archive(
                "audio-v0.9.7-bin-ubuntu-x64-cuda12.8-colab.tar.gz",
                "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-ubuntu-x64-cuda12.8-colab.tar.gz",
                234_267_567,
                "c4f4467c43f1b08c946eb9b9fa51bbe89b10e86f91df1fe44c662ff200b6b7d0",
            ),
            archive(
                "audio-v0.9.7-cudart-ubuntu-x64-cuda12.8.tar.gz",
                "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-cudart-ubuntu-x64-cuda12.8.tar.gz",
                787_021_929,
                "739cc30e7df099c93b0adbbe30c87a088a8b844e420d3024ab8a17fe9aeb2ed5",
            ),
        ],
    },
    Variant {
        id: "ubuntu-x64-vulkan-portable",
        target: "linux-x86_64",
        backend: "vulkan",
        needs: None,
        ran: false,
        archives: &[archive(
            "audio-v0.9.7-bin-ubuntu-x64-vulkan-portable.tar.gz",
            "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-ubuntu-x64-vulkan-portable.tar.gz",
            87_567_326,
            "31b238ae41289fd72829fd0bf83c0813eef9e4ba99dcb407baf64161875eb91a",
        )],
    },
    Variant {
        id: "macos-arm64-metal",
        target: "macos-aarch64",
        backend: "metal",
        needs: None,
        ran: false,
        archives: &[archive(
            "audio-v0.9.7-bin-macos-arm64-metal.tar.gz",
            "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-macos-arm64-metal.tar.gz",
            42_090_031,
            "10a56675e169c68a3c61fbf87d9243e3cb549352e74babc919cdf93ab86f215f",
        )],
    },
    Variant {
        id: "macos-x64-metal",
        target: "macos-x86_64",
        // Built with Metal off (see above).
        backend: CPU,
        needs: None,
        ran: false,
        archives: &[archive(
            "audio-v0.9.7-bin-macos-x64-metal.tar.gz",
            "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-macos-x64-metal.tar.gz",
            44_567_786,
            "0f9a802e43ac100f62704e50858c2d1373b4e7d4803c0f1f7cbdc3485ae3779c",
        )],
    },
];

/// The build for `target` on a machine with `nvidia` adapters: the first
/// of [`VARIANTS`] it suits and `refused` does not name; when every one is
/// refused, the last (it needs nothing: its start falls back to the CPU).
/// `None`: no build for the platform.
pub fn choose(
    target: &str,
    nvidia: &[NvidiaGpu],
    refused: &dyn Fn(&str) -> bool,
) -> Option<&'static Variant> {
    let mut of_target = VARIANTS.iter().filter(|v| v.target == target);
    of_target
        .clone()
        .find(|v| v.suits(nvidia) && !refused(v.id))
        .or_else(|| of_target.next_back())
}

/// The value of the user's setting (`models.audiocppBuild`) that lets the
/// app choose ([`choose`]).
pub const AUTO: &str = "auto";

/// The user's choice of build: the app's ([`choose`]), one pinned build of
/// the platform whatever the machine reports, or the platform's build that
/// needs nothing started on the processor ([`CPU`]). For a detection that
/// got the machine wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BuildChoice {
    #[default]
    Auto,
    Variant(&'static Variant),
    Cpu,
}

impl BuildChoice {
    /// The choice a stored value names on `target`, and whether it named
    /// one: no value, [`AUTO`], a build of another platform or of an older
    /// release (no longer in [`VARIANTS`]) are [`BuildChoice::Auto`], the
    /// last two reported as unknown.
    pub fn parse(value: Option<&str>, target: &str) -> (Self, bool) {
        match value {
            None | Some(AUTO) | Some("") => (Self::Auto, true),
            Some(CPU) if has_cpu_option(target) => (Self::Cpu, true),
            Some(id) => VARIANTS
                .iter()
                .find(|v| v.id == id && v.target == target)
                .map_or((Self::Auto, false), |v| (Self::Variant(v), true)),
        }
    }

    /// The setting's value for it.
    pub fn value(self) -> &'static str {
        match self {
            Self::Auto => AUTO,
            Self::Variant(v) => v.id,
            Self::Cpu => CPU,
        }
    }
}

/// The platform's build that needs nothing (the last of [`VARIANTS`]).
fn plain_variant(target: &str) -> Option<&'static Variant> {
    VARIANTS.iter().rfind(|v| v.target == target)
}

/// "Processor only" is a choice of its own where the plain build has a
/// graphics backend (not on an Intel Mac, whose build already runs on the
/// processor).
fn has_cpu_option(target: &str) -> bool {
    plain_variant(target).is_some_and(|v| v.backend != CPU)
}

/// The build to have, and the backend to start it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub variant: &'static Variant,
    /// Given to `--backend` (the build's own, or [`CPU`]).
    pub backend: &'static str,
    /// The user chose it ([`BuildChoice`] other than automatic).
    pub forced: bool,
}

/// The build `choice` asks for on `target` with `nvidia` adapters, past the
/// builds `refused` there when the app chooses. A forced build is kept even
/// when it failed here: its servers then start on the processor
/// ([`AudiocppRuntime::start_backend_on`]), which the lists say.
pub fn resolve(
    target: &str,
    nvidia: &[NvidiaGpu],
    refused: &dyn Fn(&str) -> bool,
    choice: BuildChoice,
) -> Option<Wanted> {
    match choice {
        BuildChoice::Variant(v) if v.target == target => Some(Wanted {
            variant: v,
            backend: v.backend,
            forced: true,
        }),
        BuildChoice::Cpu => plain_variant(target).map(|v| Wanted {
            variant: v,
            backend: CPU,
            forced: true,
        }),
        _ => choose(target, nvidia, refused).map(|v| Wanted {
            variant: v,
            backend: v.backend,
            forced: false,
        }),
    }
}

/// One choice the setting offers on a platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildOption {
    /// The setting's value: a [`Variant::id`], or [`CPU`].
    pub value: &'static str,
    pub variant: &'static Variant,
    /// The backend its servers start with.
    pub backend: &'static str,
    /// This machine meets the build's needs ([`Variant::suits`]).
    pub suits: bool,
}

/// What the setting offers on `target` besides automatic: every pinned
/// build of the platform, then the processor alone where that is a choice
/// of its own.
pub fn build_options(target: &str, nvidia: &[NvidiaGpu]) -> Vec<BuildOption> {
    let mut out: Vec<BuildOption> = VARIANTS
        .iter()
        .filter(|v| v.target == target)
        .map(|v| BuildOption {
            value: v.id,
            variant: v,
            backend: v.backend,
            suits: v.suits(nvidia),
        })
        .collect();
    if let Some(v) = plain_variant(target).filter(|_| has_cpu_option(target)) {
        out.push(BuildOption {
            value: CPU,
            variant: v,
            backend: CPU,
            suits: true,
        });
    }
    out
}

/// The build for this machine, before any failure is known (what the lists
/// show; the install also reads the refusals: [`AudiocppRuntime::wanted`]).
/// Blocking the first time (the NVIDIA probe).
pub fn wanted_variant() -> Option<&'static Variant> {
    choose(
        &crate::llm::runtime::current_target(),
        crate::hardware::nvidia(),
        &|_| false,
    )
}

/// Size of the runtime for display before anything is installed: the
/// build for this machine (the Windows Vulkan one elsewhere).
pub fn runtime_bytes_estimate() -> u64 {
    wanted_variant()
        .or_else(|| VARIANTS.iter().find(|v| v.ran))
        .map_or(0, Variant::bytes)
}

pub fn server_bin() -> String {
    format!("audiocpp_server{}", std::env::consts::EXE_SUFFIX)
}

fn runtime_err(reason: String) -> EngineError {
    EngineError::RuntimeInstall {
        model: "audio.cpp",
        reason,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Installed {
    version: String,
    backend: String,
    source: String,
    bytes: u64,
    /// [`Variant::id`]; empty in a record written before variants (then
    /// read from `source`) and for a local build.
    #[serde(default)]
    variant: String,
    /// `hardware::graphics_key` of the machine it was chosen for.
    #[serde(default)]
    machine: String,
}

impl Installed {
    fn variant(&self) -> Option<&'static Variant> {
        VARIANTS.iter().find(|v| {
            if self.variant.is_empty() {
                v.archives.first().is_some_and(|a| a.url == self.source)
            } else {
                v.id == self.variant
            }
        })
    }
}

/// A build whose graphics backend found no device on a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Refusal {
    variant: String,
    machine: String,
}

/// The installed runtime folder.
#[derive(Debug, Clone)]
pub struct AudiocppRuntime {
    dir: PathBuf,
}

impl AudiocppRuntime {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn server_path(&self) -> PathBuf {
        self.dir.join(server_bin())
    }

    fn installed(&self) -> Option<Installed> {
        serde_json::from_slice(&std::fs::read(self.dir.join(MANIFEST)).ok()?).ok()
    }

    /// A runtime of the pinned release (or a local build) is installed and
    /// can run, whichever build it is. Blocking.
    pub fn is_installed(&self) -> bool {
        self.server_path().is_file()
            && self
                .installed()
                .is_some_and(|i| i.version == LOCAL || i.version == VERSION)
    }

    pub fn installed_bytes(&self) -> Option<u64> {
        self.installed().map(|i| i.bytes)
    }

    /// The backend of the installed build.
    pub fn backend(&self) -> Option<String> {
        self.installed().map(|i| i.backend)
    }

    /// The installed build of the release, if it is one (not a local build).
    pub fn variant(&self) -> Option<&'static Variant> {
        self.installed()
            .filter(|i| i.version == VERSION)
            .and_then(|i| i.variant())
    }

    /// The installed build is a local one (`CLONE_STUDIO_AUDIOCPP_BUILD`).
    fn is_local(&self) -> bool {
        self.installed().is_some_and(|i| i.version == LOCAL)
    }

    fn refusals_path(&self) -> Option<PathBuf> {
        Some(self.dir.parent()?.join(REFUSED))
    }

    fn refusals(&self) -> Vec<Refusal> {
        self.refusals_path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// The builds whose graphics backend found no device on `machine`.
    /// Blocking.
    pub fn refused_on(&self, machine: &str) -> Vec<String> {
        self.refusals()
            .into_iter()
            .filter(|r| r.machine == machine)
            .map(|r| r.variant)
            .collect()
    }

    /// `variant` failed to find its graphics device on `machine`.
    fn is_refused(&self, variant: &str, machine: &str) -> bool {
        self.refusals()
            .iter()
            .any(|r| r.variant == variant && r.machine == machine)
    }

    /// The build to have on a machine (`target`, `nvidia`, `machine` =
    /// `hardware::graphics_key`) for `choice`: [`resolve`] past the builds
    /// that failed there. Blocking.
    pub fn wanted_on(
        &self,
        target: &str,
        nvidia: &[NvidiaGpu],
        machine: &str,
        choice: BuildChoice,
    ) -> Option<Wanted> {
        let refused = self.refusals();
        resolve(
            target,
            nvidia,
            &|id| {
                refused
                    .iter()
                    .any(|r| r.variant == id && r.machine == machine)
            },
            choice,
        )
    }

    /// [`AudiocppRuntime::wanted_on`] this machine. Blocking (the NVIDIA
    /// probe the first time).
    pub fn wanted(&self, choice: BuildChoice) -> Option<Wanted> {
        self.wanted_on(
            &crate::llm::runtime::current_target(),
            crate::hardware::nvidia(),
            crate::hardware::graphics_key_here(),
            choice,
        )
    }

    /// Nothing to install: a local build, or the build `wanted` is in
    /// place with its backend, or no build exists for the platform and
    /// nothing can be done. Blocking.
    pub fn is_current(&self, wanted: Option<Wanted>) -> bool {
        if self.is_local() && self.is_installed() {
            return true;
        }
        match wanted {
            None => true,
            Some(w) => self.has_variant(w.variant) && self.backend().as_deref() == Some(w.backend),
        }
    }

    /// `variant`'s files are in place (whatever backend is recorded).
    fn has_variant(&self, variant: &Variant) -> bool {
        self.is_installed() && self.variant().is_some_and(|v| v.id == variant.id)
    }

    /// The installed build failed to find its graphics device on `machine`
    /// (its servers start on the processor there). Blocking.
    pub fn is_refused_on(&self, machine: &str) -> bool {
        self.variant()
            .is_some_and(|v| self.is_refused(v.id, machine))
    }

    /// Records `backend` as the one the installed build starts with: the
    /// same files serve the processor and the build's own backend, so
    /// switching between them downloads nothing. Blocking.
    fn set_backend(&self, backend: &str) -> Result<()> {
        let mut i = self
            .installed()
            .ok_or_else(|| runtime_err("no runtime is installed".into()))?;
        i.backend = backend.into();
        let path = self.dir.join(MANIFEST);
        let data =
            serde_json::to_vec_pretty(&i).map_err(|e| EngineError::Internal(e.to_string()))?;
        std::fs::write(&path, data).map_err(|e| EngineError::io(&path, e))
    }

    /// The backend to start the server with on `machine`: the build's own,
    /// or the CPU when that build's graphics backend found no device there.
    /// Blocking.
    pub fn start_backend_on(&self, machine: &str) -> Option<String> {
        let i = self.installed()?;
        let refused = i
            .variant()
            .is_some_and(|v| i.version == VERSION && self.is_refused(v.id, machine));
        Some(if refused { CPU.to_string() } else { i.backend })
    }

    /// Records that the installed build's graphics backend found no device
    /// on `machine`: its servers start on the CPU from now on, and the next
    /// [`AudiocppRuntime::wanted`] passes over it (a CUDA build gives way
    /// to the Vulkan one). Blocking. A local build is not recorded.
    pub fn refuse_installed_on(&self, machine: &str) -> Result<()> {
        let Some(v) = self.variant() else {
            return Ok(());
        };
        let Some(path) = self.refusals_path() else {
            return Ok(());
        };
        let mut all = self.refusals();
        if all
            .iter()
            .any(|r| r.variant == v.id && r.machine == machine)
        {
            return Ok(());
        }
        all.push(Refusal {
            variant: v.id.to_string(),
            machine: machine.to_string(),
        });
        let data =
            serde_json::to_vec_pretty(&all).map_err(|e| EngineError::Internal(e.to_string()))?;
        std::fs::write(&path, data).map_err(|e| EngineError::io(&path, e))
    }

    /// Installs [`AudiocppRuntime::wanted`] for `choice`: downloads its
    /// archives with `store` and extracts them together, or, when its files
    /// are already in place with another backend, records the backend
    /// alone. A failed or cancelled install leaves the previous runtime
    /// untouched. `progress(done, total, file)` counts every archive of the
    /// build.
    pub async fn install(
        &self,
        store: &ModelStore,
        choice: BuildChoice,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))?
            .to_path_buf();
        if let Some(build) = std::env::var_os(BUILD_DIR_VAR).filter(|v| !v.is_empty()) {
            return self
                .install_from_build(PathBuf::from(build), parent, progress)
                .await;
        }
        let me = self.clone();
        let (wanted, machine, in_place) = tokio::task::spawn_blocking(move || {
            let wanted = me.wanted(choice);
            let in_place = wanted.is_some_and(|w| me.has_variant(w.variant));
            (
                wanted,
                crate::hardware::graphics_key_here().to_string(),
                in_place,
            )
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        let wanted = wanted.ok_or_else(|| EngineError::RuntimeNotInBuild {
            model: "audio.cpp",
            detail: format!(
                "No release is pinned for this platform ({}): build audio.cpp and name its \
                 folder in {BUILD_DIR_VAR}",
                crate::llm::runtime::current_target()
            ),
        })?;
        if in_place {
            let me = self.clone();
            return tokio::task::spawn_blocking(move || me.set_backend(wanted.backend))
                .await
                .map_err(|e| EngineError::Internal(e.to_string()))?;
        }
        self.install_variant(wanted, &machine, store, progress, cancel)
            .await
    }

    async fn install_variant(
        &self,
        wanted: Wanted,
        machine: &str,
        store: &ModelStore,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<()> {
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| EngineError::Internal("runtime folder has no parent".into()))?
            .to_path_buf();
        let variant = wanted.variant;
        let total = variant.bytes();
        let mut before = 0u64;
        let mut archives = Vec::new();
        for asset in variant.archives {
            let path = parent.join(".downloads").join(asset.file_name);
            let cb =
                |p: DownloadProgress| progress(before + p.downloaded_bytes, total, asset.file_name);
            store
                .ensure_url(
                    asset.url,
                    asset.file_name,
                    asset.size,
                    Some(asset.sha256),
                    &path,
                    &cb,
                    cancel,
                )
                .await?;
            before += asset.size;
            archives.push(path);
        }
        let staging = parent.join(".audiocpp.staging");
        let (a, s) = (archives.clone(), staging.clone());
        let result = async {
            let bytes = tokio::task::spawn_blocking(move || -> Result<u64> {
                match std::fs::remove_dir_all(&s) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(EngineError::io(&s, e)),
                }
                std::fs::create_dir_all(&s).map_err(|e| EngineError::io(&s, e))?;
                let mut bytes = 0;
                for archive in &a {
                    let f =
                        std::fs::File::open(archive).map_err(|e| EngineError::io(archive, e))?;
                    bytes += if archive.to_string_lossy().ends_with(".tar.gz") {
                        extract_tar_gz(f, &s)?
                    } else {
                        extract(f, &s)?
                    };
                }
                Ok(bytes)
            })
            .await
            .map_err(|e| EngineError::Internal(e.to_string()))??;
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            if !staging.join(server_bin()).is_file() {
                return Err(runtime_err(format!("the release has no {}", server_bin())));
            }
            let data = serde_json::to_vec_pretty(&Installed {
                version: VERSION.into(),
                backend: wanted.backend.into(),
                source: variant.archives.first().map_or("", |a| a.url).into(),
                bytes,
                variant: variant.id.into(),
                machine: machine.into(),
            })
            .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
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
        // The archives are only needed once.
        for a in &archives {
            let _ = tokio::fs::remove_file(a).await;
        }
        result
    }
}

impl AudiocppRuntime {
    /// Copies the kept files of a local build folder (see [`BUILD_DIR_VAR`]).
    async fn install_from_build(
        &self,
        build: PathBuf,
        parent: PathBuf,
        progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
    ) -> Result<()> {
        let staging = parent.join(".audiocpp.staging");
        let (b, s) = (build.clone(), staging.clone());
        let copied = tokio::task::spawn_blocking(move || -> Result<u64> {
            match std::fs::remove_dir_all(&s) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(EngineError::io(&s, e)),
            }
            let mut total = 0u64;
            for sub in ["", SPECS_DIR] {
                let from = b.join(sub);
                let Ok(list) = std::fs::read_dir(&from) else {
                    continue;
                };
                for e in list.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let rel = if sub.is_empty() {
                        name
                    } else {
                        format!("{sub}/{name}")
                    };
                    let (Some(rel), true) = (kept(&rel), e.path().is_file()) else {
                        continue;
                    };
                    let dest = s.join(&rel);
                    if let Some(p) = dest.parent() {
                        std::fs::create_dir_all(p).map_err(|e| EngineError::io(p, e))?;
                    }
                    total +=
                        std::fs::copy(e.path(), &dest).map_err(|e| EngineError::io(&dest, e))?;
                }
            }
            Ok(total)
        })
        .await
        .map_err(|e| EngineError::Internal(e.to_string()))?;
        let result = async {
            let bytes = copied?;
            if !staging.join(server_bin()).is_file() {
                return Err(runtime_err(format!(
                    "{BUILD_DIR_VAR} ({}) holds no {}",
                    build.display(),
                    server_bin()
                )));
            }
            progress(bytes, bytes, "");
            let backend = std::env::var(BUILD_BACKEND_VAR)
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| {
                    if cfg!(target_os = "macos") {
                        "metal"
                    } else {
                        "vulkan"
                    }
                    .into()
                });
            let data = serde_json::to_vec_pretty(&Installed {
                version: LOCAL.into(),
                backend,
                source: build.display().to_string(),
                bytes,
                variant: String::new(),
                machine: String::new(),
            })
            .map_err(|e| EngineError::Internal(e.to_string()))?;
            crate::pyenv::write_atomic(&staging.join(MANIFEST), &data).await?;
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

/// Where an archive entry goes, if it is kept: the server, the libraries
/// and the licence at the root, the model descriptions one folder down.
/// The other tools, the scripts and everything else are skipped unread.
fn kept(name: &str) -> Option<PathBuf> {
    let plain = |s: &str| {
        !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':']) && !s.contains('\0')
    };
    match name.split_once('/') {
        None if plain(name) => {
            let lib = name.ends_with(".dll")
                || name.ends_with(".dylib")
                || name.ends_with(".so")
                || name.contains(".so.");
            (name == server_bin() || name == "LICENSE" || lib).then(|| PathBuf::from(name))
        }
        Some((SPECS_DIR, file)) if plain(file) && file.ends_with(".json") => {
            Some(Path::new(SPECS_DIR).join(file))
        }
        _ => None,
    }
}

/// Extracts the kept entries into `staging` and returns their total size
/// (the shared extractor's refusals; names are matched whole by [`kept`]).
fn extract(reader: impl std::io::Read + std::io::Seek, staging: &Path) -> Result<u64> {
    crate::zonos::runtime::extract_zip(reader, staging, "audio.cpp", &kept, &|rel| {
        rel.as_os_str() == server_bin().as_str()
    })
}

/// The same for the macOS and Linux archives (`.tar.gz`, every name under
/// `./`): only regular files whose name [`kept`] matches whole are written,
/// so a link, a device or a path leaving `staging` is never created; the
/// server is made executable. A name twice is refused.
fn extract_tar_gz(reader: impl std::io::Read, staging: &Path) -> Result<u64> {
    let bad = |what: String| runtime_err(format!("unsafe archive: {what}"));
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(std::io::BufReader::new(
        reader,
    )));
    let entries = archive
        .entries()
        .map_err(|e| runtime_err(format!("unreadable archive: {e}")))?;
    let mut seen = std::collections::HashSet::new();
    let mut total = 0u64;
    for entry in entries {
        let mut entry = entry.map_err(|e| runtime_err(format!("unreadable archive: {e}")))?;
        let raw = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let name = raw.strip_prefix("./").unwrap_or(&raw);
        let Some(rel) = kept(name) else {
            continue;
        };
        if entry.header().entry_type() != tar::EntryType::Regular {
            return Err(bad(format!("{name} is not a plain file")));
        }
        if !seen.insert(rel.clone()) {
            return Err(bad(format!("{name} twice")));
        }
        let dest = staging.join(&rel);
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| EngineError::io(p, e))?;
        }
        let mut out = std::fs::File::create(&dest).map_err(|e| EngineError::io(&dest, e))?;
        total += std::io::copy(&mut entry, &mut out).map_err(|e| EngineError::io(&dest, e))?;
        #[cfg(unix)]
        if rel.as_os_str() == server_bin().as_str() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                .map_err(|e| EngineError::io(&dest, e))?;
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_the_server_its_libraries_and_the_model_descriptions_are_kept() {
        assert_eq!(kept(&server_bin()), Some(PathBuf::from(server_bin())));
        assert_eq!(
            kept("ggml-vulkan.dll"),
            Some(PathBuf::from("ggml-vulkan.dll"))
        );
        assert_eq!(kept("LICENSE"), Some(PathBuf::from("LICENSE")));
        assert_eq!(
            kept("model_specs/voxtral_tts.json"),
            Some(Path::new("model_specs").join("voxtral_tts.json"))
        );
        for skipped in [
            "audiocpp_cli.exe",
            "tools/model_manager_v2.py",
            "model_specs/../evil.json",
            "model_specs/a/b.json",
            "../ggml.dll",
            "/ggml.dll",
            "c:ggml.dll",
            "model_specs\\x.json",
        ] {
            assert_eq!(kept(skipped), None, "{skipped}");
        }
    }

    #[test]
    fn an_archive_is_extracted_to_the_kept_files_only() {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            for (name, body) in [
                (server_bin(), "server"),
                ("ggml.dll".to_string(), "lib"),
                ("model_specs/m.json".to_string(), "{}"),
                ("tools/x.py".to_string(), "print()"),
                ("../out.dll".to_string(), "no"),
            ] {
                w.start_file(name, o).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let staging = dir.path().join("s");
        std::fs::create_dir_all(&staging).unwrap();
        let total = extract(buf, &staging).unwrap();
        assert_eq!(total, 6 + 3 + 2);
        assert!(staging.join(server_bin()).is_file());
        assert!(staging.join("model_specs").join("m.json").is_file());
        assert!(!staging.join("tools").exists());
        assert!(!dir.path().join("out.dll").exists());
    }

    #[test]
    fn every_archive_is_pinned_and_every_platform_ends_on_a_build_without_needs() {
        let mut ids = std::collections::HashSet::new();
        for v in VARIANTS {
            assert!(ids.insert(v.id), "{}", v.id);
            assert!(!v.archives.is_empty());
            for a in v.archives {
                assert!(a.url.starts_with(&format!(
                    "https://github.com/0xShug0/audio.cpp/releases/download/{VERSION}/"
                )));
                assert!(a.url.ends_with(a.file_name) && a.file_name.contains(VERSION));
                assert_eq!(a.sha256.len(), 64);
                assert!(a.size > 0);
            }
            assert!(["cuda", "vulkan", "metal", CPU].contains(&v.backend));
            assert_eq!(v.needs.is_some(), v.backend == "cuda", "{}", v.id);
        }
        for t in [
            "windows-x86_64",
            "linux-x86_64",
            "macos-aarch64",
            "macos-x86_64",
        ] {
            let last = VARIANTS.iter().rfind(|v| v.target == t).unwrap();
            assert!(last.needs.is_none(), "{t}");
        }
        // Only the build run on the Windows machine is marked as run.
        let ran: Vec<_> = VARIANTS.iter().filter(|v| v.ran).map(|v| v.id).collect();
        assert_eq!(ran, ["windows-x64-vulkan-portable"]);
    }

    fn gpu(driver: &str, compute: (u32, u32)) -> NvidiaGpu {
        NvidiaGpu {
            name: "Test adapter".into(),
            driver: driver.into(),
            compute,
        }
    }

    fn pick(target: &str, nvidia: &[NvidiaGpu]) -> Option<&'static str> {
        choose(target, nvidia, &|_| false).map(|v| v.id)
    }

    #[test]
    fn the_build_follows_the_platform_and_the_nvidia_driver() {
        let w = "windows-x86_64";
        // No NVIDIA adapter (AMD, Intel, none), or no nvidia-smi: Vulkan.
        assert_eq!(pick(w, &[]), Some("windows-x64-vulkan-portable"));
        // A recent driver and a Turing or newer adapter: CUDA 13.3.
        assert_eq!(
            pick(w, &[gpu("581.57", (8, 6))]),
            Some("windows-x64-cuda13.3")
        );
        assert_eq!(
            pick(w, &[gpu("580.88", (7, 5))]),
            Some("windows-x64-cuda13.3")
        );
        // A driver older than R580, or an adapter older than Turing: Vulkan.
        assert_eq!(
            pick(w, &[gpu("572.16", (8, 9))]),
            Some("windows-x64-vulkan-portable")
        );
        assert_eq!(
            pick(w, &[gpu("581.57", (7, 0))]),
            Some("windows-x64-vulkan-portable")
        );
        assert_eq!(
            pick(w, &[gpu("581.57", (6, 1))]),
            Some("windows-x64-vulkan-portable")
        );
        // Two adapters: one that suits is enough.
        assert_eq!(
            pick(w, &[gpu("581.57", (6, 1)), gpu("581.57", (8, 9))]),
            Some("windows-x64-cuda13.3")
        );
        let l = "linux-x86_64";
        assert_eq!(pick(l, &[]), Some("ubuntu-x64-vulkan-portable"));
        assert_eq!(
            pick(l, &[gpu("570.124.06", (8, 9))]),
            Some("ubuntu-x64-cuda12.8")
        );
        assert_eq!(
            pick(l, &[gpu("550.54.14", (8, 9))]),
            Some("ubuntu-x64-vulkan-portable")
        );
        // macOS: Metal on Apple silicon, the processor on an Intel Mac.
        assert_eq!(pick("macos-aarch64", &[]), Some("macos-arm64-metal"));
        let intel = choose("macos-x86_64", &[], &|_| false).unwrap();
        assert_eq!(intel.backend, CPU);
        // No build for the platform.
        assert_eq!(pick("linux-aarch64", &[]), None);
    }

    #[test]
    fn a_build_that_failed_gives_way_and_the_last_one_stays() {
        let g = [gpu("581.57", (8, 6))];
        let v = choose("windows-x86_64", &g, &|id| id == "windows-x64-cuda13.3").unwrap();
        assert_eq!(v.id, "windows-x64-vulkan-portable");
        // Every build refused: the last one, whose start falls back to the CPU.
        let v = choose("windows-x86_64", &g, &|_| true).unwrap();
        assert_eq!(v.id, "windows-x64-vulkan-portable");
    }

    #[test]
    fn nvidia_smi_lines_are_read_and_bad_ones_skipped() {
        let out = "NVIDIA GeForce RTX 3080, 581.57, 8.6\r\n\
                   Quadro, the old one, 470.42.01, 6.1\n\
                   Field \"compute_cap\" is not a valid field to query.\n";
        let g = crate::hardware::parse_nvidia_smi(out);
        assert_eq!(g.len(), 2);
        assert_eq!(
            g[0],
            gpu("581.57", (8, 6)).with_name("NVIDIA GeForce RTX 3080")
        );
        assert_eq!(
            (g[1].name.as_str(), g[1].driver_major()),
            ("Quadro, the old one", Some(470))
        );
        assert!(crate::hardware::parse_nvidia_smi("").is_empty());
    }

    impl NvidiaGpu {
        fn with_name(mut self, n: &str) -> Self {
            self.name = n.into();
            self
        }
    }

    fn record(dir: &Path, i: &Installed) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(server_bin()), b"").unwrap();
        std::fs::write(dir.join(MANIFEST), serde_json::to_vec(i).unwrap()).unwrap();
    }

    fn installed(v: &Variant, machine: &str) -> Installed {
        Installed {
            version: VERSION.into(),
            backend: v.backend.into(),
            source: v.archives[0].url.into(),
            bytes: 1,
            variant: v.id.into(),
            machine: machine.into(),
        }
    }

    fn variant(id: &str) -> &'static Variant {
        VARIANTS.iter().find(|v| v.id == id).unwrap()
    }

    const A: BuildChoice = BuildChoice::Auto;

    #[test]
    fn the_runtime_is_replaced_when_the_machine_wants_another_build() {
        let tmp = tempfile::tempdir().unwrap();
        let rt = AudiocppRuntime::new(tmp.path().join("runtimes").join("audiocpp"));
        let w = "windows-x86_64";
        let vulkan = variant("windows-x64-vulkan-portable");
        // Nothing installed.
        assert!(!rt.is_current(rt.wanted_on(w, &[], "amd", A)));
        record(rt.dir(), &installed(vulkan, "amd"));
        assert!(rt.is_installed());
        assert_eq!(rt.variant().map(|v| v.id), Some(vulkan.id));
        assert!(rt.is_current(rt.wanted_on(w, &[], "amd", A)));
        // The card changed for an NVIDIA one with a recent driver.
        let nv = [gpu("581.57", (8, 9))];
        let want = rt.wanted_on(w, &nv, "nvidia", A).unwrap();
        assert_eq!(want.variant.id, "windows-x64-cuda13.3");
        assert!(!want.forced);
        assert!(!rt.is_current(Some(want)));
        // A record written before variants is read from its source.
        let mut old = installed(vulkan, "");
        old.variant.clear();
        record(rt.dir(), &old);
        assert_eq!(rt.variant().map(|v| v.id), Some(vulkan.id));
        assert!(rt.is_current(rt.wanted_on(w, &[], "amd", A)));
        // Another release's record is not installed.
        let mut other = installed(vulkan, "amd");
        other.version = "v0.9.6".into();
        record(rt.dir(), &other);
        let want = rt.wanted_on(w, &[], "amd", A);
        assert!(!rt.is_installed() && !rt.is_current(want));
    }

    #[test]
    fn a_build_without_its_device_starts_on_the_cpu_and_cuda_gives_way() {
        let tmp = tempfile::tempdir().unwrap();
        let rt = AudiocppRuntime::new(tmp.path().join("runtimes").join("audiocpp"));
        let cuda = variant("windows-x64-cuda13.3");
        let nv = [gpu("581.57", (8, 9))];
        record(rt.dir(), &installed(cuda, "m1"));
        assert_eq!(rt.start_backend_on("m1").as_deref(), Some("cuda"));
        assert!(!rt.is_refused_on("m1"));
        rt.refuse_installed_on("m1").unwrap();
        rt.refuse_installed_on("m1").unwrap();
        assert_eq!(rt.refusals().len(), 1);
        assert!(rt.is_refused_on("m1") && !rt.is_refused_on("m2"));
        assert_eq!(rt.start_backend_on("m1").as_deref(), Some(CPU));
        let want = rt.wanted_on("windows-x86_64", &nv, "m1", A).unwrap();
        assert_eq!(want.variant.id, "windows-x64-vulkan-portable");
        assert!(!rt.is_current(Some(want)));
        // The refusal outlives a reinstall (it sits beside the folder).
        record(rt.dir(), &installed(want.variant, "m1"));
        assert_eq!(
            rt.wanted_on("windows-x86_64", &nv, "m1", A)
                .map(|w| w.variant.id),
            Some(want.variant.id)
        );
        // Another machine (another card or driver) tries CUDA again.
        assert_eq!(
            rt.wanted_on("windows-x86_64", &nv, "m2", A)
                .map(|w| w.variant.id),
            Some(cuda.id)
        );
        assert_eq!(rt.start_backend_on("m2").as_deref(), Some("vulkan"));
    }

    #[test]
    fn a_stored_choice_names_a_build_of_this_platform_or_is_automatic() {
        let w = "windows-x86_64";
        assert_eq!(BuildChoice::parse(None, w), (A, true));
        assert_eq!(BuildChoice::parse(Some(AUTO), w), (A, true));
        let (c, known) = BuildChoice::parse(Some("windows-x64-cuda13.3"), w);
        assert!(known);
        assert_eq!(c, BuildChoice::Variant(variant("windows-x64-cuda13.3")));
        assert_eq!(c.value(), "windows-x64-cuda13.3");
        assert_eq!(BuildChoice::parse(Some(CPU), w), (BuildChoice::Cpu, true));
        // A build of another platform, or of a release no longer pinned:
        // automatic, said to be unknown.
        assert_eq!(
            BuildChoice::parse(Some("ubuntu-x64-cuda12.8"), w),
            (A, false)
        );
        assert_eq!(
            BuildChoice::parse(Some("windows-x64-cuda12.4"), w),
            (A, false)
        );
        // On an Intel Mac the only build already runs on the processor.
        assert_eq!(BuildChoice::parse(Some(CPU), "macos-x86_64"), (A, false));
    }

    #[test]
    fn a_forced_build_wins_over_detection_and_keeps_its_refusal() {
        let w = "windows-x86_64";
        let none = |_: &str| false;
        let cuda = variant("windows-x64-cuda13.3");
        let vulkan = variant("windows-x64-vulkan-portable");
        // CUDA forced on a machine without NVIDIA: installed all the same.
        let want = resolve(w, &[], &none, BuildChoice::Variant(cuda)).unwrap();
        assert_eq!(
            (want.variant.id, want.backend, want.forced),
            (cuda.id, "cuda", true)
        );
        // Vulkan forced where CUDA would be chosen.
        let nv = [gpu("581.57", (8, 9))];
        let want = resolve(w, &nv, &none, BuildChoice::Variant(vulkan)).unwrap();
        assert_eq!(want.variant.id, vulkan.id);
        // A refused build forced stays chosen; automatic passes over it.
        let refused = |id: &str| id == cuda.id;
        let want = resolve(w, &nv, &refused, BuildChoice::Variant(cuda)).unwrap();
        assert_eq!(want.variant.id, cuda.id);
        assert_eq!(resolve(w, &nv, &refused, A).unwrap().variant.id, vulkan.id);
        // Processor only: the plain build on the CPU backend.
        let want = resolve(w, &nv, &none, BuildChoice::Cpu).unwrap();
        assert_eq!((want.variant.id, want.backend), (vulkan.id, CPU));
        // A build of another platform is not forced there.
        let ubuntu = variant("ubuntu-x64-vulkan-portable");
        let want = resolve(w, &[], &none, BuildChoice::Variant(ubuntu)).unwrap();
        assert_eq!((want.variant.id, want.forced), (vulkan.id, false));
    }

    #[test]
    fn the_options_are_the_platforms_builds_then_the_processor() {
        let nv = [gpu("581.57", (8, 9))];
        let o = build_options("windows-x86_64", &[]);
        let values: Vec<_> = o.iter().map(|o| o.value).collect();
        assert_eq!(
            values,
            ["windows-x64-cuda13.3", "windows-x64-vulkan-portable", CPU]
        );
        assert!(!o[0].suits && o[1].suits && o[2].suits);
        assert!(build_options("windows-x86_64", &nv)[0].suits);
        let mac: Vec<_> = build_options("macos-x86_64", &[])
            .iter()
            .map(|o| o.value)
            .collect();
        assert_eq!(mac, ["macos-x64-metal"]);
        assert!(build_options("linux-aarch64", &[]).is_empty());
    }

    #[test]
    fn switching_to_the_processor_and_back_is_a_record_of_the_same_files() {
        let tmp = tempfile::tempdir().unwrap();
        let rt = AudiocppRuntime::new(tmp.path().join("runtimes").join("audiocpp"));
        let w = "windows-x86_64";
        let vulkan = variant("windows-x64-vulkan-portable");
        record(rt.dir(), &installed(vulkan, "amd"));
        let cpu = rt.wanted_on(w, &[], "amd", BuildChoice::Cpu).unwrap();
        assert!(rt.has_variant(cpu.variant) && !rt.is_current(Some(cpu)));
        rt.set_backend(CPU).unwrap();
        assert!(rt.is_current(Some(cpu)));
        assert_eq!(rt.start_backend_on("amd").as_deref(), Some(CPU));
        assert!(!rt.is_current(rt.wanted_on(w, &[], "amd", A)));
        rt.set_backend("vulkan").unwrap();
        assert!(rt.is_current(rt.wanted_on(w, &[], "amd", A)));
    }

    #[test]
    fn a_tar_archive_is_extracted_to_the_kept_plain_files_only() {
        let mut raw = Vec::new();
        {
            let gz = flate2::write::GzEncoder::new(&mut raw, flate2::Compression::fast());
            let mut t = tar::Builder::new(gz);
            let mut add = |name: &str, body: &[u8], kind: tar::EntryType| {
                let mut h = tar::Header::new_gnu();
                h.set_entry_type(kind);
                h.set_size(body.len() as u64);
                h.set_mode(0o644);
                t.append_data(&mut h, name, body).unwrap();
            };
            add("./", b"", tar::EntryType::Directory);
            add(
                &format!("./{}", server_bin()),
                b"server",
                tar::EntryType::Regular,
            );
            add("./libggml-base.so.0", b"lib", tar::EntryType::Regular);
            add("./model_specs/m.json", b"{}", tar::EntryType::Regular);
            add("./tools/x.py", b"print()", tar::EntryType::Regular);
            add("./audiocpp_cli", b"cli", tar::EntryType::Regular);
            t.into_inner().unwrap().finish().unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        let total = extract_tar_gz(raw.as_slice(), dir.path()).unwrap();
        assert_eq!(total, 6 + 3 + 2);
        assert!(dir.path().join(server_bin()).is_file());
        assert!(dir.path().join("libggml-base.so.0").is_file());
        assert!(dir.path().join("model_specs").join("m.json").is_file());
        assert!(!dir.path().join("tools").exists() && !dir.path().join("audiocpp_cli").exists());

        // A kept name that is a link is refused.
        let mut raw = Vec::new();
        {
            let gz = flate2::write::GzEncoder::new(&mut raw, flate2::Compression::fast());
            let mut t = tar::Builder::new(gz);
            let mut h = tar::Header::new_gnu();
            h.set_entry_type(tar::EntryType::Symlink);
            h.set_size(0);
            t.append_link(&mut h, "./libggml.so", "/etc/passwd")
                .unwrap();
            t.into_inner().unwrap().finish().unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(extract_tar_gz(raw.as_slice(), dir.path()).is_err());
    }

    /// Downloads and installs the build this machine wants into a fresh
    /// data root, then lists the server's devices from it. Network; the
    /// root is `CLONE_STUDIO_AUDIOCPP_SMOKE_ROOT` (a folder created inside
    /// it, removed after) or the system's temporary folder:
    /// `cargo test -p cs-engine --lib audiocpp::tests::installs_this_machines_build -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn installs_this_machines_build() {
        let base = std::env::var_os("CLONE_STUDIO_AUDIOCPP_SMOKE_ROOT")
            .map_or_else(std::env::temp_dir, PathBuf::from);
        let tmp = tempfile::tempdir_in(base).unwrap();
        let rt = AudiocppRuntime::new(tmp.path().join("runtimes").join("audiocpp"));
        let r2 = rt.clone();
        let wanted = tokio::task::spawn_blocking(move || r2.wanted(BuildChoice::Auto))
            .await
            .unwrap()
            .expect("a build for this platform");
        println!("nvidia: {:?}", crate::hardware::nvidia());
        println!(
            "wanted: {} ({}, {} bytes)",
            wanted.variant.id,
            wanted.backend,
            wanted.variant.bytes()
        );
        let store = ModelStore::new(tmp.path().join("models"));
        rt.install(
            &store,
            BuildChoice::Auto,
            &|_, _, _| {},
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(rt.is_installed() && rt.is_current(Some(wanted)));
        assert_eq!(rt.variant().map(|v| v.id), Some(wanted.variant.id));
        let out = std::process::Command::new(rt.server_path())
            .arg("--list-devices")
            .current_dir(rt.dir())
            .output()
            .unwrap();
        println!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        println!("installed: {} bytes", rt.installed_bytes().unwrap_or(0));
    }
}
