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

//! Installing a model at the assistant's request. Like cloning and deleting
//! voices, the assistant can only *ask*: [`ModelInstallHost::file`] queues a
//! request that the user confirms or refuses in the app, which then
//! downloads the model and can then offer to activate it. Whisper ggml files
//! from public Hub repositories carry the pinned metadata in the pending request.
//!
//! Only the in-app assistant gets this (`Tools::with_model_install`).

use crate::studio::{ApiError, ApiResult, Studio};
use async_trait::async_trait;
use rmcp::schemars::{self, JsonSchema};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallationPhase {
    Preparing,
    Downloading,
    Installing,
    Finishing,
    Installed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallationStatus {
    pub revision: u64,
    pub model: String,
    pub name: String,
    pub phase: InstallationPhase,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub detail: Option<String>,
}

impl InstallationStatus {
    /// Still working (not installed, cancelled or failed).
    pub fn running(&self) -> bool {
        !matches!(
            self.phase,
            InstallationPhase::Installed | InstallationPhase::Cancelled | InstallationPhase::Failed
        )
    }

    /// The bytes counted, while files download (`None` in any other phase:
    /// a percentage would mean nothing there).
    pub fn fraction(&self) -> Option<f32> {
        match (self.phase, self.downloaded_bytes, self.total_bytes) {
            (InstallationPhase::Downloading, Some(d), Some(t)) if t > 0 => {
                Some((d as f64 / t as f64).clamp(0.0, 1.0) as f32)
            }
            _ => None,
        }
    }

    /// What a stage `progress` block shows of it, as the app's banner does:
    /// the phase as its label, the bytes while downloading, the last detail
    /// line, and a fraction only while bytes are counted (indeterminate
    /// otherwise: never "100 %" while the work goes on).
    pub fn progress_props(&self, lang: cs_lang::Lang) -> serde_json::Value {
        use InstallationPhase as P;
        use cs_lang::tr;
        let phase = match self.phase {
            P::Preparing => tr!(lang, model_install::PREPARING),
            P::Downloading => tr!(lang, model_install::DOWNLOADING),
            P::Installing => tr!(lang, model_install::INSTALLING),
            P::Finishing => tr!(lang, model_install::FINISHING),
            P::Installed => tr!(lang, model_install::INSTALLED),
            P::Cancelled => tr!(lang, model_install::CANCELLED),
            P::Failed => tr!(lang, model_install::FAILED),
        };
        let mb = |b: u64| {
            let v = b as f64 / 1e6;
            let digits = if v >= 100.0 { 0 } else { 1 };
            tr!(
                lang,
                model_install::MEGABYTES,
                n = cs_lang::decimal(lang, v, digits)
            )
        };
        let fraction = self.fraction();
        let mut detail = Vec::new();
        // The block shows the percentage itself, from the fraction.
        if let (Some(_), Some(d), Some(t)) = (fraction, self.downloaded_bytes, self.total_bytes) {
            detail.push(format!("{} / {}", mb(d), mb(t)));
        }
        if let Some(d) = self.detail.as_deref().filter(|d| !d.trim().is_empty()) {
            detail.push(d.chars().take(200).collect());
        }
        let mut m = serde_json::Map::new();
        m.insert("label".into(), format!("{phase}…").into());
        m.insert(
            "fraction".into(),
            fraction.map_or(serde_json::Value::Null, |f| f64::from(f).into()),
        );
        m.insert(
            "detail".into(),
            if detail.is_empty() {
                serde_json::Value::Null
            } else {
                detail.join(" · ").into()
            },
        );
        serde_json::Value::Object(m)
    }
}

/// Which registry a model is in: the tool finds it from the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ModelKind {
    /// Clones voices and speaks with them (text to speech).
    Voice,
    /// Writes down speech.
    SpeechToText,
}

/// What the user is asked to install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelToInstall {
    pub online: Option<cs_engine::SttModelInfo>,
    pub kind: ModelKind,
    pub id: String,
    pub name: String,
    /// What the download weighs (0 when already installed).
    pub bytes: u64,
    pub licence: String,
    /// Then use it: the speech-to-text model in use, or the default model
    /// for new voices.
    pub use_it: bool,
    /// A model with gated files: upstream's terms and where to accept them.
    pub gate: Option<cs_engine::tts_models::Gate>,
    /// A model split by language: the languages this install takes.
    pub languages: Vec<String>,
    /// A model whose cloning parts are gated: whether this install takes
    /// them (`Some(false)`: its ready-made voices only, no token).
    pub cloning: Option<bool>,
    /// A runtime this machine lacks, installed just before the model
    /// (its name, its size): shown on the card as a prerequisite.
    pub runtime: Option<(String, u64)>,
}

/// The words of a name, folded, for matching a model named loosely
/// ("Whisper large", "parakeet v3").
fn words(s: &str) -> Vec<String> {
    cs_lang::fold(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// Every word of `asked` is a word of `name` or of `id`, or starts one
/// ("whisper" fits "Whisper large-v3-turbo q5_0").
pub fn fits(asked: &str, name: &str, id: &str) -> bool {
    let asked = words(asked);
    if asked.is_empty() {
        return false;
    }
    let mut have = words(name);
    have.extend(words(id));
    asked
        .iter()
        .all(|a| have.iter().any(|h| h == a || h.starts_with(a.as_str())))
}

/// What the user is asked to install for `id`: a voice model (by id or
/// name), a speech-to-text model (by id, or a name only one fits), or an
/// online Whisper source. Shared by `request_model_install` and the
/// stage's model list (`models_list`): one resolution, one request.
pub async fn resolve(
    studio: &dyn Studio,
    id: &str,
    languages: &[String],
    use_it: bool,
) -> ApiResult<ModelToInstall> {
    use cs_engine::ModelId;
    use cs_lang::mt;
    let id = id.trim();
    // Prefer local registrations. Only an explicit online reference queries the Hub.
    let voice_id = ModelId::named(id);
    let voice = studio
        .models()
        .await
        .into_iter()
        .find(|m| Some(m.id) == voice_id);
    if let Some(m) = voice {
        let plan = studio.model_install_plan(m.id, languages).await;
        let bytes = match &plan {
            Some(p) => p.bytes,
            None if m.installed => 0,
            None => m.install_bytes,
        };
        let gated = m.id.manifest().is_some_and(|x| x.cloning_gated());
        return Ok(ModelToInstall {
            online: None,
            kind: ModelKind::Voice,
            id: m.id.as_str().to_string(),
            name: m.name,
            bytes,
            licence: m.license,
            use_it,
            gate: m.gate.clone(),
            languages: plan
                .as_ref()
                .map(|p| p.next.languages.clone())
                .unwrap_or_default(),
            cloning: plan.as_ref().filter(|_| gated).map(|p| p.next.cloning),
            runtime: None,
        });
    }
    if let Some(reference) = id.strip_prefix("online:") {
        let m = cs_engine::stt::online::resolve(cs_engine::models::HF_ENDPOINT, reference)
            .await
            .map_err(|e| ApiError::invalid(e.to_string()))?;
        let already = studio.stt_models().await.into_iter().find(|s| s.id == m.id);
        if already.as_ref().is_some_and(|s| s.active && s.installed) {
            return Err(ApiError::invalid(mt!(
                tools::request_model_install::ALREADY_IN_USE
            )));
        }
        return Ok(ModelToInstall {
            kind: ModelKind::SpeechToText,
            id: m.id.clone(),
            name: m.name.clone(),
            bytes: if already.is_some_and(|s| s.installed) {
                0
            } else {
                m.bytes
            },
            licence: m.license.clone(),
            use_it,
            online: Some(m),
            gate: None,
            languages: Vec::new(),
            cloning: None,
            runtime: None,
        });
    }
    let stt = studio.stt_models().await;
    let m = match stt.iter().find(|m| m.id == id) {
        Some(m) => m.clone(),
        None => {
            // A name: the one model it fits, else the candidates.
            let fit: Vec<&cs_engine::SttModelInfo> =
                stt.iter().filter(|m| fits(id, &m.name, &m.id)).collect();
            match fit.as_slice() {
                [one] => (*one).clone(),
                [] => {
                    return Err(ApiError::invalid(mt!(
                        tools::request_model_install::UNKNOWN,
                        id = format!("{id:?}")
                    )));
                }
                several => {
                    return Err(ApiError::invalid(mt!(
                        tools::request_model_install::SEVERAL,
                        id = format!("{id:?}"),
                        names = several
                            .iter()
                            .take(12)
                            .map(|m| m.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                }
            }
        }
    };
    if m.installed && m.active {
        return Err(ApiError::invalid(mt!(
            tools::request_model_install::IN_USE,
            model = m.name
        )));
    }
    Ok(ModelToInstall {
        online: m.id.starts_with("hf-").then(|| m.clone()),
        kind: ModelKind::SpeechToText,
        bytes: if m.installed { 0 } else { m.bytes },
        id: m.id,
        name: m.name,
        licence: m.license,
        use_it,
        gate: None,
        languages: Vec::new(),
        cloning: None,
        runtime: None,
    })
}

#[async_trait]
pub trait ModelInstallHost: Send + Sync + 'static {
    /// Queues a request for the user to confirm in the app; returns its id
    /// at once. Downloads nothing. `busy` while another request waits.
    async fn file(&self, model: ModelToInstall) -> ApiResult<String>;
}

/// A [`ModelInstallHost`] that remembers the requests filed: for tests.
#[derive(Default)]
pub struct RecordedInstalls(pub std::sync::Mutex<Vec<ModelToInstall>>);

#[async_trait]
impl ModelInstallHost for RecordedInstalls {
    async fn file(&self, model: ModelToInstall) -> ApiResult<String> {
        let mut v = self.0.lock().unwrap_or_else(|e| e.into_inner());
        v.push(model);
        Ok(format!("inst-{}", v.len()))
    }
}

/// What the user is asked to remove: a manifest voice model, its files and
/// its Python environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelToRemove {
    pub id: String,
    pub name: String,
    /// What it takes on disk now (files and environment).
    pub bytes: u64,
    /// The user's voices made with it, by name: they stay listed but cannot
    /// speak until the model is installed again.
    pub voices: Vec<String>,
}

#[async_trait]
pub trait ModelRemovalHost: Send + Sync + 'static {
    /// The voice the assistant speaks with: its model is never removed.
    async fn protected_voice(&self) -> Option<String>;
    /// Queues a request for the user to confirm in the app; returns its id
    /// at once. Removes nothing. `busy` while another request waits.
    async fn file(&self, model: ModelToRemove) -> ApiResult<String>;
}

/// A [`ModelRemovalHost`] that remembers the requests filed: for tests.
#[derive(Default)]
pub struct RecordedRemovals {
    pub protected: std::sync::Mutex<Option<String>>,
    pub filed: std::sync::Mutex<Vec<ModelToRemove>>,
}

#[async_trait]
impl ModelRemovalHost for RecordedRemovals {
    async fn protected_voice(&self) -> Option<String> {
        self.protected
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    async fn file(&self, model: ModelToRemove) -> ApiResult<String> {
        let mut v = self.filed.lock().unwrap_or_else(|e| e.into_inner());
        v.push(model);
        Ok(format!("rm-{}", v.len()))
    }
}

/// The user's line for an install failure the engine typed
/// ([`cs_engine::EngineError::install_problem`]): the reason alone, in
/// `lang`, naming the model being installed. The engine's English text,
/// which may name a build variable or a path, stays in the log.
pub fn install_problem_text(
    p: cs_engine::InstallProblem,
    name: &str,
    lang: cs_lang::Lang,
) -> String {
    use cs_engine::InstallProblem as P;
    use cs_lang::tr;
    match p {
        P::RuntimeNotInBuild => tr!(
            lang,
            model_install::FAILED_RUNTIME_NOT_IN_BUILD,
            name = name
        ),
        P::Network => tr!(lang, model_install::FAILED_NETWORK),
        P::DiskFull => tr!(lang, model_install::FAILED_DISK_FULL),
        P::Disk => tr!(lang, model_install::FAILED_DISK),
        P::Checksum => tr!(lang, model_install::FAILED_CHECKSUM),
    }
}

#[cfg(test)]
mod problem_tests {
    use super::install_problem_text;
    use cs_engine::{EngineError, InstallProblem as P};
    use cs_lang::Lang;

    const ALL: [P; 5] = [
        P::RuntimeNotInBuild,
        P::Network,
        P::DiskFull,
        P::Disk,
        P::Checksum,
    ];

    #[test]
    fn each_engine_failure_maps_to_its_kind() {
        let io = |kind: std::io::ErrorKind| EngineError::Io {
            path: "a.bin".into(),
            source: kind.into(),
        };
        let missing = EngineError::RuntimeNotInBuild {
            model: "Example TTS",
            detail: "For development, build it and set EXAMPLE_BUILD".into(),
        };
        assert_eq!(missing.install_problem(), Some(P::RuntimeNotInBuild));
        // The developer's detail stays in the engine's own text (the log).
        assert!(missing.to_string().contains("EXAMPLE_BUILD"));
        let download = EngineError::Download {
            file: "a.bin".into(),
            reason: "server answered HTTP 503".into(),
        };
        assert_eq!(download.install_problem(), Some(P::Network));
        let corrupt = EngineError::Corrupt {
            file: "a.bin".into(),
        };
        assert_eq!(corrupt.install_problem(), Some(P::Checksum));
        let full = io(std::io::ErrorKind::StorageFull);
        assert_eq!(full.install_problem(), Some(P::DiskFull));
        let denied = io(std::io::ErrorKind::PermissionDenied);
        assert_eq!(denied.install_problem(), Some(P::Disk));
        // Not typed: these keep the engine's text.
        assert_eq!(EngineError::Internal("x".into()).install_problem(), None);
        let other = EngineError::RuntimeInstall {
            model: "Example TTS",
            reason: "x".into(),
        };
        assert_eq!(other.install_problem(), None);
    }

    #[test]
    fn every_kind_has_a_text_in_every_language_without_the_engine_words() {
        for p in ALL {
            let en = install_problem_text(p, "Example TTS", Lang::English);
            assert!(en.ends_with('.'), "{en}");
            for lang in Lang::all() {
                let text = install_problem_text(p, "Example TTS", lang);
                assert!(!text.trim().is_empty(), "{p:?} {lang:?}");
                // Nothing of the developer's detail, in any language.
                for word in [
                    "CLONE_STUDIO",
                    "CMake",
                    "github",
                    "_BUILD",
                    "runtime failed",
                ] {
                    assert!(!text.contains(word), "{p:?} {lang:?}: {text}");
                }
                if lang != Lang::English {
                    assert_ne!(text, en, "{p:?} {lang:?} is left in English");
                }
            }
        }
        let fr = install_problem_text(P::RuntimeNotInBuild, "Example TTS", Lang::French);
        assert!(
            fr.contains("Example TTS") && fr.contains("version de l’application"),
            "{fr}"
        );
    }
}
