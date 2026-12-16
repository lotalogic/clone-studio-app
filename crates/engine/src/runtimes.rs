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

//! The runtimes the models run in, as the window lists them (`listRuntimes`
//! in api.ts): the shared ones in "Common" (the first-run wizard and the
//! Models screen), the install dependencies of one model's engine kind on
//! that model's line ([`RuntimeId::is_dependency`]): which program runs
//! which models, its version and build, its size, and whether it is in
//! place, comes with the app, downloads at launch or with the first model
//! that needs it. Facts only: the engine
//! gathers them ([`crate::Engine::runtimes`]); the rows for audio.cpp are
//! derived here from what it observed, so the rule is tested without a
//! machine.

use serde::{Deserialize, Serialize};

use crate::ModelId;
use crate::audiocpp::{self, BuildChoice, Variant};
use crate::hardware::NvidiaGpu;
use crate::tts_models::EngineKind;

/// `RuntimeId` in api.ts: the program a model runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeId {
    /// uv, a managed Python and one pinned environment per model
    /// (OmniVoice's sidecar and the manifest models' host).
    #[default]
    Python,
    /// `audiocpp_server`, upstream's release build for this machine.
    Audiocpp,
    /// ZONOS3-Mini's native server, shipped in the app's bundle.
    ZonosServer,
    /// `chatterbox-server`, our ggml port's release.
    ChatterboxCpp,
    /// Speech-to-text, linked into the app.
    TranscribeCpp,
    /// `llama-server`, the assistant's local model.
    LlamaCpp,
}

impl RuntimeId {
    /// The runtime of a voice model's engine kind.
    pub fn of_kind(kind: EngineKind) -> Self {
        match kind {
            EngineKind::AudiocppServer => Self::Audiocpp,
            EngineKind::ZonosServer => Self::ZonosServer,
            EngineKind::ChatterboxServer => Self::ChatterboxCpp,
            EngineKind::PythonHost | EngineKind::OmnivoiceSidecar => Self::Python,
        }
    }

    /// Whether it is an install dependency of the models it runs rather
    /// than a runtime they share: one table, read by the list (the flag
    /// [`RuntimeInfo::dependency`], which the window shows on the model's
    /// line instead of in "Common"). Their install puts it in place first
    /// (`Engine::install_model`, the kind's `install_server_kind`): the
    /// bundle's copy for zonos3-server, the pinned release (size and
    /// SHA-256) for chatterbox.cpp.
    pub fn is_dependency(self) -> bool {
        match self {
            Self::ZonosServer | Self::ChatterboxCpp => true,
            Self::Python | Self::Audiocpp | Self::TranscribeCpp | Self::LlamaCpp => false,
        }
    }

    /// The runtime a voice model's install puts in place with it, if its
    /// engine kind has one of its own.
    pub fn dependency_of(kind: EngineKind) -> Option<Self> {
        Some(Self::of_kind(kind)).filter(|r| r.is_dependency())
    }

    /// Product names: not translated.
    pub fn name(self) -> &'static str {
        match self {
            Self::Python => "uv + Python",
            Self::Audiocpp => "audio.cpp",
            Self::ZonosServer => "zonos3-server",
            Self::ChatterboxCpp => "chatterbox.cpp",
            Self::TranscribeCpp => "transcribe.cpp",
            Self::LlamaCpp => "llama.cpp",
        }
    }
}

/// Where a runtime stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeState {
    /// Linked into the app: nothing to install.
    InApp,
    /// In the app's bundle, copied into place with its model.
    Bundled,
    Installed,
    /// Downloading now (`downloaded_bytes` of `total_bytes`).
    Installing,
    /// To download (at launch: in the background).
    ToDownload,
    /// Downloaded with the first model that needs it.
    WithModel,
    /// The last install failed (`error`); tried again at the next launch.
    Failed,
    /// Nothing is published for this platform.
    Unavailable,
}

/// When a runtime arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Delivery {
    InApp,
    Bundled,
    /// Installed in the background at each launch where it is missing or
    /// is not the build wanted (audio.cpp, the user's choice of
    /// 2026-12-06).
    AtLaunch,
    WithModel,
}

/// What a runtime serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Purpose {
    Voices,
    SpeechToText,
    Assistant,
}

/// `RuntimeInfo` in api.ts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeInfo {
    pub id: RuntimeId,
    pub name: String,
    /// The pinned release (`v0.9.7`, `b12588`), `local` for a developer's
    /// own build; `None` when not recorded.
    pub version: Option<String>,
    /// The graphics backend it runs on here (`cuda`, `vulkan`, `metal`,
    /// `cpu`), or will once installed.
    pub backend: Option<String>,
    /// Upstream's name for the build, when it has several.
    pub variant: Option<String>,
    /// Pinned but never run by us on this kind of computer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untested: bool,
    /// On disk when installed; else what it downloads (or copies). `None`:
    /// counted in each model's size (the Python environments).
    pub bytes: Option<u64>,
    pub state: RuntimeState,
    pub delivery: Delivery,
    pub purpose: Purpose,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloaded_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    /// Why the last install failed (English, the engine's error).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The voice models it runs.
    pub models: Vec<ModelId>,
    /// An install dependency of those models ([`RuntimeId::is_dependency`]):
    /// listed on their lines, not in "Common".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dependency: bool,
    /// audio.cpp only: the builds the user may choose from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub builds: Option<AudiocppBuilds>,
}

impl RuntimeInfo {
    /// What a model's install would download of this runtime first: its
    /// name and size, when it is not on disk yet and has a size of its own.
    pub fn to_download(&self) -> Option<(String, u64)> {
        let missing = matches!(
            self.state,
            RuntimeState::ToDownload | RuntimeState::WithModel | RuntimeState::Failed
        );
        match self.bytes {
            Some(b) if missing && b > 0 => Some((self.name.clone(), b)),
            _ => None,
        }
    }

    pub fn new(id: RuntimeId, purpose: Purpose, delivery: Delivery, state: RuntimeState) -> Self {
        Self {
            id,
            name: id.name().to_string(),
            version: None,
            backend: None,
            variant: None,
            untested: false,
            bytes: None,
            state,
            delivery,
            purpose,
            downloaded_bytes: None,
            total_bytes: None,
            error: None,
            models: Vec::new(),
            dependency: id.is_dependency(),
            builds: None,
        }
    }
}

/// The audio.cpp build setting as the row shows it (`models.audiocppBuild`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudiocppBuilds {
    /// The setting's value in effect: `auto`, a build id, or `cpu`.
    pub choice: String,
    /// The stored value names no build of this platform (another
    /// platform's, or a release no longer pinned): automatic is used.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub choice_unknown: bool,
    /// The build automatic picks here, failures included.
    pub detected: Option<String>,
    pub detected_backend: Option<String>,
    pub options: Vec<BuildOptionInfo>,
    /// The installed build's graphics backend found no device here: its
    /// servers start on the processor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
    /// That build's own backend, when `refused`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_backend: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildOptionInfo {
    /// The setting's value: a build id, or `cpu`.
    pub value: String,
    pub variant: String,
    pub backend: String,
    /// What it downloads.
    pub bytes: u64,
    /// Never run by us on such a machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untested: bool,
    /// This machine does not meet its needs (CUDA without a suitable
    /// NVIDIA adapter and driver): it is expected to fail and fall back to
    /// the processor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsuited: bool,
    /// Its graphics backend already failed on this machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
}

/// What the engine is doing with audio.cpp's runtime.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Activity {
    #[default]
    Idle,
    Installing {
        done: u64,
        total: u64,
    },
    /// English, the engine's error.
    Failed(String),
}

/// The installed audio.cpp runtime as its record says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledBuild {
    /// `None`: a local build (`CLONE_STUDIO_AUDIOCPP_BUILD`).
    pub variant: Option<&'static Variant>,
    /// The backend it is recorded to start with.
    pub backend: String,
    pub bytes: u64,
}

/// What the engine observed about audio.cpp here.
#[derive(Debug, Clone)]
pub struct AudiocppFacts<'a> {
    /// `<os>-<arch>`.
    pub target: &'a str,
    pub nvidia: &'a [NvidiaGpu],
    /// The setting's stored value.
    pub choice: Option<&'a str>,
    /// The builds whose graphics backend found no device on this machine.
    pub refused: &'a [String],
    pub installed: Option<InstalledBuild>,
    pub activity: Activity,
    pub models: Vec<ModelId>,
}

/// audio.cpp's row: the build the setting asks for (automatic, or the one
/// forced), its state, and the choices.
pub fn audiocpp_row(f: &AudiocppFacts<'_>) -> RuntimeInfo {
    let (choice, known) = BuildChoice::parse(f.choice, f.target);
    let refused = |id: &str| f.refused.iter().any(|r| r == id);
    let auto = audiocpp::resolve(f.target, f.nvidia, &refused, BuildChoice::Auto);
    let wanted = audiocpp::resolve(f.target, f.nvidia, &refused, choice);
    let local = f.installed.as_ref().is_some_and(|i| i.variant.is_none());
    let current = f.installed.as_ref().filter(|i| {
        local
            || wanted.is_some_and(|w| {
                i.variant.is_some_and(|v| v.id == w.variant.id) && i.backend == w.backend
            })
    });
    let state = match (&f.activity, current) {
        (Activity::Installing { .. }, _) => RuntimeState::Installing,
        (_, Some(_)) => RuntimeState::Installed,
        _ if wanted.is_none() => RuntimeState::Unavailable,
        (Activity::Failed(_), None) => RuntimeState::Failed,
        _ => RuntimeState::ToDownload,
    };
    let mut row = RuntimeInfo::new(
        RuntimeId::Audiocpp,
        Purpose::Voices,
        Delivery::AtLaunch,
        state,
    );
    row.models = f.models.clone();
    // The installed build's failure on this machine, when it is the one in
    // use (not for the processor, which always starts).
    let refused_here = current
        .and_then(|i| {
            i.variant
                .filter(|v| refused(v.id) && i.backend != audiocpp::CPU)
        })
        .map(|v| v.backend.to_string());
    if let Some(i) = current.filter(|_| local) {
        row.version = Some("local".into());
        row.backend = Some(i.backend.clone());
        row.bytes = Some(i.bytes);
    } else if let Some(w) = wanted {
        row.version = Some(audiocpp::VERSION.into());
        row.variant = Some(w.variant.id.into());
        row.untested = !w.variant.ran;
        row.backend = Some(if refused_here.is_some() {
            audiocpp::CPU.into()
        } else {
            w.backend.into()
        });
        row.bytes = Some(current.map_or(w.variant.bytes(), |i| i.bytes));
    }
    match &f.activity {
        Activity::Installing { done, total } => {
            row.downloaded_bytes = Some(*done);
            row.total_bytes = Some(*total);
        }
        Activity::Failed(e) => row.error = Some(e.clone()),
        Activity::Idle => {}
    }
    let options = audiocpp::build_options(f.target, f.nvidia)
        .into_iter()
        .map(|o| BuildOptionInfo {
            value: o.value.into(),
            variant: o.variant.id.into(),
            backend: o.backend.into(),
            bytes: o.variant.bytes(),
            untested: !o.variant.ran,
            unsuited: !o.suits,
            refused: o.backend != audiocpp::CPU && refused(o.variant.id),
        })
        .collect::<Vec<_>>();
    if !options.is_empty() {
        row.builds = Some(AudiocppBuilds {
            choice: choice.value().into(),
            choice_unknown: !known,
            detected: auto.map(|w| w.variant.id.into()),
            detected_backend: auto.map(|w| w.backend.into()),
            options,
            refused: refused_here.is_some(),
            refused_backend: refused_here,
        });
    }
    row
}

/// The graphics backend transcribe.cpp was compiled with in this binary.
pub fn transcribe_backend() -> &'static str {
    if cfg!(feature = "metal") {
        "metal"
    } else if cfg!(feature = "cuda") {
        "cuda"
    } else if cfg!(feature = "vulkan") {
        "vulkan"
    } else {
        audiocpp::CPU
    }
}

/// The `transcribe-cpp` crate this binary links (`crates/engine/Cargo.toml`;
/// a test keeps them equal).
pub const TRANSCRIBE_CPP_VERSION: &str = "0.4.2";

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = "windows-x86_64";

    fn variant(id: &str) -> &'static Variant {
        audiocpp::VARIANTS.iter().find(|v| v.id == id).unwrap()
    }

    fn facts<'a>(choice: Option<&'a str>, refused: &'a [String]) -> AudiocppFacts<'a> {
        AudiocppFacts {
            target: W,
            nvidia: &[],
            choice,
            refused,
            installed: None,
            activity: Activity::Idle,
            models: vec![],
        }
    }

    fn installed(id: &str, backend: &str) -> Option<InstalledBuild> {
        Some(InstalledBuild {
            variant: Some(variant(id)),
            backend: backend.into(),
            bytes: 123,
        })
    }

    #[test]
    fn the_row_says_what_downloads_and_what_is_in_place() {
        let none: [String; 0] = [];
        let mut f = facts(None, &none);
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::ToDownload);
        assert_eq!(row.variant.as_deref(), Some("windows-x64-vulkan-portable"));
        assert_eq!(row.backend.as_deref(), Some("vulkan"));
        assert_eq!(
            row.bytes,
            Some(variant("windows-x64-vulkan-portable").bytes())
        );
        assert_eq!(row.delivery, Delivery::AtLaunch);
        let b = row.builds.unwrap();
        assert_eq!(b.choice, "auto");
        assert_eq!(b.detected.as_deref(), Some("windows-x64-vulkan-portable"));
        assert_eq!(b.options.len(), 3);
        assert!(b.options[0].unsuited && b.options[0].untested);

        f.activity = Activity::Installing { done: 5, total: 10 };
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::Installing);
        assert_eq!((row.downloaded_bytes, row.total_bytes), (Some(5), Some(10)));

        f.activity = Activity::Failed("no network".into());
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::Failed);
        assert_eq!(row.error.as_deref(), Some("no network"));

        f.activity = Activity::Idle;
        f.installed = installed("windows-x64-vulkan-portable", "vulkan");
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::Installed);
        assert_eq!(row.bytes, Some(123));
    }

    #[test]
    fn a_forced_build_is_shown_and_its_failure_too() {
        let refused = ["windows-x64-cuda13.3".to_string()];
        let mut f = facts(Some("windows-x64-cuda13.3"), &refused);
        // Forced, the Vulkan build in place: CUDA is to download.
        f.installed = installed("windows-x64-vulkan-portable", "vulkan");
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::ToDownload);
        assert_eq!(row.variant.as_deref(), Some("windows-x64-cuda13.3"));
        let b = row.builds.as_ref().unwrap();
        assert_eq!(b.choice, "windows-x64-cuda13.3");
        assert!(b.options[0].refused && !b.refused);
        // Installed, and it failed here: running on the processor.
        f.installed = installed("windows-x64-cuda13.3", "cuda");
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::Installed);
        assert_eq!(row.backend.as_deref(), Some("cpu"));
        let b = row.builds.unwrap();
        assert!(b.refused);
        assert_eq!(b.refused_backend.as_deref(), Some("cuda"));
        // Automatic passes over it.
        assert_eq!(b.detected.as_deref(), Some("windows-x64-vulkan-portable"));
    }

    #[test]
    fn processor_only_and_an_unknown_value() {
        let none: [String; 0] = [];
        let mut f = facts(Some("cpu"), &none);
        f.installed = installed("windows-x64-vulkan-portable", "vulkan");
        let row = audiocpp_row(&f);
        // The same files, another backend: not current until recorded.
        assert_eq!(row.state, RuntimeState::ToDownload);
        assert_eq!(row.backend.as_deref(), Some("cpu"));
        f.installed = installed("windows-x64-vulkan-portable", "cpu");
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::Installed);
        assert!(!row.builds.unwrap().refused);
        let f = facts(Some("ubuntu-x64-cuda12.8"), &none);
        let b = audiocpp_row(&f).builds.unwrap();
        assert_eq!(b.choice, "auto");
        assert!(b.choice_unknown);
    }

    #[test]
    fn no_build_for_the_platform() {
        let none: [String; 0] = [];
        let mut f = facts(None, &none);
        f.target = "linux-aarch64";
        let row = audiocpp_row(&f);
        assert_eq!(row.state, RuntimeState::Unavailable);
        assert!(row.builds.is_none());
    }

    #[test]
    fn the_transcribe_version_is_the_linked_crates() {
        let toml = include_str!("../Cargo.toml");
        assert!(
            toml.contains(&format!(
                "transcribe-cpp = {{ version = \"{TRANSCRIBE_CPP_VERSION}\""
            )),
            "update TRANSCRIBE_CPP_VERSION"
        );
    }

    #[test]
    fn the_native_servers_are_dependencies_of_their_models() {
        assert_eq!(
            RuntimeId::dependency_of(EngineKind::ZonosServer),
            Some(RuntimeId::ZonosServer)
        );
        assert_eq!(
            RuntimeId::dependency_of(EngineKind::ChatterboxServer),
            Some(RuntimeId::ChatterboxCpp)
        );
        // The shared ones stay in "Common".
        for kind in [
            EngineKind::AudiocppServer,
            EngineKind::PythonHost,
            EngineKind::OmnivoiceSidecar,
        ] {
            assert_eq!(RuntimeId::dependency_of(kind), None);
        }
        assert!(!RuntimeId::TranscribeCpp.is_dependency());
        assert!(!RuntimeId::LlamaCpp.is_dependency());
        // The models that need one: ZONOS3-Mini, Chatterbox.
        let with: Vec<_> = ModelId::all()
            .into_iter()
            .filter(|m| RuntimeId::dependency_of(m.kind()).is_some())
            .collect();
        assert!(with.contains(&ModelId::Zonos3Mini));
        assert!(
            with.iter()
                .any(|m| RuntimeId::dependency_of(m.kind()) == Some(RuntimeId::ChatterboxCpp))
        );
        // Every dependency's estimate is in its models' size.
        for m in with {
            assert!(m.kind().runtime_bytes() > 0, "{m}");
            assert!(m.install_bytes() > m.kind().runtime_bytes(), "{m}");
        }
    }

    #[test]
    fn the_flag_is_serialised_for_dependencies_only() {
        let row = |id| {
            serde_json::to_value(RuntimeInfo::new(
                id,
                Purpose::Voices,
                Delivery::WithModel,
                RuntimeState::WithModel,
            ))
            .unwrap()
        };
        assert_eq!(row(RuntimeId::ChatterboxCpp)["dependency"], true);
        assert_eq!(row(RuntimeId::ZonosServer)["dependency"], true);
        assert!(row(RuntimeId::Audiocpp).get("dependency").is_none());
        assert!(row(RuntimeId::Python).get("dependency").is_none());
    }

    #[test]
    fn every_engine_kind_has_its_runtime() {
        assert_eq!(
            RuntimeId::of_kind(EngineKind::AudiocppServer),
            RuntimeId::Audiocpp
        );
        assert_eq!(
            RuntimeId::of_kind(EngineKind::PythonHost),
            RuntimeId::Python
        );
        assert_eq!(
            serde_json::to_value(RuntimeId::ChatterboxCpp).unwrap(),
            serde_json::json!("chatterbox-cpp")
        );
    }

    #[test]
    fn an_install_names_a_runtime_only_while_it_has_bytes_to_fetch() {
        let row = |id, state, bytes| {
            let mut r = RuntimeInfo::new(id, Purpose::Voices, Delivery::WithModel, state);
            r.bytes = bytes;
            r.to_download()
        };
        assert_eq!(
            row(RuntimeId::ChatterboxCpp, RuntimeState::WithModel, Some(25)),
            Some(("chatterbox.cpp".to_string(), 25))
        );
        assert_eq!(
            row(RuntimeId::Audiocpp, RuntimeState::Failed, Some(56)),
            Some(("audio.cpp".to_string(), 56))
        );
        assert_eq!(
            row(RuntimeId::Audiocpp, RuntimeState::Installed, Some(56)),
            None
        );
        assert_eq!(
            row(RuntimeId::Audiocpp, RuntimeState::Installing, Some(56)),
            None
        );
        // Shipped with the app, or counted in the model's own size.
        assert_eq!(
            row(RuntimeId::ZonosServer, RuntimeState::Bundled, Some(69)),
            None
        );
        assert_eq!(row(RuntimeId::Python, RuntimeState::WithModel, None), None);
    }
}
