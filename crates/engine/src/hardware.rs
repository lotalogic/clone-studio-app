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

//! What this machine can run: its memory and graphics adapter, the models
//! that suit it, and a fingerprint that tells when the hardware changed.
//!
//! Rules from declared and measured figures only (each model's memory need,
//! the adapter's dedicated memory); no speed or quality claim.

use crate::llm::gpu::{CONTEXT_OVERHEAD_GEMMA4, MARGIN};
use crate::llm::memory::{self, MemoryFit};
use crate::llm::registry::{LLM_MODELS, LlmModel, default_llm_model};
use serde::Serialize;

/// Dedicated memory the voice and speech-to-text models hold on the same
/// adapter next to the language model (measured on Vulkan: ZONOS3-Mini 1.3 GB,
/// Qwen3-ASR 0.85 GB), rounded up.
pub const COMPANIONS_ON_GPU: u64 = 2_200_000_000;

/// Minimum total system memory before two different voice models may stay
/// loaded side-by-side (a 16 GiB machine already shares RAM with the OS,
/// webviews, speech-to-text, speaker verification, and an optional local LLM).
pub const TWO_TTS_MIN_RAM_BYTES: u64 = 24 * (1 << 30);

/// System + companion headroom reserved alongside two resident voice models.
pub const TWO_TTS_HEADROOM_BYTES: u64 = 16 * (1 << 30);

/// Dedicated GPU VRAM headroom when a discrete adapter hosts two voice models.
pub const TWO_TTS_GPU_HEADROOM_BYTES: u64 = 4 * (1 << 30);

/// Conservative fallback when a voice model's memory need is `Unknown`.
const UNKNOWN_TTS_BYTES: u64 = 4 * (1 << 30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gpu {
    /// As the display driver names it.
    pub name: String,
    pub memory_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    pub total_memory_bytes: Option<u64>,
    /// A discrete adapter with its own memory. `None`: unknown, or memory
    /// shared with the system (then `total_memory_bytes` is the only bound).
    pub gpu: Option<Gpu>,
}

impl Hardware {
    pub fn probe() -> Self {
        Self {
            total_memory_bytes: memory::total_bytes(),
            gpu: crate::llm::gpu::adapter().map(|(name, memory_bytes)| Gpu { name, memory_bytes }),
        }
    }

    /// Stable across launches on the same hardware: the adapter's name and
    /// size, the system memory in whole GiB (a firmware update can move the
    /// byte count).
    pub fn fingerprint(&self) -> String {
        let gib = |b: u64| (b + (1 << 29)) >> 30;
        format!(
            "ram={};gpu={};vram={}",
            self.total_memory_bytes.map_or(0, gib),
            self.gpu.as_ref().map_or("", |g| g.name.as_str()),
            self.gpu.as_ref().map_or(0, |g| gib(g.memory_bytes)),
        )
    }

    /// A model needing `bytes` of system memory can load at all here.
    pub fn holds(&self, bytes: u64) -> bool {
        self.total_memory_bytes.is_none_or(|t| bytes <= t)
    }

    /// Whether this machine has enough memory to keep two different voice
    /// models (`a` and `b`) loaded simultaneously without thrashing.
    ///
    /// Always `true` when `a == b`. For two distinct models, requires at least
    /// [`TWO_TTS_MIN_RAM_BYTES`] of system memory, enough RAM for both models'
    /// declared `planning_bytes` plus [`TWO_TTS_HEADROOM_BYTES`], and (when a
    /// discrete GPU is present) enough VRAM for both models plus
    /// [`TWO_TTS_GPU_HEADROOM_BYTES`].
    pub fn can_coexist_tts(&self, a: crate::ModelId, b: crate::ModelId) -> bool {
        if a == b {
            return true;
        }
        let Some(total) = self.total_memory_bytes else {
            return false;
        };
        if total < TWO_TTS_MIN_RAM_BYTES {
            return false;
        }
        let need_a = a.memory().planning_bytes().unwrap_or(UNKNOWN_TTS_BYTES);
        let need_b = b.memory().planning_bytes().unwrap_or(UNKNOWN_TTS_BYTES);
        let both = need_a.saturating_add(need_b);
        if both.saturating_add(TWO_TTS_HEADROOM_BYTES) > total {
            return false;
        }
        if let Some(gpu) = &self.gpu
            && both.saturating_add(TWO_TTS_GPU_HEADROOM_BYTES) > gpu.memory_bytes
        {
            return false;
        }
        true
    }
}

/// An NVIDIA adapter as its driver's own tool reports it: what decides
/// whether a CUDA build of a native runtime can run here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NvidiaGpu {
    pub name: String,
    /// The driver's version as `nvidia-smi` prints it (`581.57`,
    /// `570.124.06`).
    pub driver: String,
    /// The adapter's compute capability (major, minor).
    pub compute: (u32, u32),
}

/// What a CUDA build needs of the machine: the driver branch its toolkit
/// runs on and the oldest architecture it carries kernels for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CudaFloor {
    pub driver_major: u32,
    pub compute: (u32, u32),
}

impl NvidiaGpu {
    /// The driver's major version (`581` of `581.57`).
    pub fn driver_major(&self) -> Option<u32> {
        self.driver.split('.').next()?.trim().parse().ok()
    }

    pub fn meets(&self, floor: &CudaFloor) -> bool {
        self.driver_major().is_some_and(|d| d >= floor.driver_major)
            && self.compute >= floor.compute
    }
}

/// The adapters of `nvidia-smi --query-gpu=name,driver_version,compute_cap
/// --format=csv,noheader`, one per line. A line it cannot read is skipped
/// (an old driver refuses the `compute_cap` field: no line, no CUDA).
pub fn parse_nvidia_smi(out: &str) -> Vec<NvidiaGpu> {
    out.lines()
        .filter_map(|l| {
            let mut f = l.rsplitn(3, ',').map(str::trim);
            let (cap, driver, name) = (f.next()?, f.next()?, f.next()?);
            let (major, minor) = cap.split_once('.')?;
            let gpu = NvidiaGpu {
                name: name.to_string(),
                driver: driver.to_string(),
                compute: (major.parse().ok()?, minor.parse().ok()?),
            };
            (!gpu.name.is_empty() && gpu.driver_major().is_some()).then_some(gpu)
        })
        .collect()
}

/// This machine's NVIDIA adapters, read once per process (blocking the
/// first time: `nvidia-smi` runs, at most [`SMI_TIMEOUT`]). Empty without an
/// NVIDIA driver, on macOS, or when the tool fails.
pub fn nvidia() -> &'static [NvidiaGpu] {
    static GPUS: std::sync::LazyLock<Vec<NvidiaGpu>> = std::sync::LazyLock::new(|| {
        let gpus = run_nvidia_smi().map_or_else(Vec::new, |o| parse_nvidia_smi(&o));
        log::info!(
            "hardware: NVIDIA adapters: {}",
            if gpus.is_empty() {
                "none".to_string()
            } else {
                gpus.iter()
                    .map(|g| {
                        format!(
                            "{} (driver {}, compute {}.{})",
                            g.name, g.driver, g.compute.0, g.compute.1
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        );
        gpus
    });
    &GPUS
}

/// Longest wait for `nvidia-smi`: it answers in well under a second on a
/// working driver, and a hung driver must not hold the caller.
const SMI_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Where the driver installs its tool. An absolute path, never a name
/// looked up on `PATH`: nothing planted earlier on it runs.
fn nvidia_smi_paths() -> Vec<std::path::PathBuf> {
    if cfg!(windows) {
        let system = std::env::var_os("SystemRoot")
            .map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from);
        let mut v = vec![system.join("System32").join("nvidia-smi.exe")];
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            v.push(
                std::path::PathBuf::from(pf)
                    .join("NVIDIA Corporation")
                    .join("NVSMI")
                    .join("nvidia-smi.exe"),
            );
        }
        v
    } else if cfg!(target_os = "linux") {
        vec![
            "/usr/bin/nvidia-smi".into(),
            "/usr/local/bin/nvidia-smi".into(),
        ]
    } else {
        Vec::new()
    }
}

fn run_nvidia_smi() -> Option<String> {
    let program = nvidia_smi_paths().into_iter().find(|p| p.is_file())?;
    let mut cmd = std::process::Command::new(program);
    cmd.args([
        "--query-gpu=name,driver_version,compute_cap",
        "--format=csv,noheader",
    ])
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    // Read on a thread so a full pipe cannot hold the wait below.
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut s)
            .ok()
            .map(|_| s)
    });
    let deadline = std::time::Instant::now() + SMI_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().ok().flatten();
    status.filter(|s| s.success()).and(out)
}

/// What tells one machine's graphics from another for a runtime's choice:
/// the [`Hardware::fingerprint`] and the NVIDIA driver's version (a driver
/// update can make a CUDA build usable again).
pub fn graphics_key(hw: &Hardware, nvidia: &[NvidiaGpu]) -> String {
    let drivers: Vec<&str> = nvidia.iter().map(|g| g.driver.as_str()).collect();
    format!("{};nvidia={}", hw.fingerprint(), drivers.join(","))
}

/// [`graphics_key`] of this machine, read once per process.
pub fn graphics_key_here() -> &'static str {
    static KEY: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| graphics_key(&Hardware::probe(), nvidia()));
    &KEY
}

/// A model does not fit this computer: what it needs and what the machine
/// has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TooLarge {
    pub need_bytes: u64,
    pub available_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// The rule of every model list: a model is too large when its need exceeds
/// the machine's total memory, or when the fit rule refuses it against the
/// memory available now. `None` when it fits or when its need is unknown.
pub fn too_large(
    need: Option<u64>,
    available: Option<u64>,
    total: Option<u64>,
) -> Option<TooLarge> {
    let need = need?;
    let over =
        total.is_some_and(|t| need > t) || memory::judge(need, available) == MemoryFit::DoesNotFit;
    over.then_some(TooLarge {
        need_bytes: need,
        available_bytes: available,
        total_bytes: total,
    })
}

/// [`too_large`] against this machine now.
pub fn too_large_here(need: Option<u64>) -> Option<TooLarge> {
    too_large(need, memory::available_bytes(), memory::total_bytes())
}

/// Whether a language model runs wholly on the adapter beside the voice and
/// speech-to-text models; `None` without a discrete adapter.
fn on_gpu(m: &LlmModel, hw: &Hardware) -> Option<bool> {
    let gpu = hw.gpu.as_ref()?;
    Some(m.file.size + CONTEXT_OVERHEAD_GEMMA4 + MARGIN + COMPANIONS_ON_GPU <= gpu.memory_bytes)
}

/// The local language model that suits this machine: the default when it
/// fits system memory with headroom and, on a discrete adapter, runs wholly
/// on it beside the other models; else the registry's next that does; else
/// the one needing the least memory (layers spilled to the CPU cost the
/// least with it).
pub fn recommended_llm(hw: &Hardware) -> &'static LlmModel {
    let default = default_llm_model();
    let ordered = std::iter::once(default).chain(LLM_MODELS.iter().filter(|m| m.id != default.id));
    let fits = |m: &&LlmModel| {
        memory::judge(m.approx_memory_bytes, hw.total_memory_bytes) == MemoryFit::Fits
            && on_gpu(m, hw).unwrap_or(true)
    };
    ordered.clone().find(fits).unwrap_or_else(|| {
        ordered
            .min_by_key(|m| m.approx_memory_bytes)
            .unwrap_or(default)
    })
}

/// How a voice model would run on a machine: what its catalogue entry
/// declares (`[hardware]`) against the runtime its engine kind has for the
/// platform and the graphics adapter found. A fact for the lists and the
/// assistant, never a refusal: installing stays the user's choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Support {
    pub runs: Runs,
    /// The graphics backend it would use here (`metal`, `vulkan`, `cuda`),
    /// when [`Runs::Gpu`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    /// The graphics backends the entry declares, whatever the machine.
    pub gpu_backends: Vec<String>,
    /// The entry declares it runs on the processor alone.
    pub cpu: bool,
    /// Dedicated video memory it holds on an adapter, when the entry says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_bytes: Option<u64>,
    /// The adapter found has less dedicated memory than that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gpu_memory_short: bool,
    /// Where the entry's hardware facts come from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The runtime build the app would use here is pinned but was never
    /// run by us on this kind of machine (audio.cpp's CUDA, Metal and Linux
    /// builds): the backend above is what it was built for, not seen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub runtime_untested: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Runs {
    /// On the graphics adapter, with [`Support::backend`].
    Gpu,
    /// On the processor only here: slower.
    Cpu,
    /// Its engine kind has no runtime for this platform yet.
    NoRuntime,
    /// The entry declares nothing about hardware, or nothing that applies.
    Unknown,
}

/// What the support rule needs to know about the platform, besides the
/// adapter: a value, so the rule is tested for platforms other than the
/// build's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// `std::env::consts::OS`.
    pub os: String,
    /// The graphics backend of the audio.cpp runtime available here (its
    /// pinned build chosen for this machine, or a local build); `None`: no
    /// runtime.
    pub audiocpp_backend: Option<String>,
    /// That pinned build was never run by us (a local build is the user's
    /// own and counts as run).
    pub audiocpp_untested: bool,
    /// The same for `chatterbox-server`: the backend of its release archive
    /// for the platform (`cpu` on an Intel Mac), or of a local build.
    pub chatterbox_backend: Option<String>,
}

impl Platform {
    pub fn here() -> Self {
        let local = std::env::var_os(crate::audiocpp::BUILD_DIR_VAR).map(|_| {
            std::env::var(crate::audiocpp::BUILD_BACKEND_VAR)
                .unwrap_or_else(|_| native_backend(std::env::consts::OS).to_string())
        });
        let variant = crate::audiocpp::wanted_variant();
        Self {
            os: std::env::consts::OS.to_string(),
            audiocpp_untested: local.is_none() && variant.is_some_and(|v| !v.ran),
            audiocpp_backend: local.or_else(|| variant.map(|v| v.backend.to_string())),
            // A local build is taken to have the platform's usual backend.
            chatterbox_backend: crate::zonos::runtime::dev_build_named(
                &crate::chatterbox::RUNTIME,
                None,
            )
            .then(|| native_backend(std::env::consts::OS).to_string())
            .or_else(|| {
                crate::chatterbox::RELEASE
                    .current_asset()
                    .map(|a| a.backend.to_string())
            }),
        }
    }
}

/// The graphics backend the app's native runtimes are built with on `os`.
fn native_backend(os: &str) -> &'static str {
    if os == "macos" { "metal" } else { "vulkan" }
}

/// The graphics backend `kind`'s runtime offers on the platform, if any,
/// and whether the kind has a runtime there at all.
fn runtime_backend(
    m: &crate::tts_models::Manifest,
    hw: &Hardware,
    on: &Platform,
) -> (bool, Option<String>) {
    use crate::tts_models::EngineKind as K;
    match m.engine {
        K::AudiocppServer => (on.audiocpp_backend.is_some(), on.audiocpp_backend.clone()),
        K::ChatterboxServer => (
            on.chatterbox_backend.is_some(),
            on.chatterbox_backend.clone(),
        ),
        K::ZonosServer => (true, Some(native_backend(&on.os).to_string())),
        // A Python environment: the devices the entry lists, where the
        // platform has them (Metal through `mps`; CUDA on an NVIDIA adapter).
        K::PythonHost | K::OmnivoiceSidecar => {
            let has = |d: &str| m.devices.iter().any(|x| x == d);
            let nvidia = hw
                .gpu
                .as_ref()
                .is_some_and(|g| g.name.to_lowercase().contains("nvidia"));
            let backend = if on.os == "macos" && has("mps") {
                Some("metal")
            } else if has("cuda") && nvidia {
                Some("cuda")
            } else {
                None
            };
            (true, backend.map(str::to_string))
        }
    }
}

/// [`Support`] of `m` on `hw` and `on`.
pub fn support_on(m: &crate::tts_models::Manifest, hw: &Hardware, on: &Platform) -> Support {
    let (runtime, backend) = runtime_backend(m, hw, on);
    let declared = m.hardware.as_ref();
    let gpu_backends = declared.map(|h| h.gpu.clone()).unwrap_or_default();
    let cpu = declared.is_some_and(|h| h.cpu);
    let gpu_bytes = declared.and_then(|h| h.gpu_bytes);
    // The runtime's backend counts only when the entry declares it.
    let backend = backend.filter(|b| gpu_backends.contains(b));
    let runs = match (runtime, declared, &backend) {
        (false, _, _) => Runs::NoRuntime,
        (_, None, _) => Runs::Unknown,
        (_, Some(_), Some(_)) => Runs::Gpu,
        (_, Some(_), None) if cpu => Runs::Cpu,
        _ => Runs::Unknown,
    };
    Support {
        backend: (runs == Runs::Gpu).then_some(backend).flatten(),
        gpu_memory_short: runs == Runs::Gpu
            && gpu_bytes
                .zip(hw.gpu.as_ref())
                .is_some_and(|(need, g)| need > g.memory_bytes),
        runs,
        gpu_backends,
        cpu,
        gpu_bytes,
        note: declared.map(|h| h.note.clone()),
        runtime_untested: runs != Runs::NoRuntime
            && m.engine == crate::tts_models::EngineKind::AudiocppServer
            && on.audiocpp_untested,
    }
}

impl Support {
    /// The same model on an audio.cpp runtime that starts with `backend`
    /// (`untested`: that build was never run by us) instead of the build
    /// detection picks: the user's choice of build, or a build whose
    /// graphics backend failed here and runs on the processor.
    pub fn on_backend(mut self, backend: &str, untested: bool) -> Self {
        if self.runs == Runs::NoRuntime {
            return self;
        }
        let gpu = backend != crate::audiocpp::CPU && self.gpu_backends.iter().any(|b| b == backend);
        self.runs = if gpu {
            Runs::Gpu
        } else if self.cpu {
            Runs::Cpu
        } else {
            Runs::Unknown
        };
        self.backend = gpu.then(|| backend.to_string());
        self.gpu_memory_short &= gpu;
        self.runtime_untested = untested;
        self
    }
}

/// This machine's adapter and platform, read once: neither changes while
/// the app runs. Blocking the first time (the NVIDIA probe).
pub fn here() -> &'static (Hardware, Platform) {
    static HERE: std::sync::LazyLock<(Hardware, Platform)> =
        std::sync::LazyLock::new(|| (Hardware::probe(), Platform::here()));
    &HERE
}

/// [`support_on`] this machine.
pub fn support(m: &crate::tts_models::Manifest) -> Support {
    let (hw, on) = here();
    support_on(m, hw, on)
}

/// How a model would run on a machine, as the first-voice rules read it
/// (`first_voice_rules`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunsHere {
    /// The graphics backend its runtime uses here among those its entry
    /// declares ([`Support::backend`]), `cpu` on the processor; `None`: no
    /// runtime, or nothing declared that applies.
    pub backend: Option<String>,
    /// The graphics memory known: a discrete adapter's dedicated memory, or
    /// on Metal without one the system memory (Apple Silicon: unified).
    /// `None`: unknown (no adapter found, an integrated one sharing system
    /// memory on Vulkan, Linux whose adapters are not read).
    pub vram_bytes: Option<u64>,
    /// Its declared memory fits there: on a graphics backend
    /// [`fits_on_gpu`], on the processor its working set in system memory.
    pub fits: bool,
}

/// [`RunsHere`] of `m` on `hw` and `on`.
pub fn runs_here(m: &crate::tts_models::Manifest, hw: &Hardware, on: &Platform) -> RunsHere {
    let s = support_on(m, hw, on);
    let unified = hw.gpu.is_none() && s.backend.as_deref() == Some("metal");
    let vram_bytes = match &hw.gpu {
        Some(g) => Some(g.memory_bytes),
        None if unified => hw.total_memory_bytes,
        None => None,
    };
    match s.runs {
        Runs::Gpu => RunsHere {
            fits: fits_on_gpu(m, hw, &s),
            backend: s.backend,
            vram_bytes,
        },
        Runs::Cpu => RunsHere {
            backend: Some("cpu".into()),
            vram_bytes,
            fits: hw.holds(m.memory.min_bytes.unwrap_or(0)),
        },
        Runs::NoRuntime | Runs::Unknown => RunsHere {
            backend: None,
            vram_bytes,
            fits: false,
        },
    }
}

/// `m`, which runs on the graphics adapter here (`s`), has room there:
/// - with a discrete adapter, its dedicated memory holds the entry's
///   `gpu_bytes` (the rule of [`Support::gpu_memory_short`]) and the system
///   memory its working set;
/// - without one, only on Metal: Apple Silicon's adapter shares the system
///   memory, which must then hold both by the fit rule, headroom included
///   (an 8 GB Mac is refused for a model of 3.4 GB on the adapter and 3.5
///   GB beside it).
///
/// Vulkan or CUDA with no discrete adapter found is refused: the memory is
/// unknown.
fn fits_on_gpu(m: &crate::tts_models::Manifest, hw: &Hardware, s: &Support) -> bool {
    let working = m.memory.min_bytes.unwrap_or(0);
    match &hw.gpu {
        Some(_) => !s.gpu_memory_short && hw.holds(working),
        None => {
            s.backend.as_deref() == Some("metal")
                && hw.total_memory_bytes.is_some()
                && memory::judge(
                    s.gpu_bytes.unwrap_or(0).saturating_add(working),
                    hw.total_memory_bytes,
                ) == MemoryFit::Fits
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn hw(ram: u64, vram: Option<u64>) -> Hardware {
        Hardware {
            total_memory_bytes: Some(ram * GB),
            gpu: vram.map(|v| Gpu {
                name: "Test adapter".into(),
                memory_bytes: v * GB,
            }),
        }
    }

    fn smallest() -> &'static LlmModel {
        LLM_MODELS
            .iter()
            .min_by_key(|m| m.approx_memory_bytes)
            .unwrap()
    }

    #[test]
    fn the_default_is_kept_where_it_fits() {
        assert_eq!(
            recommended_llm(&Hardware::default()).id,
            default_llm_model().id
        );
        assert_eq!(recommended_llm(&hw(32, None)).id, default_llm_model().id);
        assert_eq!(
            recommended_llm(&hw(32, Some(24))).id,
            default_llm_model().id
        );
    }

    #[test]
    fn a_small_adapter_or_little_memory_gets_a_lighter_model() {
        assert_eq!(recommended_llm(&hw(32, Some(8))).id, smallest().id);
        assert_eq!(recommended_llm(&hw(8, None)).id, smallest().id);
        assert_ne!(smallest().id, default_llm_model().id);
    }

    #[test]
    fn a_model_is_too_large_over_the_total_or_refused_by_the_fit_rule() {
        assert_eq!(too_large(None, Some(GB), Some(8 * GB)), None);
        assert_eq!(too_large(Some(4 * GB), Some(8 * GB), Some(16 * GB)), None);
        // Unknown memory never warns.
        assert_eq!(too_large(Some(40 * GB), None, None), None);
        let over = too_large(Some(10 * GB), Some(6 * GB), Some(8 * GB)).unwrap();
        assert_eq!((over.need_bytes, over.total_bytes), (10 * GB, Some(8 * GB)));
        // Under three quarters of the need available: the fit rule refuses.
        assert!(too_large(Some(10 * GB), Some(7 * GB), Some(32 * GB)).is_some());
        assert!(too_large(Some(10 * GB), Some(8 * GB), Some(32 * GB)).is_none());
    }

    #[test]
    fn the_fingerprint_follows_the_adapter_and_not_a_few_bytes() {
        let a = hw(32, Some(8));
        let mut b = a.clone();
        b.total_memory_bytes = Some(32 * GB + 4096);
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_ne!(a.fingerprint(), hw(32, Some(16)).fingerprint());
        let mut c = a.clone();
        c.gpu.as_mut().unwrap().name = "Another adapter".into();
        assert_ne!(a.fingerprint(), c.fingerprint());
    }

    fn entry(id: &str) -> &'static crate::tts_models::Manifest {
        crate::tts_models::entry(id).unwrap()
    }

    fn platform(os: &str, audiocpp: Option<&str>) -> Platform {
        Platform {
            os: os.into(),
            audiocpp_backend: audiocpp.map(str::to_string),
            audiocpp_untested: false,
            chatterbox_backend: crate::chatterbox::RELEASE
                .asset_for(&format!("{os}-x86_64"))
                .map(|a| a.backend.to_string()),
        }
    }

    #[test]
    fn support_follows_the_audiocpp_backend_chosen() {
        let s = Support {
            runs: Runs::Gpu,
            backend: Some("vulkan".into()),
            gpu_backends: vec!["vulkan".into(), "cuda".into()],
            cpu: true,
            gpu_bytes: Some(1),
            gpu_memory_short: true,
            note: None,
            runtime_untested: false,
        };
        let cuda = s.clone().on_backend("cuda", true);
        assert_eq!(
            (cuda.runs, cuda.backend.as_deref()),
            (Runs::Gpu, Some("cuda"))
        );
        assert!(cuda.runtime_untested && cuda.gpu_memory_short);
        let cpu = s.clone().on_backend("cpu", false);
        assert_eq!((cpu.runs, cpu.backend), (Runs::Cpu, None));
        assert!(!cpu.gpu_memory_short);
        // A backend the entry does not declare, and no processor: unknown.
        let mut gpu_only = s.clone();
        gpu_only.cpu = false;
        assert_eq!(gpu_only.on_backend("metal", false).runs, Runs::Unknown);
        let mut none = s;
        none.runs = Runs::NoRuntime;
        assert_eq!(none.on_backend("cuda", false).runs, Runs::NoRuntime);
    }

    #[test]
    fn support_follows_the_entry_the_runtime_and_the_adapter() {
        let windows = platform("windows", Some("vulkan"));
        // audio.cpp on its pinned Vulkan archive, a model measured there.
        let ming = support_on(entry("ming-3.0-tts-0.5b"), &hw(32, Some(8)), &windows);
        assert_eq!(
            (ming.runs, ming.backend.as_deref()),
            (Runs::Gpu, Some("vulkan"))
        );
        assert!(ming.cpu && !ming.gpu_memory_short);
        assert!(!ming.runtime_untested);
        // A pinned build never run (CUDA, Metal, Linux) is said to be so;
        // another engine kind is not concerned.
        let mut cuda = platform("windows", Some("cuda"));
        cuda.audiocpp_untested = true;
        assert!(support_on(entry("ming-3.0-tts-0.5b"), &hw(32, Some(8)), &cuda).runtime_untested);
        assert!(!support_on(entry("kokoro"), &hw(32, Some(8)), &cuda).runtime_untested);
        // No archive and no local build for the platform: nothing to run it.
        let none = support_on(
            entry("ming-3.0-tts-0.5b"),
            &hw(32, None),
            &platform("linux", None),
        );
        assert_eq!((none.runs, none.backend), (Runs::NoRuntime, None));
        // A backend the entry does not declare is not claimed for it.
        let metal = support_on(
            entry("ming-3.0-tts-0.5b"),
            &hw(16, None),
            &platform("macos", Some("metal")),
        );
        assert_eq!(metal.runs, Runs::Cpu);
        // A Python entry that lists the processor only.
        let kokoro = support_on(entry("kokoro"), &hw(32, Some(8)), &windows);
        assert_eq!((kokoro.runs, kokoro.backend), (Runs::Cpu, None));
        // An adapter smaller than the video memory the entry measured.
        let chatterbox = support_on(entry("chatterbox-mtl"), &hw(32, Some(2)), &windows);
        assert!(chatterbox.runs == Runs::Gpu && chatterbox.gpu_memory_short);
        // Its release has a processor-only archive for Intel Macs and none
        // for Linux.
        let intel_mac = support_on(
            entry("chatterbox-mtl"),
            &hw(16, None),
            &platform("macos", None),
        );
        assert_eq!((intel_mac.runs, intel_mac.backend), (Runs::Cpu, None));
        let mut apple = platform("macos", None);
        apple.chatterbox_backend = Some("metal".into());
        let apple = support_on(entry("chatterbox-mtl"), &hw(16, None), &apple);
        assert_eq!(
            (apple.runs, apple.backend.as_deref()),
            (Runs::Gpu, Some("metal"))
        );
        let linux = support_on(
            entry("chatterbox-mtl"),
            &hw(32, Some(8)),
            &platform("linux", None),
        );
        assert_eq!(linux.runs, Runs::NoRuntime);
    }

    /// Every shipped entry says what it runs on, with where that comes from.
    #[test]
    fn every_shipped_entry_declares_its_hardware() {
        for m in crate::tts_models::entries() {
            let h = m.hardware.as_ref().unwrap_or_else(|| panic!("{}", m.id));
            assert!(h.note.len() >= 20, "{}", m.id);
        }
    }

    #[test]
    fn two_tts_models_coexist_only_when_memory_fits() {
        use crate::ModelId;
        // Same model is always allowed regardless of machine memory.
        assert!(hw(8, None).can_coexist_tts(ModelId::Zonos3Mini, ModelId::Zonos3Mini));
        assert!(hw(16, None).can_coexist_tts(ModelId::Omnivoice, ModelId::Omnivoice));
        // 16 GiB unified memory cannot keep ZONOS3-Mini + OmniVoice together.
        assert!(!hw(16, None).can_coexist_tts(ModelId::Zonos3Mini, ModelId::Omnivoice));
        // 32 GiB unified memory fits both comfortably.
        assert!(hw(32, None).can_coexist_tts(ModelId::Zonos3Mini, ModelId::Omnivoice));
        // 32 GiB RAM with a small 8 GiB discrete GPU cannot fit both + VRAM headroom.
        assert!(!hw(32, Some(8)).can_coexist_tts(ModelId::Zonos3Mini, ModelId::Omnivoice));
        // 32 GiB RAM with a 16 GiB discrete GPU fits both.
        assert!(hw(32, Some(16)).can_coexist_tts(ModelId::Zonos3Mini, ModelId::Omnivoice));
        // Unknown total RAM stays conservative.
        assert!(!Hardware::default().can_coexist_tts(ModelId::Zonos3Mini, ModelId::Omnivoice));
    }
}
